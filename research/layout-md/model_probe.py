"""SLANet+ topology-only ablation. Oracle crop/orientation, not a document route."""
import argparse
import hashlib
from html.parser import HTMLParser
import itertools
import json
from pathlib import Path
import resource
import tempfile
import time

import cv2
import numpy as np
import onnxruntime as ort
import pypdfium2 as pdfium
import yaml
from corpus import generate

REV="7dbe640e127602bf506815e822c09758de73c482"
ASSETS={
    "inference.onnx":"7790c0c13ce064782c9d22ebeb16b4da8216f83d3ba576da962c106ef58386da",
    "inference.yml":"8a6372d3269a6f112fe13a2da7952a84da6e112c10a3146cbb43de5bd01d19fa",
}


class Topology(HTMLParser):
    def __init__(self):
        super().__init__()
        self.row=-1
        self.col=0
        self.cells=set()
        self.seen=set()
    def handle_starttag(self,tag,attrs):
        if tag=="tr":
            self.row+=1
            self.col=0
        elif tag=="td" and self.row>=0:
            while (self.row,self.col) in self.seen:
                self.col+=1
            props=dict(attrs)
            rs,cs=(int(props.get(k,1)) for k in ("rowspan","colspan"))
            if not (1<=rs<=128 and 1<=cs<=32 and self.col+cs<=32 and self.row+rs<=128):
                raise ValueError("invalid span")
            new={(y,x) for y in range(self.row,self.row+rs) for x in range(self.col,self.col+cs)}
            if new & self.seen:
                raise ValueError("overlapping cells")
            self.seen.update(new)
            self.cells.add((self.row,self.col,rs,cs))
            self.col+=cs


def preprocess(image):
    h,w=image.shape[:2]
    r=488/max(h,w)
    z=cv2.resize(image,(max(1,round(w*r)),max(1,round(h*r)))).astype(np.float32)/255
    z-=np.array([.485,.456,.406],np.float32)
    z/=np.array([.229,.224,.225],np.float32)
    x=np.zeros((1,3,488,488),np.float32)
    x[0,:,:z.shape[0],:z.shape[1]]=z.transpose(2,0,1)
    return x


def one(session,tokens,crop):
    out=session.run(None,{session.get_inputs()[0].name:preprocess(crop)})
    logits=next(o for o in out if o.ndim==3 and o.shape[-1]==len(tokens))
    tags=(tokens[i] for i in np.argmax(logits[0],axis=-1))
    parser=Topology()
    try:
        parser.feed("".join(t for t in itertools.takewhile(lambda t:t!="eos",tags) if t!="sos"))
    except ValueError:
        return set()
    return parser.cells


def run(args):
    opts=ort.SessionOptions()
    opts.intra_op_num_threads=2
    opts.inter_op_num_threads=1
    cv2.setNumThreads(1)
    for name,value in ASSETS.items():
        if hashlib.sha256((args.assets/name).read_bytes()).hexdigest()!=value:
            raise ValueError("asset digest differs")
    config=yaml.safe_load((args.assets/"inference.yml").read_text())
    tokens=list(config["PostProcess"]["character_dict"])
    tokens.remove("<td>")
    tokens=["sos",*tokens,"<td></td>","eos"]
    start=time.perf_counter_ns()
    model=ort.InferenceSession(str(args.assets/"inference.onnx"),sess_options=opts,providers=["CPUExecutionProvider"])
    init=round((time.perf_counter_ns()-start)/1e6,2)
    result=[]
    samples_all=[]
    generator=generate
    if args.stress:
        from stress import generate as stress_generate
        generator=stress_generate
    with tempfile.TemporaryDirectory(prefix="m6a-model-public-synthetic-") as directory:
        path=Path(directory)
        for doc in generator(path):
            with pdfium.PdfDocument(path/doc["file"]) as pdf:
                for page in doc["pages"]:
                    if not page["tables"]:
                        continue
                    bitmap=pdf[page["page"]].render(scale=2)
                    arr=np.asarray(bitmap.to_pil().convert("RGB"))[:,:,::-1]
                    bitmap.close()
                    arr=np.rot90(arr,page["rotation"]//90)
                    for i,t in enumerate(page["tables"]):
                        x,y,r,b=[round(v*2) for v in t["bbox"]]
                        crop=arr[max(0,y-args.margin):min(arr.shape[0],b+args.margin),
                                 max(0,x-args.margin):min(arr.shape[1],r+args.margin)]
                        expected={(c["row"],c["col"],c["rowspan"],c["colspan"]) for c in t["cells"]}
                        one(model,tokens,crop)
                        times=[]
                        for _ in range(5):
                            before=time.perf_counter_ns()
                            predicted=one(model,tokens,crop)
                            times.append((time.perf_counter_ns()-before)/1e6)
                        samples_all.extend(times)
                        result.append(dict(id=doc["id"],page=page["page"]+1,table=i+1,
                            expected=len(expected),predicted=len(predicted),hit=len(expected&predicted),
                            exact=predicted==expected,
                            spans_hit=sum(max(x[2:])>1 for x in expected&predicted),
                            spans_expected=sum(max(x[2:])>1 for x in expected),
                            p50_wall_ms=round(float(np.median(times)),2)))
    return dict(model_revision=REV,weights_bytes=(args.assets/"inference.onnx").stat().st_size,
                oracle_crop=True,oracle_orientation=True,margin_px=args.margin,dpi=144,
                model_init_wall_ms=init,p50_wall_ms=round(float(np.percentile(samples_all,50)),2),
                p95_wall_ms=round(float(np.percentile(samples_all,95)),2),
                process_peak_kib=resource.getrusage(resource.RUSAGE_SELF).ru_maxrss,
                runtime=ort.__version__,pdfium=str(pdfium.PDFIUM_INFO),tables=result)


if __name__=="__main__":
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--assets",type=Path,required=True)
    p.add_argument("--margin",type=int,choices=[4,12],default=4)
    p.add_argument("--output",type=Path,required=True)
    p.add_argument("--stress",action="store_true")
    a=p.parse_args()
    a.output.write_text(json.dumps(run(a),indent=2)+"\n")
