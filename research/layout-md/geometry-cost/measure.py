#!/usr/bin/env python3
"""Measure isolated synthetic M6B runs without depending on the benchmark crate.

Runner contract: invoked as <prefix> --mode baseline|candidate --pages N
--iterations N; emit one JSON object with warm_ns_per_document (one integer
per iteration) and projection_sha256 (one digest for the document per run).
Optional Linux peak_resident_bytes from /proc/self/status (VmHWM x 1024)
takes precedence over wait4 (which can inherit a launcher high-water floor).
Nothing is printed until the benchmark finishes. Each run has its own process.
"""
import argparse
import ctypes
import json
import math
import os
import platform
import re
import signal
import statistics
import subprocess
import sys
import tempfile
import time

HASH = re.compile(r"[0-9a-f]{64}")


def windows_usage(process):
    from ctypes import wintypes as w

    class Counters(ctypes.Structure):
        _fields_ = [
            ("cb", w.DWORD), ("PageFaultCount", w.DWORD),
            *((name, ctypes.c_size_t) for name in (
                "PeakWorkingSetSize", "WorkingSetSize", "QuotaPeakPagedPoolUsage",
                "QuotaPagedPoolUsage", "QuotaPeakNonPagedPoolUsage", "QuotaNonPagedPoolUsage",
                "PagefileUsage", "PeakPagefileUsage",
            )),
        ]

    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    get_times = kernel.GetProcessTimes
    get_times.argtypes = [w.HANDLE] + [ctypes.POINTER(w.FILETIME)] * 4
    get_times.restype = w.BOOL
    handle = w.HANDLE(int(process._handle))
    creation, exit_time, kernel_time, user_time = [w.FILETIME() for _ in range(4)]
    if not get_times(handle, *map(ctypes.byref, (creation, exit_time, kernel_time, user_time))):
        raise ctypes.WinError(ctypes.get_last_error())

    def ns(t):
        return ((t.dwHighDateTime << 32) + t.dwLowDateTime) * 100

    counters = Counters(cb=ctypes.sizeof(Counters))
    get_memory = kernel.K32GetProcessMemoryInfo
    get_memory.argtypes = [w.HANDLE, ctypes.POINTER(Counters), w.DWORD]
    get_memory.restype = w.BOOL
    ok = get_memory(handle, ctypes.byref(counters), counters.cb)
    return {
        "cpu_ns": ns(kernel_time) + ns(user_time),
        "peak_resident_bytes": counters.PeakWorkingSetSize if ok else None,
        "peak_resident_error": None if ok else ctypes.get_last_error(),
    }


def isolate(command, timeout):
    with tempfile.TemporaryFile() as output:
        start = time.perf_counter_ns()
        process = subprocess.Popen(command, stdout=output)
        if os.name == "nt":
            try:
                status = process.wait(timeout=timeout)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait()
                raise
            timing = windows_usage(process)
        elif sys.platform == "linux":
            deadline = time.monotonic() + timeout
            while True:
                pid, raw_status, usage = os.wait4(process.pid, os.WNOHANG)
                if pid:
                    break
                if time.monotonic() >= deadline:
                    try:
                        os.kill(process.pid, signal.SIGKILL)
                    except ProcessLookupError:
                        pass
                    _, raw_status, usage = os.wait4(process.pid, 0)
                    process.returncode = os.waitstatus_to_exitcode(raw_status)
                    raise subprocess.TimeoutExpired(command, timeout)
                time.sleep(0.001)
            process.returncode = status = os.waitstatus_to_exitcode(raw_status)
            timing = {
                "cpu_ns": round((usage.ru_utime + usage.ru_stime) * 1_000_000_000),
                "peak_resident_bytes": usage.ru_maxrss * 1024,
                "peak_resident_error": None,
            }
        else:
            process.kill()
            process.wait()
            raise ValueError("supported measurement platforms are Linux and Windows")
        elapsed = time.perf_counter_ns() - start
        if status != 0:
            raise RuntimeError(f"runner failed with exit status {status}")
        output.seek(0)
        child = json.load(output)
        if sys.platform == "linux":
            timing["wait4_peak_resident_bytes"] = timing["peak_resident_bytes"]
            timing["peak_resident_source"] = "wait4_hwm_includes_possible_launcher_floor"
            if "peak_resident_bytes" in child:
                peak = child["peak_resident_bytes"]
                if type(peak) is not int or peak <= 0:
                    raise ValueError("runner peak resident bytes must be a positive integer")
                timing["peak_resident_bytes"] = peak
                timing["peak_resident_source"] = "runner_proc_self_status_vmhwm"
        elif os.name == "nt":
            timing["peak_resident_source"] = "windows_peak_working_set"
    return {"wall_ns_start_to_observed_exit": elapsed, **timing, "child": child}


def distribution(values):
    values = sorted(v for v in values if v is not None)
    if not values:
        return None
    return {
        "n": len(values),
        "p50": statistics.median(values),
        "p95_nearest_rank": values[math.ceil(0.95 * len(values)) - 1],
        "max": values[-1],
    }


def series(trials):
    warm = [v for trial in trials for v in trial["child"]["warm_ns_per_document"]]
    return {
        "warm_ns_per_document": distribution(warm),
        "wall_ns_start_to_observed_exit": distribution(t["wall_ns_start_to_observed_exit"] for t in trials),
        "cpu_ns": distribution(t["cpu_ns"] for t in trials),
        "peak_resident_bytes": distribution(t["peak_resident_bytes"] for t in trials),
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--pages", type=int, nargs="+", default=[1, 10, 35, 100])
    parser.add_argument("--iterations", type=int, default=128)
    parser.add_argument("--trials", type=int, default=9)
    parser.add_argument("--timeout", type=float, default=60)
    parser.add_argument("runner", nargs=argparse.REMAINDER, help="command after --")
    args = parser.parse_args()
    runner = args.runner[1:] if args.runner[:1] == ["--"] else args.runner
    if not runner or min(*args.pages, args.trials, args.iterations) < 1 or args.timeout <= 0:
        parser.error("provide a runner and positive sizes, counts and timeout")
    measurements = []
    for pages in dict.fromkeys(args.pages):
        variants = {"baseline": [], "candidate": []}
        digests = set()
        for trial in range(args.trials):
            modes = ("baseline", "candidate") if trial % 2 == 0 else ("candidate", "baseline")
            for mode in modes:
                result = isolate([
                    *runner, "--mode", mode, "--pages", str(pages),
                    "--iterations", str(args.iterations),
                ], args.timeout)
                child = result["child"]
                warm = child["warm_ns_per_document"]
                digest = child["projection_sha256"]
                if len(warm) != args.iterations or any(type(n) is not int or n < 0 for n in warm):
                    raise ValueError(f"{mode}: invalid warm timing sample")
                if not isinstance(digest, str) or not HASH.fullmatch(digest):
                    raise ValueError(f"{mode}: invalid projection digest")
                digests.add(digest)
                variants[mode].append(result)
        if len(digests) != 1:
            raise RuntimeError(f"projection mismatch at {pages} pages")
        measurements.append({
            "pages": pages, "projection_sha256": digests.pop(),
            "summary": {mode: series(data) for mode, data in variants.items()},
            "raw": variants,
        })
    print(json.dumps({
        "platform": platform.platform(),
        "logical_cpu_count": os.cpu_count(),
        "memory_note": "On Linux, prefer self VmHWM over wait4 (possible launcher high-water floor). On Windows, peak working set. Do not compare across OS.",
        "wall_note": "Includes process creation and all iterations. Linux exit is observed on a 1 ms polling interval.",
        "measurements": measurements,
    }, ensure_ascii=False, indent=2))


if __name__ == "__main__":
    main()
