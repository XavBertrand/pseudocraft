#!/usr/bin/env python3
"""Independent OCR experiment with official Paddle ONNX weights, no Paddle runtime."""
import argparse
from collections import Counter
import hashlib
import json
import math
from pathlib import Path
import platform
import re
import statistics
import time
import unicodedata
import urllib.request

import cv2
import numpy as np
import onnxruntime as ort
import yaml

def config(path):
    return json.loads(path.read_text(encoding="utf-8"))

def fetch_weights(path, models):
    for name, cfg in models.items():
        dest = path / name
        dest.mkdir(parents=True, exist_ok=True)
        for file, sha in cfg["files"].items():
            out = dest / file
            if out.exists() and digest(out) == sha:
                continue
            url = f'https://huggingface.co/PaddlePaddle/{name}/resolve/{cfg["revision"]}/{file}'
            part = dest / (file + ".part")
            try:
                with urllib.request.urlopen(url, timeout=100) as stream, part.open("wb") as target:
                    while chunk := stream.read(1024 * 1024):
                        target.write(chunk)
                if digest(part) != sha:
                    raise RuntimeError(f"Incorrect SHA-256: {name}/{file}")
                part.replace(out)
            finally:
                part.unlink(missing_ok=True)

def digest(p):
    with p.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()

def peak_rss_mib():
    try:
        import resource
    except ImportError:
        # Windows: RSS comparison is not part of this harness.
        return None
    scale = 1024 * 1024 if platform.system() == "Darwin" else 1024
    return resource.getrusage(resource.RUSAGE_SELF).ru_maxrss / scale

def normalize(im):
    x = im.astype(np.float32) / 255
    x = (x - np.array([.485,.456,.406], np.float32)) / np.array([.229,.224,.225], np.float32)
    return np.ascontiguousarray(x.transpose(2, 0, 1)[None])

def session(p, threads):
    so = ort.SessionOptions()
    so.intra_op_num_threads = threads
    so.inter_op_num_threads = 1
    so.log_severity_level = 3
    return ort.InferenceSession(str(p), sess_options=so, providers=["CPUExecutionProvider"])

def raw(s, x):
    return s.run(None, {s.get_inputs()[0].name:x})[0]

def doc_angle(s, im, policy="center"):
    h,w = im.shape[:2]
    if policy == "center":
        scale = 256 / min(h,w)
        im = cv2.resize(im,(round(w*scale),round(h*scale)))
        sy,sx = (im.shape[0]-224)//2,(im.shape[1]-224)//2
        im = im[sy:sy+224,sx:sx+224]
    else:
        # Experimental variant preserving the entire document at classifier input.
        im = cv2.resize(im,(224,224),interpolation=cv2.INTER_AREA)
    pred = raw(s, normalize(cv2.cvtColor(im,cv2.COLOR_BGR2RGB)))[0]
    idx = int(pred.argmax())
    return (0,90,180,270)[idx], float(pred[idx])

def resize_det(im):
    h,w=im.shape[:2]; scale=min(1.,960/max(h,w))
    h2=max(32,round(h*scale/32)*32); w2=max(32,round(w*scale/32)*32)
    return cv2.resize(im,(w2,h2),interpolation=cv2.INTER_AREA)

def ordered(points):
    points=np.array(sorted(points,key=lambda q:q[0]),np.float32)
    tl,bl=sorted(points[:2],key=lambda q:q[1])
    tr,br=sorted(points[2:],key=lambda q:q[1])
    return np.array([tl,tr,br,bl],np.float32)

def detect(s,im):
    h,w=im.shape[:2]
    prob=raw(s,normalize(resize_det(im)))[0,0]
    ph,pw=prob.shape
    contours=cv2.findContours((prob>.2).astype(np.uint8),cv2.RETR_LIST,cv2.CHAIN_APPROX_SIMPLE)[0]
    boxes=[]
    for cnt in contours[:3000]:
        x,y,bw,bh=cv2.boundingRect(cnt)
        if min(bw,bh)<3:
            continue
        mask=np.zeros((bh,bw),np.uint8)
        cv2.fillPoly(mask,[cnt-np.array([x,y])],1)
        if cv2.mean(prob[y:y+bh,x:x+bw],mask=mask)[0]<.45:
            continue
        ctr,(rw,rh),angle=cv2.minAreaRect(cnt)
        # Rectangular approximation of DB unclip; not upstream Paddle/OAR postprocess.
        pad=1.4*max(0.,cv2.contourArea(cnt))/max(1.,cv2.arcLength(cnt,True))
        box=cv2.boxPoints((ctr,(rw+2*pad,rh+2*pad),angle))
        box*=np.array([w/pw,h/ph],dtype=np.float32)
        boxes.append(ordered(box))
    # Stable row band ordering (not a document layout model).
    rows=[]
    for b in sorted(boxes,key=lambda q: q[:,1].mean()):
        y=float(b[:,1].mean())
        if rows and y-rows[-1][0]<20:
            rows[-1][1].append(b)
        else:
            rows.append((y,[b]))
    return [b for _,r in rows for b in sorted(r,key=lambda q:q[:,0].mean())]

def crop(im,b):
    w=max(1,int(max(np.linalg.norm(b[1]-b[0]),np.linalg.norm(b[2]-b[3]))))
    h=max(1,int(max(np.linalg.norm(b[3]-b[0]),np.linalg.norm(b[2]-b[1]))))
    points=np.array([[0,0],[w-1,0],[w-1,h-1],[0,h-1]],np.float32)
    x=cv2.warpPerspective(im,cv2.getPerspectiveTransform(b,points),(w,h),borderMode=cv2.BORDER_REPLICATE)
    return np.rot90(x) if h>=w*1.5 else x

def recognize(s,im,chars):
    h,w = im.shape[:2]
    width = min(3200,max(8,math.ceil(w/h*48)))
    padded = max(320,math.ceil(width/8)*8)
    inp = np.zeros((1,3,48,padded),np.float32)
    inp[0,:,:,:width] = (cv2.resize(im,(width,48)).transpose(2,0,1)/127.5-1.).astype(np.float32)
    pred = raw(s,inp)[0]
    if len(chars)!=pred.shape[-1]:
        raise RuntimeError(f"Vocabulary mismatch {len(chars)} / {pred.shape[-1]}")
    ids=pred.argmax(-1)
    return "".join(chars[i] for j,i in enumerate(ids) if i and (j==0 or ids[j-1]!=i))

def text_norm(text):
    return " ".join(unicodedata.normalize("NFC",text).split())

def dist(a,b):
    row=list(range(len(b)+1))
    for j,x in enumerate(a,1):
        nextrow=[j]
        for k,y in enumerate(b,1):
            nextrow.append(min(nextrow[-1]+1,row[k]+1,row[k-1]+(x!=y)))
        row=nextrow
    return row[-1]

def grade(truth,text):
    exp=text_norm(" ".join(truth["lines"])); got=text_norm(text)
    found=lambda needle: re.search(r"(?<!\w)"+re.escape(text_norm(needle))+r"(?!\w)",got)
    present=[bool(found(i)) for i in truth["fields"]]
    anchors=[match.start() if (match:=found(i)) else None for i in truth["order"]]
    ref_words,got_words=exp.split(),got.split()
    common=Counter(i.casefold() for i in ref_words)&Counter(i.casefold() for i in got_words)
    accent=lambda i:any(unicodedata.combining(ch) for ch in unicodedata.normalize("NFD",i))
    keys=("name","address","date","reference")
    # Known ordering in bundled synthetic generator only. Table rows have no date.
    types=("name","address","reference") if truth.get("cells") else keys
    by_type={k:{"exact":0,"total":0} for k in keys}
    for i,hit in enumerate(present):
        q=by_type[types[i%len(types)]]
        q["exact"]+=hit
        q["total"]+=1
    return {"char_errors":dist(exp,got),"ref_chars":len(exp),"word_errors":dist(ref_words,got_words),"ref_words":len(ref_words),
            "words_present":sum(common.values()),"accented_total":sum(accent(q) for q in ref_words),
            "accented_present":sum(n for q,n in common.items() if accent(q)),
            "fields_exact":sum(present),"fields_total":len(present),"fields_by_type":by_type,
            "anchors_found":sum(i is not None for i in anchors),"anchors_total":len(anchors),
            "anchor_pairs_total":max(0,len(anchors)-1),
            "anchor_pairs_ok":sum(a is not None and b is not None and a<b for a,b in zip(anchors,anchors[1:])),
            "anchor_order_ok": anchors==sorted(anchors) if all(i is not None for i in anchors) else None}

def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--weights",type=Path,required=True)
    p.add_argument("--fetch",action="store_true",help="Only downloads public pinned weights; takes no corpus input.")
    p.add_argument("--synthetic",type=Path)
    p.add_argument("--tier",choices=["small","medium"],default="small")
    p.add_argument("--orient",choices=["off","center","whole"],default="off")
    p.add_argument("--threads",type=int,default=2)
    p.add_argument("--repeat",type=int,default=3)
    p.add_argument("--output",type=Path)
    a=p.parse_args()
    models=config(Path(__file__).with_name("alt_models.json"))
    if a.fetch:
        if a.synthetic or a.output:
            p.error("--fetch does not take corpus input/output")
        return fetch_weights(a.weights,models)
    if not a.synthetic or not a.output or a.threads<1 or a.repeat<1:
        p.error("specify --synthetic and --output; repeat and threads must be positive")
    cv2.setNumThreads(1)
    start=time.perf_counter()
    span=lambda t:(time.perf_counter()-t)*1000
    tier=f"PP-OCRv6_{a.tier}_"
    paths = [a.weights/(tier+x+"_onnx") for x in ("det","rec")]
    if a.orient!="off":
        paths.append(a.weights/"PP-LCNet_x1_0_doc_ori_onnx")
    handle=[session(path/"inference.onnx",a.threads) for path in paths]
    det,rec=handle[:2]; ori=handle[2] if len(handle)==3 else None
    chars=[""]+yaml.safe_load((paths[1]/"inference.yml").read_text(encoding="utf-8"))["PostProcess"]["character_dict"]+[" "]
    init_ms=span(start)
    rows=[]
    for photo in sorted(a.synthetic.glob("*.png")):
        truth=json.loads(photo.with_suffix(".json").read_text(encoding="utf-8"))
        times=[]
        for _ in range(a.repeat):
            begin=time.perf_counter()
            im=cv2.imread(str(photo)); read=span(begin)
            if im is None:
                raise RuntimeError(f"could not decode {photo}")
            begin_ori=time.perf_counter()
            if ori:
                angle,confidence=doc_angle(ori, im, a.orient)
                # Labels describe image orientation, corrected by rotating CCW.
                if angle:
                    im=np.rot90(im,angle//90).copy()
            else:
                angle,confidence=None,None
            ori_ms=span(begin_ori)
            start_detect=time.perf_counter(); boxes=detect(det,im); det_ms=span(start_detect)
            start_rec=time.perf_counter(); lines=[recognize(rec,crop(im,b),chars) for b in boxes]; rec_ms=span(start_rec)
            times.append({"decode":read,"orientation":ori_ms,"detection":det_ms,"recognition":rec_ms,"total":span(begin)})
        # First per-case execution not used in hot medians when repeat > 1.
        hot=times[1:] if len(times)>1 else times
        rows.append({"synthetic_id":photo.stem,"angle":angle,"angle_score":confidence,"detected":len(boxes),
                    "metrics":grade(truth,"\n".join(lines)),
                    "latency_ms":{"first":times[0], "hot":{k:statistics.median(r[k] for r in hot) for k in hot[0]}}})
    if not rows:
        raise RuntimeError("no synthetic files")
    report={"system":platform.platform(),"python":platform.python_version(),"runtime":ort.__version__,
            "tier":a.tier,"orientation":a.orient,"cpu_intra_op_threads":a.threads,"cpu_inter_op_threads":1,
            "init_ms":init_ms,"peak_rss_mib_process":peak_rss_mib(),
            "weights_bytes":{m.name:(m/"inference.onnx").stat().st_size for m in paths},"rows":rows}
    a.output.write_text(json.dumps(report,ensure_ascii=False,indent=2)+"\n",encoding="utf-8")

if __name__=="__main__":
    main()
