#!/usr/bin/env python3
"""Clinical-sized ablation: v6 small vs optional projection deskew, same weights."""
import argparse, json, statistics, time
from pathlib import Path
import bench
p=argparse.ArgumentParser(description=__doc__)
p.add_argument('synthetic',type=Path); p.add_argument('weights',type=Path)
p.add_argument('out',type=Path); a=p.parse_args()
bench.offline()
import alt_paddle as q
import numpy as np
cv2=q.cv2
cv2.setNumThreads(1)
def rotate(im,deg):
    h,w=im.shape[:2]
    m=cv2.getRotationMatrix2D((w/2,h/2),deg,1.0)
    return cv2.warpAffine(im,m,(w,h),borderValue=(255,255,255))
def skew_angle(im):
    preserve=600/max(im.shape[:2])
    thumb=cv2.resize(im,None,fx=preserve,fy=preserve,interpolation=cv2.INTER_AREA)
    t=cv2.cvtColor(thumb,cv2.COLOR_BGR2GRAY)
    _,b=cv2.threshold(t,0,255,cv2.THRESH_BINARY_INV+cv2.THRESH_OTSU)
    if np.count_nonzero(b)<800: return 0,0
    h,w=b.shape
    def merit(deg):
        m=cv2.getRotationMatrix2D((w/2,h/2),deg,1)
        rs=cv2.warpAffine(b,m,(w,h),borderValue=0).sum(axis=1)/255
        return float(np.var(rs))
    base=merit(0)
    if base<=0: return 0,0
    ang=max(np.arange(-6,6.1,0.5),key=merit)
    score=merit(ang)/base-1
    return (float(ang) if abs(ang)>=1 and score>=0.15 else 0),round(score,3)
det=q.session(a.weights/'PP-OCRv6_small_det_onnx/inference.onnx',1)
rc=a.weights/'PP-OCRv6_small_rec_onnx'
rec=q.session(rc/'inference.onnx',1)
chars=['']+q.yaml.safe_load((rc/'inference.yml').read_text(encoding='utf-8'))['PostProcess']['character_dict']+[' ']
o={}
for key in ('clean','skew4','degraded','ruled','merged','columns'):
    img=cv2.imread(str(a.synthetic/(key+'.png')))
    truth=json.loads((a.synthetic/(key+'.json')).read_text(encoding='utf-8'))
    t=time.perf_counter(); angle,gain=skew_angle(img)
    row={'angle':angle,'merit_gain':gain,'pre_ms':round((time.perf_counter()-t)*1000,1)}
    for flavor,x in [('raw',img),('rectified',rotate(img,angle) if angle else img)]:
        ts=[]
        for _ in range(2):
            t=time.perf_counter()
            text='\n'.join(q.recognize(rec,q.crop(x,b),chars) for b in q.detect(det,x))
            ts.append((time.perf_counter()-t)*1000)
        row[flavor]={**bench.score(truth,text),'infer_ms':round(statistics.median(ts),1)}
    o[key]=row
    bench.write(a.out,o)
