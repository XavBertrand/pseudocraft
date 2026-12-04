"""Measure the standalone Rust PDFium worker under the verified Linux harness."""
import argparse
import json
from pathlib import Path
import re
import statistics
from isolation import run

def frame_valid(data):
    m=re.match(rb'P5\n(\d{1,4}) (\d{1,4})\n255\n',data)
    if not m:return False
    w,h=map(int,m.groups())
    return 0<w<=3000 and 0<h<=3000 and w*h<=6000000 and len(data)==m.end()+w*h

def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('--bin',type=Path,required=True)
    p.add_argument('--library',type=Path,required=True)
    p.add_argument('--input',type=Path,required=True)
    p.add_argument('--output',type=Path,required=True)
    p.add_argument('--synthetic-fixtures',action='store_true')
    a=p.parse_args()
    mounts=[(a.bin,'/pdfium-worker'),(a.library,'/pdfium/libpdfium.so')]
    call=['/pdfium-worker','--library','/pdfium/libpdfium.so']
    if a.synthetic_fixtures:
        inputs=[(f.stem,f) for f in sorted(a.input.glob('*.pdf'))]
    else:
        inputs=[]
        for d in sorted(a.input.glob('D[0-9][0-9]')):
            f=[v for v in d.iterdir() if v.is_file()]
            if len(f)==1:inputs.append((d.name,f[0]))
    result={}
    for k,f in inputs:
        if f.stat().st_size>16*1024**2: continue
        data=f.read_bytes()
        exit,out,err,ms,rss=run(call+['inspect'],mounts,data,timeout=18)
        meta=json.loads(out) if exit==0 else {}
        views=[]
        if exit!=0:
            try: reason=json.loads(err).get('code','inspect_refused')
            except (ValueError,TypeError): reason='inspect_refused'
        for page in meta.get('pages',[]):
            i=page['index']
            if not isinstance(i,int) or not 0<=i<32:raise ValueError("invalid worker page index")
            e,frame,error,t,ram=run(call+['render',str(i),'200'],mounts,data,timeout=18,output=8*1024**2)
            v={'page':i+1,'rendered':e==0 and frame_valid(frame),'wall_ms':t,'sampled_tree_rss_mib':ram,'exit':e}
            if e!=0:
                try:v['reason']=json.loads(error).get('code','render_refused')
                except (ValueError,TypeError):v['reason']='render_refused'
            views.append(v)
        r={'opened':exit==0,'page_count':meta.get('page_count',0),'inspect_wall_ms':ms,
           'inspect_rss_mib':rss,'exit':exit,'pages':views,'rendered':sum(v['rendered'] for v in views)}
        if exit:r['reason']=reason
        if views:r['page_p50_ms']=round(statistics.median(v['wall_ms'] for v in views),1)
        result[k]=r
        a.output.write_text(json.dumps(result,ensure_ascii=True,indent=2)+'\n')

if __name__=='__main__':main()
