#!/usr/bin/env python3
"""Paired CPU recognizer benchmark on the bundled generator's oracle crops."""
import argparse
from collections import Counter
import hashlib
import json
import math
from pathlib import Path
import platform
import resource
import statistics
import sys
import time

sys.path.insert(0,str(Path(__file__).resolve().parents[1]))
import bench
import cv2
import numpy as np
import onnxruntime as rt
from PIL import Image, ImageFont
import yaml

EXPECTED = {
    'v5': ('latin_PP-OCRv5_rec_mobile.onnx','b20bd37c168a570f583afbc8cd7925603890efbcdc000a59e22c269d160b5f5a'),
    'v6': ('PP-OCRv6_small_rec.onnx','5435fd747c9e0efe15a96d0b378d5bd157e9492ed8fd80edf08f30d02fa24634'),
    'v6_dict': ('PP-OCRv6_small_rec.yml','ab078671bb49f06228eadccd34f1bb501e157f7a047095ffb943ba81512c77d1'),
}
QUARTER_CORRECTIONS = {
    'right90': Image.Transpose.ROTATE_90,
    'left270': Image.Transpose.ROTATE_270,
    'upside180': Image.Transpose.ROTATE_180,
}
KEYS=('name','address','date','reference')

def verified(root, key):
    name,sha=EXPECTED[key]; p=root/name
    with p.open('rb') as f:
        if hashlib.file_digest(f,'sha256').hexdigest()!=sha:
            raise RuntimeError(f"Incorrect pinned hash for {name}")
    return p

def placements(case,n):
    if case in {"clean","degraded","skew4",*QUARTER_CORRECTIONS}:
        return [(108,140+j*104,49 if j==0 else 41,j==0) for j in range(n)]
    if case in ('columns','en-columns'):
        return [(90,116,49,True)]+[(90+830*col,303+105*j,41,j==0) for col in range(2) for j in range(6)]
    if case=='mixed':
        return [(0,0,50,False)]+[(108,240+j*115,41,False) for j in range(n-1)]
    if case in ('ruled','merged','unruled'):
        return ([(96,112,47,True)]+([(102,263,31,True)] if case=='merged' else [])
                +[(x+10,330+i*104+28,33,i==0) for i in range(5) for x in (92,520,1085)])
    raise ValueError(f"No synthetic fixture layout for {case}")

def oracle_crops(case, photo, truth, fonts):
    with Image.open(photo) as f:
        im=f.convert('RGB')
    if case in QUARTER_CORRECTIONS:
        im=im.transpose(QUARTER_CORRECTIONS[case])
    elif case=='skew4':
        im=im.rotate(-4,resample=Image.Resampling.BICUBIC,fillcolor='white')
    xyfs=placements(case,len(truth['lines']))
    if len(xyfs)!=len(truth['lines']):
        raise RuntimeError('Synthetic generator has changed; verify coordinates')
    for j,(text,(x,y,px,bold)) in enumerate(zip(truth['lines'],xyfs)):
        if case=='mixed' and j==0:
            # Helvetica text placed via fixture_pdf.py at 37,45pt, 18pt; 200 dpi.
            box=(93,79,1070,141)
        else:
            font=ImageFont.truetype(str(fonts/('DejaVuSans-Bold.ttf' if bold else 'DejaVuSans.ttf')),px)
            l,t,r,b=font.getbbox(text)
            pad=math.ceil((b-t)*.13+1)
            box=(max(0,x+l-pad),max(0,y+t-pad),min(im.width,x+r+pad),min(im.height,y+b+pad))
        yield np.asarray(im.crop(box))

def axis_weights(source, target):
    """Image 0.25 Triangle's center, reduction support and edge normalization."""
    ratio=np.float32(source)/np.float32(target)
    scale=max(np.float32(1),ratio)
    for i in range(target):
        center=(np.float32(i)+np.float32(.5))*ratio
        left=min(source-1,max(0,math.floor(center-scale)))
        right=min(source,max(left+1,math.ceil(center+scale)))
        d=(np.arange(left,right,dtype=np.float32)-(center-np.float32(.5)))/scale
        weights=np.maximum(np.float32(0),np.float32(1)-np.abs(d))
        yield left,right,weights/weights.sum(dtype=np.float32)

def rust_triangle(gray, w, h):
    src_h,src_w=gray.shape
    if (src_w,src_h)==(w,h):
        return gray
    vertical=np.empty((h,src_w),np.float32)
    for i,(l,r,ws) in enumerate(axis_weights(src_h,h)):
        vertical[i,:]=(gray[l:r,:]*ws[:,None]).sum(axis=0,dtype=np.float32)
    out=np.empty((h,w),np.float32)
    for i,(l,r,ws) in enumerate(axis_weights(src_w,w)):
        out[:,i]=(vertical[:,l:r]*ws[None,:]).sum(axis=1,dtype=np.float32)
    return np.floor(np.clip(out,0,255)+np.float32(.5)).astype(np.uint8)

def input_tensor(crop, engine):
    h,w=crop.shape[:2]
    if engine=='v5':
        active=math.ceil(48*w/h)
        if h>180 or active>2048:
            return None
        width=max(320,active)
        x=crop.astype(np.uint32)
        gray=((77*x[:,:,0]+150*x[:,:,1]+29*x[:,:,2])//256).astype(np.uint8)
        line=rust_triangle(gray,active,48).astype(np.float32)/np.float32(127.5)-np.float32(1)
    else:
        # Official PaddleX one-line OCRReisizeNormImg and FP32 BGR resize.
        width=min(3200,int(48*max(320/48,w/h)))
        active=min(width,math.ceil(48*w/h))
        colors=cv2.resize(crop[:,:,::-1],(active,48),interpolation=cv2.INTER_LINEAR).astype(np.float32)
        line=((colors/np.float32(255)-np.float32(.5))/np.float32(.5)).transpose(2,0,1)
    tensor=np.zeros((1,3,48,width),np.float32)
    tensor[0,:,:,:active]=line
    return tensor

def decode(logits, alphabet):
    if logits.ndim!=3 or logits.shape[0]!=1 or logits.shape[-1]!=len(alphabet):
        raise RuntimeError(f'Unexpected shape {logits.shape}; classes: {len(alphabet)}')
    if not np.isfinite(logits).all():
        raise RuntimeError('Non-finite model output')
    a=logits[0].argmax(axis=-1)
    return ''.join(alphabet[i] for j,i in enumerate(a) if i and (j==0 or i!=a[j-1]))

def grade(truth, observed):
    tally=Counter()
    for ref, got in zip(truth['lines'],observed):
        tally.update(bench.summarize([ref],got))
        tally.update({'line_count':1,'lines_exact':int(bench.norm(ref)==bench.norm(got))})
    types=('name','address','reference') if truth['cells'] else KEYS
    values=[]
    for i,s in enumerate(truth['fields']):
        candidates=[j for j,t in enumerate(truth['lines']) if bench.known(s,t,strict=True)]
        if len(candidates)!=1:
            raise RuntimeError(f'Ambiguous synthetic field index {i}: expected a single oracle crop')
        found=bench.known(s,observed[candidates[0]],strict=True)
        typ=types[i%len(types)]
        values.append({'field_index':i+1,'line_index':candidates[0]+1,'type':typ,'exact':found})
        tally.update({'fields_total':1,'fields_exact':int(found),f'{typ}_total':1,f'{typ}_exact':int(found)})
    return dict(tally),values

def run(a):
    bench.offline()
    cv2.setNumThreads(1)
    path=verified(a.weights,a.engine)
    opt=rt.SessionOptions()
    opt.intra_op_num_threads=opt.inter_op_num_threads=1
    opt.log_severity_level=3
    start=time.perf_counter()
    model=rt.InferenceSession(str(path),sess_options=opt,providers=['CPUExecutionProvider'])
    chars=(model.get_modelmeta().custom_metadata_map['character'].splitlines() if a.engine=='v5'
           else yaml.safe_load(verified(a.weights,'v6_dict').read_text(encoding='utf-8'))['PostProcess']['character_dict'])
    chars=['']+chars+[' ']
    init=(time.perf_counter()-start)*1000
    docs={}; total=Counter(); all_hot=[]; all_cold=[]; rejected=0
    for p in sorted(a.synthetic.glob('*.json')):
        truth=json.loads(p.read_text(encoding='utf-8'))
        observed=[]; crops_sha=hashlib.sha256(); hot=[]; first=[]
        for crop in oracle_crops(p.stem,p.with_suffix('.png'),truth,a.fonts):
            crops_sha.update(repr(crop.shape).encode()); crops_sha.update(crop.tobytes())
            inp=input_tensor(crop,a.engine)
            if inp is None:
                observed.append(''); rejected+=1; continue
            elapsed=[]
            for _ in range(a.repeat):
                tick=time.perf_counter()
                values=model.run(None,{model.get_inputs()[0].name:inp})[0]
                elapsed.append((time.perf_counter()-tick)*1000)
            first.append(elapsed[0])
            hot.append(statistics.median(elapsed[1:]))
            observed.append(decode(values,chars))
        metrics,fields=grade(truth,observed)
        total.update(metrics)
        all_hot.extend(hot); all_cold.extend(first)
        docs[p.stem]={'oracle_rgb_crops_sha256':crops_sha.hexdigest(),'metrics':metrics,'fields':fields,
                     'median_hot_ort_ms_per_crop':round(statistics.median(hot),4)}
    if len(docs)!=12 or total['fields_total']!=80:
        raise RuntimeError('Expected the original twelve synthetic cases and 80 fields')
    result={'engine':a.engine,'onnx_hash':EXPECTED[a.engine][1],'onnx_bytes':path.stat().st_size,
            'onnxruntime':rt.__version__,'python':platform.python_version(),'numpy':np.__version__,
            'opencv':cv2.__version__,'system':platform.platform(),'intra_threads':1,'inter_threads':1,
            'repeat_per_crop':a.repeat,'init_ms':round(init,3),'rejected_for_shape':rejected,
            'process_peak_mib':round(resource.getrusage(resource.RUSAGE_SELF).ru_maxrss/1024,2),
            'median_first_ort_ms_per_crop':round(statistics.median(all_cold),4),
            'median_hot_ort_ms_per_crop':round(statistics.median(all_hot),4),
            'sum_hot_ort_ms_all_crops':round(sum(all_hot),3),'total':dict(total),'synthetic_documents':docs}
    a.output.write_text(json.dumps(result,indent=2,ensure_ascii=False)+'\n',encoding='utf-8')

if __name__=='__main__':
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('--engine',choices=('v5','v6'),required=True)
    p.add_argument('--weights',type=Path,required=True)
    p.add_argument('--synthetic',type=Path,required=True)
    p.add_argument('--output',type=Path,required=True)
    p.add_argument('--fonts',type=Path,default=Path('/usr/share/fonts/truetype/dejavu'))
    p.add_argument('--repeat',type=int,default=3)
    a=p.parse_args()
    if a.repeat<2: p.error('At least two model calls per crop to measure warm timing')
    run(a)
