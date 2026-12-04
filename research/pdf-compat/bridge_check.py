"""Public synthetic rotation qualification; never returns text or images."""
import argparse
import json
from pathlib import Path
from isolation import run
from worker_check import frame_valid

p=argparse.ArgumentParser(description=__doc__)
p.add_argument('--synthetic',type=Path,required=True)
p.add_argument('--worker',type=Path,required=True)
p.add_argument('--library',type=Path,required=True)
p.add_argument('--bridge',type=Path,required=True)
p.add_argument('--ort',type=Path,required=True)
p.add_argument('--models',type=Path,required=True)
p.add_argument('--out',type=Path,required=True)
a=p.parse_args()
results={}
for name in ('left270','right90','upside180'):
    pdf=a.synthetic/(name+'.pdf')
    truth=a.synthetic/(name+'.json')
    worker=[(a.worker,'/pdfium-worker'),(a.library,'/pdfium/libpdfium.so')]
    code,frame,err,ms,rss=run(
        ['/pdfium-worker','--library','/pdfium/libpdfium.so','render','0','200'],
        worker,pdf.read_bytes(),timeout=20,output=8*1024**2)
    if code or not frame_valid(frame):raise RuntimeError('invalid synthetic frame: '+name)
    mounts=[(a.bridge,'/bridge'),(a.models,'/models'),(a.ort,'/ort/lib.so'),(truth,'/case.json')]
    cases={'render_ms':ms,'render_rss_mib':rss}
    for mode in ('auto','manual_zero'):
        command=['/bridge']+(['--rotation','0'] if mode=='manual_zero' else [])
        command+=['--synthetic-fields','/case.json','/models','/ort/lib.so']
        e,o,er,t,r=run(command,mounts,frame,timeout=40)
        if e:raise RuntimeError('bridge failed: '+name+' '+mode+' '+er[:240].decode('utf-8','replace'))
        val=json.loads(o)
        clean={k:v for k,v in val.items() if k in
            {'schema','status','fieldsExact','fieldsTotal','orientation','lineCount','emptyLineCount','coverage','layout','pageMs','analysisMs','nonemptyLineCount'}}
        clean['wall_ms']=t;clean['sampled_tree_rss_mib']=r
        if 'fieldsExact' not in clean or 'fieldsTotal' not in clean:raise RuntimeError('unexpected bridge metrics')
        cases[mode]=clean
    results[name]=cases
a.out.write_text(json.dumps(results,indent=2,ensure_ascii=True)+'\n')
