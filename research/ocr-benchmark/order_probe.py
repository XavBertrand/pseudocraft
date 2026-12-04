#!/usr/bin/env python3
"""Ablate sorting with fixed predictions and an oracle two-column split."""
import argparse, json, os
from pathlib import Path
import bench
p=argparse.ArgumentParser(description=__doc__)
p.add_argument('synthetic',type=Path); p.add_argument('weights',type=Path); p.add_argument('out',type=Path)
a=p.parse_args()
os.environ.update(OMP_NUM_THREADS='1',OPENBLAS_NUM_THREADS='1')
bench.offline()
import alt_paddle as q
q.cv2.setNumThreads(1)
w=a.weights
r=w/'PP-OCRv6_small_rec_onnx'
rec=q.session(r/'inference.onnx',1)
det=q.session(w/'PP-OCRv6_small_det_onnx/inference.onnx',1)
chars=['']+q.yaml.safe_load((r/'inference.yml').read_text(encoding='utf-8'))['PostProcess']['character_dict']+[' ']
o={}
for key in ('columns','en-columns'):
    im=q.cv2.imread(str(a.synthetic/(key+'.png')))
    truth=json.loads((a.synthetic/(key+'.json')).read_text(encoding='utf-8'))
    h,ww=im.shape[:2]
    items=[]
    for b in q.detect(det,im):
        x,y=b.mean(0)
        items.append((float(x),float(y),q.recognize(rec,q.crop(im,b),chars)))
    row='\n'.join(i[2] for i in items)
    resolved=sorted(items,key=lambda z:(0 if z[1]<h*.11 else (1 if z[0]<ww/2 else 2),z[1]))
    col='\n'.join(i[2] for i in resolved)
    o[key]={'row_sort':bench.score(truth,row),'oracle_columns':bench.score(truth,col)}
bench.write(a.out,o)
