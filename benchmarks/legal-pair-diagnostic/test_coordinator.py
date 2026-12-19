"""Exercise the actual CLI dispatch in an isolated child, with external handoffs mocked."""
import builtins
import os
import symtable
from pathlib import Path
import subprocess
import sys
import unittest

CHILD = r"""
import hashlib, io, json, os, pathlib, runpy, subprocess, sys
from unittest.mock import patch
source=sys.argv.pop(1)
mode=sys.argv[1]
src=os.environ.get("PAIR_TEST_SOURCE")
if src is None:
    src=pathlib.Path(source).read_text(encoding="utf-8")
g={"__name__":"test_loaded"}
exec(compile(src,"coordinator.py","exec"),g)
B,H,O,V=g["BASE"],g["HEAD"],g["OBS"],g["V2"]
event={"repo":g["REPO"],"pr":57,"base_ref":"develop","base_sha":B,"head_sha":H}
live={"live_observations":[{"suite_id":v,"base_sha":B,"head_sha":H,"evaluator_sha":O} for v in g["SUITES"]]}
contract={"event":event,"environment":{"suite_sha":O},"scenarios":[{"id":f"v{v}.ACC-{i:02}"} for v in (1,2) for i in range(1,7)]}
if mode=="missing": contract["scenarios"].pop()
raw=json.dumps(contract).encode()
files={"live.json":json.dumps(live).encode(),"contract.json":raw,
       "authorization.json":json.dumps({"base_sha256":"a"*64,"head_sha256":"b"*64,
       "event":event,"observer_sha":O,"scorer_contract_sha256":hashlib.sha256(raw).hexdigest()}).encode()}
obs_stub="def observe(pr, base, head, evaluator, suite):\n return dict(base_sha=base,head_sha=head,evaluator_sha=evaluator,suite_id=suite)\n"
def read(path):
    if path.name=="preflight.py": return obs_stub.encode()
    return files.get(path.name,b"fixed fixture bytes")
def check(args,**kw):
    if args[-2:]==["rev-parse","HEAD"]: return (V if args[2]=="tap" else O).encode()+b"\n"
    if args[-1].endswith("preflight.py"): return obs_stub.encode()
    return b"fixed fixture bytes"
def launch(args,**kw):
    target=pathlib.Path(args[2]).name
    if mode=="stage-v2": assert target=="stage_v2_observer.py" and "--frozen-source" in args
    else: assert target=="strict_compare.py" and "--head-sha256" in args
    return type("Ran",(),{"returncode":0 if mode=="stage-v2" else 3})()
def module(spec): return type("Stub",(),{})()
def load_stub(m): exec(obs_stub,m.__dict__)
spec=type("Spec",(),{"loader":type("Loader",(),{"exec_module":staticmethod(load_stub)})()})()
out=io.StringIO()
if mode=="preflight": opts=["--output","new.json"]
elif mode=="stage-v2": opts=["--tap-checkout","tap","--frozen-source","frozen.rs","--frozen-sha256","b"*64,"--output","new.rs"]
else: opts=["--live","live.json","--contract","contract.json","--base","base.json","--head","head.json","--authorization","authorization.json","--output","new.json"]
sys.argv=["coordinator.py","--observer","observer",mode if mode!="missing" else "aggregate",*opts]
with patch.object(pathlib.Path,"read_bytes",read),patch.object(subprocess,"check_output",check),patch.object(subprocess,"run",launch),patch("importlib.util.spec_from_file_location",return_value=spec),patch("importlib.util.module_from_spec",module),patch.object(pathlib.Path,"open",return_value=out):
    # The runner source is executed with __main__, so argparse and exit behavior are real.
    try: exec(compile(src,"coordinator.py","exec"),{"__name__":"__main__"})
    except SystemExit as error: sys.exit(error.code)
"""
def undefined_globals(text, filename):
    table=symtable.symtable(text,filename,"exec")
    defined=set(vars(builtins)) | {"__name__","__file__","__package__","__spec__"}
    defined.update(s.get_name() for s in table.get_symbols()
                   if s.is_assigned() or s.is_imported() or s.is_namespace())
    def find(t):
        result={s.get_name() for s in t.get_symbols()
                if s.is_global() and s.is_referenced() and s.get_name() not in defined}
        for child in t.get_children():
            result.update(find(child))
        return result
    return find(table)

class TestCoordinatorCLI(unittest.TestCase):
    def test_no_undefined_global(self):
        for name in ("coordinator.py","summarize.py","test_coordinator.py"):
            override=os.environ.get("PAIR_TEST_SOURCE") if name=="coordinator.py" else None
            if override is None:
                override=Path(__file__).with_name(name).read_text(encoding="utf-8")
            self.assertEqual(undefined_globals(override,name),set(),name)

    def test_preflight_stage_and_aggregate(self):
        for mode,expected in (("preflight",0),("stage-v2",0),("aggregate",3),("missing",5)):
            with self.subTest(mode=mode):
                source=Path(__file__).with_name("coordinator.py")
                result=subprocess.run([sys.executable,"-B","-c",CHILD,str(source),mode],
                                      capture_output=True,text=True,env=os.environ.copy())
                self.assertEqual(result.returncode,expected,result.stderr)
if __name__=="__main__":
    unittest.main()
