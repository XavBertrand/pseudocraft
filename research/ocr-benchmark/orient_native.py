#!/usr/bin/env python3
"""Same stock Rust OCR with LCNet rotation on three made-up scans."""
import argparse, io, json, os, tempfile, time
from pathlib import Path
from PIL import Image
import bench
from fixture_pdf import write_pdf

p=argparse.ArgumentParser(description=__doc__)
p.add_argument('synthetic',type=Path);p.add_argument('weights',type=Path)
p.add_argument('native',type=Path);p.add_argument('models',type=Path);p.add_argument('ort',type=Path);p.add_argument('out',type=Path)
a=p.parse_args()
os.environ.update(OMP_NUM_THREADS='1',OPENBLAS_NUM_THREADS='1')
bench.offline()
import alt_paddle as q
q.cv2.setNumThreads(1)
s=q.session(a.weights/'PP-LCNet_x1_0_doc_ori_onnx/inference.onnx',1)
d={}
with tempfile.TemporaryDirectory() as work:
    for key in ('left270','right90','upside180'):
        source=a.synthetic/(key+'.png')
        truth=json.loads(source.with_suffix('.json').read_text(encoding='utf-8'))
        t=time.perf_counter(); im=q.cv2.imread(str(source))
        ang,conf=q.doc_angle(s,im,'center'); pre=round((time.perf_counter()-t)*1000,1)
        if not ang: corrected=im
        else: corrected=q.np.rot90(im,ang//90).copy()
        target=Path(work)/'corrected.pdf'
        write_pdf(target,Image.fromarray(corrected[:,:,::-1]),None)
        got,_,ms,rss,rc=bench.preview(target,a)
        text=bench.split_preview(got).get(1,'')
        d[key]={'angle':ang,'orientation_score':float(conf),'decode_orientation_ms':pre,'ocr_wall_ms':ms,'exit':rc,
                'peak_child_mib':rss,**bench.score(truth,text)}
bench.write(a.out,d)
