"""Whole-page DocLayoutV3 discovery on generated pages, oracle quarter-turn."""
import argparse
import hashlib
import json
from pathlib import Path
import resource
import sys
import tempfile
import time

import cv2
import numpy as np
import onnxruntime as ort
import pypdfium2 as pdfium
import yaml
from corpus import generate

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/"ocr-benchmark"))
from alt_structure import layout

REV="46bbdf188bb0a772c08aed74882ce7e51a8f1ea6"
ASSETS={
    "inference.onnx":"45bf71750b00739a41fc209f132eb104a4d6b5bb29483c9078164d8b87cf28ba",
    "inference.yml":"506fcfac13b3b546ae40d7886b44126420f392adb694e3f8bb6a6286a1f90fdc",
}


def iou(a,b):
    area=lambda c:max(0,c[2]-c[0])*max(0,c[3]-c[1])
    inter=area((max(a[0],b[0]),max(a[1],b[1]),min(a[2],b[2]),min(a[3],b[3])))
    return inter/(area(a)+area(b)-inter) if inter else 0


def run(args):
    opts=ort.SessionOptions()
    opts.intra_op_num_threads=2
    opts.inter_op_num_threads=1
    cv2.setNumThreads(1)
    for name,value in ASSETS.items():
        with (args.assets/name).open("rb") as file:
            if hashlib.file_digest(file,"sha256").hexdigest()!=value:
                raise ValueError("asset digest differs")
    config=yaml.safe_load((args.assets/"inference.yml").read_text())
    labels=config["label_list"]
    start=time.perf_counter_ns()
    model=ort.InferenceSession(str(args.assets/"inference.onnx"),sess_options=opts,providers=["CPUExecutionProvider"])
    init=round((time.perf_counter_ns()-start)/1e6,2)
    result=[]
    samples_all=[]
    generator=generate
    if args.stress:
        from stress import generate as stress_generate
        generator=stress_generate
    with tempfile.TemporaryDirectory(prefix="m6a-layout-public-synthetic-") as directory:
        path=Path(directory)
        for doc in generator(path):
            with pdfium.PdfDocument(path/doc["file"]) as pdf:
                for page in doc["pages"]:
                    bitmap=pdf[page["page"]].render(scale=2)
                    arr=np.asarray(bitmap.to_pil().convert("RGB"))[:,:,::-1]
                    bitmap.close()
                    arr=np.rot90(arr,page["rotation"]//90)
                    expected=[[2*x for x in t["bbox"]] for t in page["tables"]]
                    layout(model,arr)
                    times=[]
                    for _ in range(2):
                        before=time.perf_counter_ns()
                        boxes=[b for _,j,b,_ in layout(model,arr) if labels[j]=="table"]
                        times.append((time.perf_counter_ns()-before)/1e6)
                    matches=[]
                    used_gt,used_box=set(),set()
                    for value,i,j in sorted(((iou(gt,box),i,j) for i,gt in enumerate(expected)
                                             for j,box in enumerate(boxes)),reverse=True):
                        if value>=.5 and i not in used_gt and j not in used_box:
                            used_gt.add(i)
                            used_box.add(j)
                            matches.append(round(value,4))
                    samples_all.extend(times)
                    result.append(dict(id=doc["id"],page=page["page"]+1,matched=len(matches),
                        predicted=len(boxes),expected=len(expected),iou=matches,
                        p50_wall_ms=round(float(np.median(times)),2)))
    return dict(model_revision=REV,weights_bytes=(args.assets/"inference.onnx").stat().st_size,
                oracle_crop=False,oracle_orientation=True,dpi=144,
                model_init_wall_ms=init,p50_wall_ms=round(float(np.percentile(samples_all,50)),2),
                p95_wall_ms=round(float(np.percentile(samples_all,95)),2),
                process_peak_kib=resource.getrusage(resource.RUSAGE_SELF).ru_maxrss,
                runtime=ort.__version__,pdfium=str(pdfium.PDFIUM_INFO),pages=result)


if __name__=="__main__":
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--assets",type=Path,required=True)
    p.add_argument("--output",type=Path,required=True)
    p.add_argument("--stress",action="store_true")
    a=p.parse_args()
    a.output.write_text(json.dumps(run(a),indent=2)+"\n")
