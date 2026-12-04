#!/usr/bin/env python3
"""Aggregate-only PP-OCRv6 CPU probe for local PDF inputs. Prints no OCR text."""
import argparse, collections, json, os, resource, time
from pathlib import Path
import fitz
import bench

p=argparse.ArgumentParser(description=__doc__)
p.add_argument('source',type=Path); p.add_argument('weights',type=Path)
p.add_argument('output',type=Path); p.add_argument('--models',nargs='+',choices=['small','medium'],default=['small'])
p.add_argument('--threads',type=int,default=1)
a=p.parse_args()
os.environ.update(OMP_THREAD_LIMIT=str(a.threads),OMP_NUM_THREADS=str(a.threads),OPENBLAS_NUM_THREADS=str(a.threads))
bench.offline()
import alt_paddle as q
q.cv2.setNumThreads(a.threads)
w=a.weights
started=time.perf_counter()
ori=q.session(w/'PP-LCNet_x1_0_doc_ori_onnx/inference.onnx',a.threads)
init_ordinal=round((time.perf_counter()-started)*1000,1)
runtime={}
for model in a.models:
    started=time.perf_counter()
    d=q.session(w/f'PP-OCRv6_{model}_det_onnx/inference.onnx',a.threads)
    r=q.session(w/f'PP-OCRv6_{model}_rec_onnx/inference.onnx',a.threads)
    c=['']+q.yaml.safe_load((w/f'PP-OCRv6_{model}_rec_onnx/inference.yml').read_text(encoding='utf-8'))['PostProcess']['character_dict']+[' ']
    runtime[model]=(d,r,c,round((time.perf_counter()-started)*1000,1))
def recall(native,got):
    ref=collections.Counter(bench.fold(native).split())
    seen=collections.Counter(bench.fold(got).split())
    return sum(ref.values()),sum((ref&seen).values())
output={'init_ms':{'orientation':init_ordinal,**{v:k[3] for v,k in runtime.items()}},'docs':{}}
for folder in sorted(a.source.glob('D[0-9][0-9]')):
    inputs=[p for p in folder.iterdir() if p.is_file()]
    if len(inputs)!=1: continue
    recs=[]; started=time.perf_counter()
    try: doc=fitz.open(inputs[0])
    except Exception: continue
    for page in doc:
        tick=time.perf_counter()
        if page.rect.width*200/72>4000 or page.rect.height*200/72>4000:
            recs.append({'page':page.number+1,'status':'render-limit'}); continue
        pix=page.get_pixmap(dpi=200,colorspace=fitz.csRGB,alpha=False)
        image=q.np.frombuffer(pix.samples,q.np.uint8).reshape((pix.height,pix.width,3))[:,:,::-1].copy()
        native=page.get_text(sort=True); elapsed=round((time.perf_counter()-tick)*1000,1)
        tick=time.perf_counter(); ang,conf=q.doc_angle(ori,image,'center')
        # Models predict the rotation to undo, NumPy positive angle is CCW.
        rotated=q.np.rot90(image,ang//90).copy() if ang else image
        angle_ms=round((time.perf_counter()-tick)*1000,1)
        row={'page':page.number+1,'render_ms':elapsed,'lcnet_deg':ang,
             'lcnet_score':round(float(conf),4),'lcnet_ms':angle_ms,'engines':{}}
        for name,(det,rec,chars,_) in runtime.items():
            for profile,image in [('raw',image),('lcnet',rotated)]:
                tick=time.perf_counter()
                boxes=q.detect(det,image)
                lines=[q.recognize(rec,q.crop(image,b),chars) for b in boxes]
                text=' '.join(lines)
                n,match=recall(native,text)
                row['engines'][name+'-'+profile]={'infer_ms':round((time.perf_counter()-tick)*1000,1),
                    'lines':sum(bool(x.strip()) for x in lines),'extracted_words':len(bench.norm(text).split()),
                    'native_tokens':[match,n]}
        recs.append(row)
    output['docs'][folder.name]={'pages':recs,'wall_ms':round((time.perf_counter()-started)*1000,1)}
    output['peak_rss_process_mib']=round(resource.getrusage(resource.RUSAGE_SELF).ru_maxrss/1024,1)
    bench.write(a.output,output)
