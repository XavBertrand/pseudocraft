#!/usr/bin/env python3
"""Run already-installed local OCR CLIs on private PDFs; only counters leave RAM."""
import argparse, collections, json, os, time
from pathlib import Path
import fitz
import bench

p=argparse.ArgumentParser(description=__doc__)
p.add_argument('engine',choices=['indra','ocria'])
p.add_argument('input',type=Path); p.add_argument('output',type=Path)
p.add_argument('cli',type=Path); p.add_argument('cache',type=Path)
a=p.parse_args()
os.environ.update(OMP_THREAD_LIMIT='1',OMP_NUM_THREADS='1',OPENBLAS_NUM_THREADS='1',
                  HF_HUB_OFFLINE='1',TRANSFORMERS_OFFLINE='1')
if a.engine=='ocria': os.environ['HOME']=str(a.cache)
bench.offline(allow_local_pair=(a.engine=='ocria'))
def strings(obj):
    if isinstance(obj,dict):
        t=obj.get('text')
        if isinstance(t,str): yield t
        else:
            for v in obj.values(): yield from strings(v)
    elif isinstance(obj,list):
        for v in obj: yield from strings(v)
def page_map(raw,engine):
    if engine=='indra':
        obs={}
        for ln in raw.splitlines():
            try:
                j=json.loads(ln); obs[int(j['page'])]='\n'.join(x['text'] for x in j['lines'])
            except (TypeError,KeyError,ValueError): pass
        return {(k+1 if 0 in obs else k):v for k,v in obs.items()}
    try:
        doc=json.loads(raw)
        proc=doc['pages'] if isinstance(doc,dict) else doc
        return {i:'\n'.join(strings(page)) for i,page in enumerate(proc,1)}
    except (TypeError,KeyError,ValueError): return {}
result={}
for d in sorted(a.input.glob('D[0-9][0-9]')):
    f=[x for x in d.iterdir() if x.is_file()]
    if len(f)!=1: continue
    f=f[0]
    try:
        doc=fitz.open(f)
        truth=[pg.get_text(sort=True) for pg in doc]
    except Exception: continue
    if a.engine=='indra':
        cmd=[a.cli,f,'--model-dir',a.cache,'--cores','1','--dpi','200','--no-math','--keep-furniture','--format','json']
    else:
        cmd=[a.cli,'parse',f,'--ocr-backend','ocria-nano','--format','json','--extract-blocks','--dpi','200','--num-workers','1','--quiet']
    out,_,ms,rss,exit_code=bench.run(cmd,timeout=420)
    pages=page_map(out,a.engine)
    r={'process_ms':ms,'peak_child_mib':rss,'exit':exit_code,'pages':[]}
    for i,ref in enumerate(truth,1):
        wanted=collections.Counter(bench.fold(ref).split()); text=pages.get(i)
        row={'page':i,'extracted':i in pages,'native_token_count':sum(wanted.values())}
        if text is not None:
            seen=collections.Counter(bench.fold(text).split())
            row.update(words=sum(seen.values()),native_tokens_matched=sum((wanted&seen).values()))
        r['pages'].append(row)
    result[d.name]=r
    bench.write(a.output,result)
