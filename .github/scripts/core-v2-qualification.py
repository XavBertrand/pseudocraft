"""Reproduce the six-dossier replay twice with network syscalls blocked."""
import ctypes as c
import errno
import json
from pathlib import Path
import subprocess
import sys
import tempfile

ROOT = Path.cwd()
LOCKED = ROOT / "tools/engine-v2-bench/reference/core-v2-first-replay.json"
BENCH = "tools/engine-v2-bench/Cargo.toml"
CRATE = "crates/pseudocraft-engine/Cargo.toml"
DOSSIERS = [f"ACC-{index:02d}" for index in range(1, 7)]


def block_network():
    lib = c.CDLL("libseccomp.so.2", use_errno=True)
    lib.seccomp_init.argtypes = [c.c_uint32]
    lib.seccomp_init.restype = c.c_void_p
    lib.seccomp_syscall_resolve_name.argtypes = [c.c_char_p]
    lib.seccomp_rule_add.argtypes = [c.c_void_p, c.c_uint32, c.c_int, c.c_uint]
    lib.seccomp_load.argtypes = [c.c_void_p]
    lib.seccomp_release.argtypes = [c.c_void_p]
    ctx = lib.seccomp_init(0x7FFF0000)  # SCMP_ACT_ALLOW
    if not ctx:
        raise RuntimeError("Unable to initialize the network sandbox")
    try:
        for name in (b"socket", b"connect", b"io_uring_setup"):
            number = lib.seccomp_syscall_resolve_name(name)
            if number < 0 or lib.seccomp_rule_add(ctx, 0x00050000 | errno.EPERM, number, 0):
                raise RuntimeError(f"Unable to deny {name!r}")
        if lib.seccomp_load(ctx):
            raise RuntimeError("Unable to activate the network sandbox")
    finally:
        lib.seccomp_release(ctx)


def normalize(report):
    assert [row["id"] for row in report["documents"]] == DOSSIERS
    del report["wall_us"]
    for row in report["documents"]:
        del row["metrics_us"]
        del row["core_v2"]["runtime_us"]
    return report


def run(*args, **kwargs):
    return subprocess.run(args, check=True, **kwargs)


def main():
    if sys.argv[1:] not in (["core_v2"], ["core_v2_foundation"]):
        raise SystemExit("Expected a recognized isolation mode")
    block_network()
    run(sys.executable, "-c", """
import errno, socket
try:
    socket.socket(socket.AF_INET, socket.SOCK_STREAM)
except OSError as error:
    assert error.errno == errno.EPERM
else:
    raise SystemExit('Network sandbox is ineffective')
""")
    # Explicit, independently configured workspaces; the app's dependency
    # manifest and lock, and the root workspace manifest, are frozen by the diff gate.
    root_metadata = json.loads(run(
        "cargo", "metadata", "--offline", "--locked", "--no-deps", "--format-version", "1",
        capture_output=True,
    ).stdout)
    assert not any(
        p["name"] in {"pseudocraft-engine", "pseudocraft-bench"}
        or any(dep["name"] in {"pseudocraft-engine", "pseudocraft-bench"} for dep in p["dependencies"])
        for p in root_metadata["packages"]
    ), "Core V2 entered the application workspace or dependency manifests"

    for manifest in (CRATE, BENCH):
        run("cargo", "fmt", "--manifest-path", manifest, "--all", "--", "--check")
        run("cargo", "clippy", "--offline", "--locked", "--manifest-path", manifest,
            "--all-targets", "--all-features", "--", "-D", "warnings")
    expected = normalize(json.loads(LOCKED.read_text()))
    with tempfile.TemporaryDirectory() as tmp:
        first, second = (Path(tmp) / s for s in ("first", "second"))
        for path in (first, second):
            run(sys.executable, "-B", "benchmarks/core-v2/run.py", "--out", str(path))
        observed = normalize(json.loads((first / "benchmark.json").read_text()))
        assert observed == normalize(json.loads((second / "benchmark.json").read_text())), \
            "Two fresh corpus replays disagree beyond timing fields"
        for field in ("capture_sha256", "corpus_manifest_sha256", "detector_profile",
                      "detector_revision", "model_provenance", "historic_replay_pre_review",
                      "historical_windows_comparison", "projected_neural_candidates"):
            assert observed[field] == expected[field], f"Frozen input or historic result changed: {field}"
        if sys.argv[1] == "core_v2_foundation":
            assert observed == expected, "The foundation did not reproduce its frozen report"
        output = ROOT / "target/core-v2/qualification.json"
        output.parent.mkdir(parents=True, exist_ok=True)
        output.write_bytes((first / "benchmark.json").read_bytes())
    print("Six dossiers : deux rejeux identiques hors mesures de temps ; références inchangées.")


if __name__ == "__main__":
    main()
