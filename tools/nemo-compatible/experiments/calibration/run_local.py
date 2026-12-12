"""Private Windows experiment. No outbound traffic and no approved export."""
from argparse import ArgumentParser
import ctypes
from ctypes import wintypes
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import stat
import subprocess
import sys
import threading
import time

from report import ARMS, canonical, reference, serialize_tables

SCHEMA_SHA = "a643882324dfe71d122b015cb03098b3ed22e4cb428a16a73ffc188218090e8f"
MAX_JSON = 128 * 1024 * 1024

def local(path, expected):
    p=Path(os.path.abspath(path))
    if os.name!="nt" or not re.fullmatch(r"[a-zA-Z]:",p.drive) or ctypes.windll.kernel32.GetDriveTypeW(str(p.anchor))!=3:
        raise ValueError("fixed local Windows volume required")
    for parent in (p,*p.parents):
        try: flag=parent.lstat().st_file_attributes
        except FileNotFoundError: continue
        if flag & stat.FILE_ATTRIBUTE_REPARSE_POINT:
            raise ValueError("reparse point rejected")
        if parent in p.parents and not parent.is_dir():
            raise ValueError("invalid parent")
    if expected=="file" and not p.is_file():raise ValueError("missing file")
    if expected=="dir" and not p.is_dir():raise ValueError("missing directory")
    if expected=="new" and (p.exists() or not p.parent.is_dir()):raise ValueError("require new local directory")
    return p

class MemoryCounters(ctypes.Structure):
    _fields_=[
      ("cb",wintypes.DWORD),("PageFaultCount",wintypes.DWORD),
      *[(n,ctypes.c_size_t) for n in ("PeakWorkingSetSize","WorkingSetSize",
        "QuotaPeakPagedPoolUsage","QuotaPagedPoolUsage","QuotaPeakNonPagedPoolUsage",
        "QuotaNonPagedPoolUsage","PagefileUsage","PeakPagefileUsage")]
    ]

def invoke(args, sample=False):
    begin=time.monotonic()
    stop=threading.Event()
    memory=[0]
    with subprocess.Popen([str(x) for x in args],stdin=subprocess.DEVNULL,stdout=subprocess.PIPE,stderr=subprocess.PIPE) as p:
        thread=None
        if sample:
            get=ctypes.windll.psapi.GetProcessMemoryInfo
            get.argtypes=[wintypes.HANDLE,ctypes.POINTER(MemoryCounters),wintypes.DWORD]
            get.restype=wintypes.BOOL
            def watch():
                while not stop.is_set():
                    c=MemoryCounters()
                    c.cb=ctypes.sizeof(c)
                    if get(wintypes.HANDLE(int(p._handle)),ctypes.byref(c),c.cb):
                        memory[0]=max(memory[0],c.PeakWorkingSetSize)
                    stop.wait(.05)
            thread=threading.Thread(target=watch,daemon=True)
            thread.start()
        try:
            stdout,stderr=p.communicate()
        finally:
            stop.set()
            if thread:thread.join()
        # Never echo stdout/stderr from child processes. Error details might be
        # product-only diagnostics or contain bindings to a private source.
        if p.returncode!=0 or len(stdout)>MAX_JSON:
            code=stderr.decode("ascii","ignore").strip()
            # Rust emits fixed identifiers only; allowlist rather than echo.
            allowed={"head_capture_failed","capture_open_failed","head_capture_invalid",
                     "asset_integrity","capture_arm_mismatch","capture_provenance_mismatch","calibration_replay_failed",
                     "conservative_capture_upper_bound_exceeds_limit"}
            raise ValueError(code if code in allowed else "local_step_failed")
        return json.loads(stdout),{"wall_ms":round((time.monotonic()-begin)*1000),
            "peak_working_set_sampled_bytes":memory[0] or None}

def main():
    parser=ArgumentParser(description=__doc__)
    parser.add_argument("--txt",required=True)
    parser.add_argument("--out",required=True)
    parser.add_argument("--capture-tool",required=True)
    parser.add_argument("--preflight-tool")
    parser.add_argument("--schemas",required=True)
    parser.add_argument("--model-dir")
    parser.add_argument("--ort")
    parser.add_argument("--existing-captures")
    parser.add_argument("--private-reference")
    parser.add_argument("--policy-dir")
    args=parser.parse_args()
    source=local(args.txt,"file")
    out=local(args.out,"new")
    tool=local(args.capture_tool,"file")
    schemas=local(args.schemas,"file")
    schema_bytes=schemas.read_bytes()
    if not len(schema_bytes)<=100_000 or hashlib.sha256(schema_bytes).hexdigest()!=SCHEMA_SHA:
        raise ValueError("schema_integrity")
    frozen=json.loads(schema_bytes)
    with source.open("rb") as f: txt=f.read(1024*1024+1)
    canonical(txt)
    refs=reference(txt,local(args.private_reference,"file") if args.private_reference else None)
    if any((out.is_relative_to(Path(x)) for x in
       (os.environ.get("OneDrive"),os.environ.get("OneDriveConsumer"),os.environ.get("OneDriveCommercial")) if x)):
        raise ValueError("do not use a synced output folder")
    out.mkdir()
    baseline_times={}
    if args.existing_captures:
        capture_root=local(args.existing_captures,"dir")
    else:
        preflight=local(args.preflight_tool,"file")
        model_dir=local(args.model_dir,"dir")
        ort=local(args.ort,"file")
        tokenizer=local(model_dir/"tokenizer.json","file")
        pre,_=invoke([preflight,source,schemas,tokenizer])
        if pre.get("all_capture_bounds_fit") is not True:
            raise ValueError("preflight failed")
        if shutil.disk_usage(out).free<pre["raw_three_capture_upper_bytes"]*2+128*1024*1024:
            raise ValueError("insufficient free disk space")
        capture_root=out/"CAPTURES_DPAPI_PRIVEES"
        capture_root.mkdir()
        for arm in ARMS:
            dest=capture_root/(arm+".pcncap")
            print("Capture CPU",arm,flush=True)
            state,time=invoke([tool,"capture",source,schemas,arm,model_dir,ort,dest],sample=True)
            if state.get("capture_saved") is not True or state.get("arm")!=arm or state.get("backend")!="cpu":
                raise ValueError("capture contract")
            baseline_times[arm]={"capture_and_seal_ms":state["capture_and_seal_ms"], **time}
    records={}
    for arm in ARMS:
        capture=local(capture_root/(arm+".pcncap"),"file")
        policy=[local(Path(args.policy_dir)/(arm+".json"),"file")] if args.policy_dir else []
        print("Rejeu hors inférence",arm,flush=True)
        records[arm],_=invoke([tool,"replay-detailed",source,schemas,arm,capture,*policy])
    if source.read_bytes()!=txt:
        raise ValueError("source changed")
    regex=[(x["baseline"]["nemo"]["_regex_detection_results"],x["baseline"]["nemo"]["_regex_validation_trace"]) for x in records.values()]
    if any(r!=regex[0] for r in regex): 
        raise ValueError("independent_regex_parity_failed")
    serialize_tables(records,txt,refs,frozen,out,baseline_times)
    print("Terminé. Seul le dossier AGREGES_SEULEMENT contient des rapports partageables.")

if __name__=="__main__":
    try: main()
    except (ValueError,TypeError,KeyError,OSError,AttributeError,RuntimeError,MemoryError):
        sys.exit("Comparaison locale arrêtée. Aucune conclusion de pseudonymisation ; les captures DPAPI déjà terminées restent disponibles.")
