#!/usr/bin/env python3
"""Synthetic-only UVDoc + fixed Tesseract CPU ablation; no network during scoring."""
import argparse
import hashlib
import json
from pathlib import Path
import platform
import resource
import statistics
import subprocess
import sys
import time

sys.path.insert(0,str(Path(__file__).resolve().parents[1]))
import bench
import cv2
import numpy as np
import onnxruntime as rt
import yaml

ASSETS={'UVDoc.onnx':'54cab30dc2cf347b4f3d6971c833b1c3d84f5ef17280f1f6d15796bff20e63d6',
        'UVDoc.yml':'be83d537b358f3ff87740e77e14a83ee9e9a7bb215c33d091b69e8bd5904fe39'}

def normalize_uvdoc(im):
    return np.ascontiguousarray(im.transpose(2,0,1)[None].astype(np.float32)/np.float32(255))

def uvdoc(model, im):
    data=normalize_uvdoc(im)
    rgb=model.run(None,{model.get_inputs()[0].name:data})[0]
    if rgb.shape[:2]!=(1,3) or not np.isfinite(rgb).all():
        raise RuntimeError(f'Unexpected UVDoc output {rgb.shape}')
    return np.ascontiguousarray((rgb[0].transpose(1,2,0)[:,:,::-1]*255).clip(0,255).astype(np.uint8))

def warp(im):
    """Known synthetic page distortion, preserving the original page text as truth."""
    h,w=im.shape[:2]
    corners=np.float32([[0,0],[w-1,0],[w-1,h-1],[0,h-1]])
    target=np.float32([[.13*w,.04*h],[.91*w,.10*h],[.98*w,.96*h],[.04*w,.91*h]])
    distorted=cv2.warpPerspective(im,cv2.getPerspectiveTransform(corners,target),(w,h),borderValue=(160,160,160))
    x,y=np.meshgrid(np.arange(w,dtype=np.float32),np.arange(h,dtype=np.float32))
    y=y-42*np.sin(2*np.pi*x/w).astype(np.float32)
    return cv2.remap(distorted,x,y,cv2.INTER_LINEAR,borderMode=cv2.BORDER_REPLICATE)

def affine(im):
    h,w=im.shape[:2]
    scale=600/max(w,h)
    thumb=cv2.resize(im,None,fx=scale,fy=scale,interpolation=cv2.INTER_AREA)
    t=cv2.cvtColor(thumb,cv2.COLOR_BGR2GRAY)
    th,tw=t.shape
    # Keep page frame/background from dominating text row variance on the warped case.
    t=t[th//8 : th-th//8,tw//8 : tw-tw//8]
    _,mask=cv2.threshold(t,0,255,cv2.THRESH_BINARY_INV+cv2.THRESH_OTSU)
    if np.count_nonzero(mask)<800:
        return im,0.
    h0,w0=mask.shape
    def merit(angle):
        m=cv2.getRotationMatrix2D((w0/2,h0/2),angle,1)
        v=cv2.warpAffine(mask,m,(w0,h0),borderValue=0)
        return float(np.var(v.sum(axis=1)/255))
    raw=merit(0)
    angle=float(max(np.arange(-6,6.1,.5),key=merit))
    if not raw or abs(angle)<1 or merit(angle)/raw<1.15:
        return im,0.
    m=cv2.getRotationMatrix2D((w/2,h/2),angle,1)
    return cv2.warpAffine(im,m,(w,h),borderValue=(255,255,255)),angle

def ocr(im,args):
    ok,png=cv2.imencode('.png',im)
    if not ok: raise RuntimeError('Cannot encode rectified image')
    cmd=[args.tess,'stdin','stdout','--tessdata-dir',str(args.tessdata),'-l','fra+eng','--oem','1','--psm','6','--dpi','200']
    t=time.perf_counter()
    res=subprocess.run(cmd,input=png.tobytes(),capture_output=True,check=True)
    return res.stdout.decode('utf-8'),(time.perf_counter()-t)*1000

def run(a):
    bench.offline()
    cv2.setNumThreads(1)
    for name,expected in ASSETS.items():
        with (a.weights/name).open('rb') as f:
            if hashlib.file_digest(f,'sha256').hexdigest()!=expected:
                raise RuntimeError(f'Invalid hash for {name}')
    if yaml.safe_load((a.weights/'UVDoc.yml').read_text())['Global']['model_name']!='UVDoc':
        raise RuntimeError('Unexpected public configuration')
    model_options=rt.SessionOptions()
    model_options.intra_op_num_threads=model_options.inter_op_num_threads=1
    model_options.log_severity_level=3
    start=time.perf_counter()
    model=rt.InferenceSession(str(a.weights/'UVDoc.onnx'),sess_options=model_options,providers=['CPUExecutionProvider'])
    init=(time.perf_counter()-start)*1000
    results={}
    for name,source in (('clean','clean'),('skew4','skew4'),('wave-and-perspective','clean')):
        im=cv2.imread(str(a.synthetic/(source+'.png')))
        if im is None or im.shape[:2]!=(2200,1650): raise RuntimeError('Expected PR17 synthetic PNG')
        if name!=source: im=warp(im)
        truth=json.loads((a.synthetic/(source+'.json')).read_text(encoding='utf-8'))
        rows={}
        for profile in ('raw','affine','uvdoc'):
            timings=[]
            for _ in range(3):
                tick=time.perf_counter()
                if profile=='raw': candidate,angle=im,None
                elif profile=='affine': candidate,angle=affine(im)
                else: candidate,angle=uvdoc(model,im),None
                timings.append((time.perf_counter()-tick)*1000)
            text,ocr_ms=ocr(candidate,a)
            rows[profile]={'angle':angle,'shape_hw':candidate.shape[:2],
                           'rectification_first_ms':round(timings[0],2),
                           'rectification_hot_ms':round(statistics.median(timings[1:]),2),
                           'subprocess_ocr_ms':round(ocr_ms,2),
                           'metrics':bench.score(truth,text)}
        results[name]=rows
    payload={'cpu_threads_ort':1,'ort':rt.__version__,'opencv':cv2.__version__,'python':platform.python_version(),
             'uvdoc_session_init_ms':round(init,2),'uvdoc_onnx_bytes':(a.weights/'UVDoc.onnx').stat().st_size,
             'peak_rss_uvdoc_process_mib':round(resource.getrusage(resource.RUSAGE_SELF).ru_maxrss/1024,2),
             'data':results}
    a.output.write_text(json.dumps(payload,indent=2,ensure_ascii=False)+'\n',encoding='utf-8')

if __name__=='__main__':
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('--weights',type=Path,required=True)
    p.add_argument('--synthetic',type=Path,required=True)
    p.add_argument('--tessdata',type=Path,required=True)
    p.add_argument('--tess',default='tesseract')
    p.add_argument('--output',type=Path,required=True)
    run(p.parse_args())
