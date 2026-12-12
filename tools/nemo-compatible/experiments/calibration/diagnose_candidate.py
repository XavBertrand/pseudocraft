"""Diagnose only S0-complete -> candidate-incomplete positions in the fixed run."""
from argparse import ArgumentParser
import json
from pathlib import Path
import subprocess
import sys
import tempfile

import report
from run_local import invoke, local


def excerpt(row, offsets, target):
    output = {}
    for stage, items in row["diagnostic"].items():
        spans = []
        for item in items:
            span = (tuple(item["utf8"]) if "utf8" in item
                    else report.stage_geometry(item, offsets))
            if report.intersects(span, target):
                spans.append({"span": span, "label": item["label"],
                              "score": item.get("score", item.get("native_score")),
                              "source": item.get("source", item.get("source_instance"))})
        output[stage] = {"coverage": report.coverage(report.merge(x["span"] for x in spans), target),
                         "spans": spans}
    for stage in ("automatic", "pending"):
        items = [item for item in row["product"][stage]
                 if report.intersects(report.interval(item), target)]
        output[stage] = {"coverage": report.coverage(report.merge(map(report.interval, items)), target),
                         "spans": items}
    return output


def losses(raw, rows, targets):
    _, _, offsets = report.canonical(raw)
    if any(r["product"]["status"] != "review_ready" for r in rows):
        raise ValueError("unexpected blocked plan")
    covers = [report.merge(report.interval(item) for stage in ("automatic", "pending")
                           for item in r["product"][stage]) for r in rows]
    selected = []
    for annotation in targets:
        target = (annotation["start"], annotation["end"])
        if annotation["status"] != "sensitive" or report.coverage(covers[0], target) != "complete":
            continue
        after = report.coverage(covers[1], target)
        if after != "complete":
            selected.append({"span":target,"critical":annotation.get("critical"),
                             "category":annotation.get("category"),"after":after,
                             "baseline":excerpt(rows[0],offsets,target),
                             "candidate":excerpt(rows[1],offsets,target)})
    return selected


def main():
    parser = ArgumentParser()
    parser.add_argument("mode", choices=["real","synthetic"])
    for name in ("exe","schemas","txt","reference","captures","corpus","model","ort","out"):
        parser.add_argument("--"+name, type=Path)
    p = parser.parse_args()
    out = local(p.out, "new")
    p.exe = local(p.exe, "file")
    p.schemas = local(p.schemas, "file")
    if p.mode == "real":
        txt = local(p.txt,"file")
        raw = txt.read_bytes()
        refs = report.reference(raw,local(p.reference,"file"))
        targets = [{"start":a,"end":b,"status":"sensitive"} for (a,b),v in refs.items() if v=="sensible"]
        rows = [invoke([p.exe,"diagnose-fixed",txt,p.schemas,arm,p.captures/(arm+".pcncap")])[0]
                for arm in ("S0","S2")]
        results = {"document_prive":losses(raw,rows,targets)}
    else:
        entries = json.loads((p.corpus/"manifest.json").read_text(encoding="utf-8"))["documents"]
        splits = ("regression","validation","development")
        entries = [e for split in splits for e in entries if e["split"] == split]
        results = {}
        with tempfile.TemporaryFile() as paths:
            paths.write("".join(str(p.corpus/e["txt"])+"\n" for e in entries).encode("utf-8"))
            paths.seek(0)
            with subprocess.Popen([str(x) for x in (p.exe,"diagnose-corpus",p.schemas,p.model,p.ort)],
                                  stdin=paths,stdout=subprocess.PIPE,stderr=subprocess.DEVNULL) as runner:
                try:
                    for idx,entry in enumerate(entries,1):
                        rows = sorted(json.loads(runner.stdout.readline(128*1024*1024)),key=lambda r:r[0])
                        if [row[0] for row in rows] != [0,1]:
                            raise ValueError("invalid comparison arms")
                        truth = json.loads((p.corpus/entry["annotation"]).read_text(encoding="utf-8"))
                        found = losses((p.corpus/entry["txt"]).read_bytes(),[row[2] for row in rows],truth["spans"])
                        if found:
                            results[entry["id"]] = found
                        if idx%10==0:
                            print("Documents diagnostiqués :",idx,flush=True)
                    if runner.stdout.read(1) or runner.wait():
                        raise ValueError("incomplete diagnostic")
                finally:
                    if runner.poll() is None:
                        runner.kill()
    with out.open("x", encoding="utf-8") as file:
        json.dump(results,file,ensure_ascii=False,indent=2)
    print("Régressions entièrement retracées :",sum(map(len,results.values())),flush=True)


if __name__=="__main__":
    try:
        main()
    except Exception as exc:
        import traceback
        frames = traceback.extract_tb(exc.__traceback__)
        print(type(exc).__name__, [(f.name,f.lineno) for f in frames], file=sys.stderr)
        sys.exit("Diagnostic local interrompu.")
