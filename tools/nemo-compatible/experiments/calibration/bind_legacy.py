"""Rebind M7.3 sensitivity annotations on the user's own machine; no identity or export decisions."""
from argparse import ArgumentParser
from collections import Counter
import hashlib
import json
from pathlib import Path
import sys
from run_local import local
from report import canonical,reference

def read(path,maximum):
    path=local(path,"file")
    with path.open("rb") as f: value=f.read(maximum+1)
    if len(value)>maximum:raise ValueError("input limit")
    return value

def main():
    a=ArgumentParser(description=__doc__)
    a.add_argument("--txt",type=Path,required=True)
    a.add_argument("--historic-dir",type=Path,required=True)
    a.add_argument("--historic-scripts",type=Path,required=True)
    a.add_argument("--private-output",type=Path,required=True)
    p=a.parse_args()
    output=local(p.private_output,"new")
    base=local(p.historic_scripts,"dir")
    for name in ("analyze.py","exhaustivite.py","exhaustivite_html.py"):
        local(base/name,"file")
    sys.path.insert(0,str(base))
    from exhaustivite import VERDICTS,data
    from analyze import Invalid
    txt=read(p.txt,1024*1024)
    body,_,_=canonical(txt)
    old=read(p.historic_dir/"identity-private.json",64*1024*1024)
    lex=read(p.historic_dir/"lexical-local.json",64*1024*1024)
    choices=json.loads(read(p.historic_dir/"decisions-exhaustivite.json",16*1024*1024))
    if choices["dataset"]!=hashlib.sha256(old+b"\0"+lex+b"\0null").hexdigest():
        raise ValueError("annotation scope mismatch")
    try:
        groups,_=data(old,json.loads(lex),txt)
    except Invalid:
        raise ValueError("source binding failed") from None
    ids={r["id"]:tuple(r["span"]) for group in groups for r in group["rows"]}
    by_span={}
    for key,row in choices["decisions"].items():
        span=ids[key]
        status=row["verdict"]
        if status not in VERDICTS or (span in by_span and by_span[span]!=status):
            raise ValueError("annotation conflict")
        by_span[span]=status
    counts=Counter(by_span.values())
    if (counts["sensible"],counts["non_sensible"])!=(319,353):
        raise ValueError("unexpected annotation scope")
    bound={"schema_version":1,"private":True,"kind":"sensitivity_only",
         "source_sha256":hashlib.sha256(txt).hexdigest(),
         "canonical_sha256":hashlib.sha256(body).hexdigest(),
         "spans":[{"start":a,"end":b,"verdict":v} for (a,b),v in sorted(by_span.items())]}
    with output.open("x",encoding="utf-8") as f:json.dump(bound,f,ensure_ascii=False)
    reference(txt,output)
    print("Référence locale : 319 sensibles, 353 non sensibles. Aucun choix d’identité repris.")

if __name__=="__main__":
    try: main()
    except (ValueError,TypeError,KeyError,OSError,ImportError):
        sys.exit("Référence locale refusée : fichier absent, source/annotations non appariées ou format invalide.")
