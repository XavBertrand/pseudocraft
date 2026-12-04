#!/usr/bin/env python3
"""Replay installed Rust OCR. Private mode emits counts/timings only, network blocked."""
import argparse, json, os, re, sys
from pathlib import Path
sys.path.insert(0,str(Path(__file__).resolve().parents[2]/'research'/'ocr-benchmark'))
import bench
p=argparse.ArgumentParser(description=__doc__)
p.add_argument('mode',choices=['synthetic','private'])
p.add_argument('path',type=Path); p.add_argument('result',type=Path)
p.add_argument('--bin',type=Path,required=True); p.add_argument('--models',type=Path,required=True)
p.add_argument('--ort',type=Path,required=True)
p.add_argument('--repeats',type=int,default=3)
p.add_argument('--admission-only',action='store_true')
a=p.parse_args()
a.path=a.path.resolve(); a.bin=a.bin.resolve(); a.models=a.models.resolve(); a.ort=a.ort.resolve()
if a.mode=='private': a.repeats=1
os.environ.update(OMP_NUM_THREADS='1',OMP_THREAD_LIMIT='1',RAYON_NUM_THREADS='1')
bench.offline()
errors={'UnsupportedFile','ReadFailed','FileTooLarge','LocalPathRequired','InputTooLarge',
        'TooManyPages','StructureLimit','DecodedResourceLimit','WorkLimit','TextLimit','UnreliableMapping',
        'InvalidPdf','Encrypted','ImageContent','UnsupportedProfile','NoNativeText','IncompleteExtraction',
        'Render','Limit','Runtime','BadAssets','MissingAssets','Engine'}
files=[]
if a.mode=='private':
    for d in sorted(a.path.glob('D[0-9][0-9]')):
        paths=[x for x in d.iterdir() if x.is_file()]
        if len(paths)==1: files.append((d.name,paths[0],None))
else:
    for source in sorted(a.path.glob('*.json')):
        files.append((source.stem,source.with_suffix('.pdf'),json.loads(source.read_text())))
r={}
for key,f,truth in files:
    records=[]
    for _ in range(a.repeats):
        args=[a.bin]
        if a.admission_only: args+=['--admission-only']
        elif a.mode=='private': args+=['--stats']
        out,err,ms,rss,rc=bench.run([*args,a.models,a.ort,f],timeout=260)
        obs=[json.loads(line) for line in out.splitlines() if line.startswith('{')]
        status=next((x for x in re.findall('[A-Za-z]+',err) if x in errors),None)
        if a.mode=='private':
            # Allowlist only metadata of the --stats CLI. Never copy a text field.
            obs=[{k:v for k,v in x.items() if k in ('page','pageCount','kind','coverage',
                  'rotation','layout','notices','lineCount','nonemptyLines','nativeLines','ms','needsReview')} for x in obs]
        elif truth and not a.admission_only:
            for page in obs:
                lines=page.pop('lines',[])
                page_text='\n'.join(lines)
                candidate=page.pop('tableCandidate',None)
                idx=page.get('page',1)-1
                scoped=truth['pages'][idx] if 'pages' in truth and 0<=idx<len(truth['pages']) else truth
                if 'lines' in scoped:
                    page['quality']=bench.score(scoped,page_text)
                if cells:=scoped.get('cells'):
                    mapped={(c['row'],c['column']):lines[c['line']] for c in (candidate or {}).get('cells',[])
                            if 0<=c['line']<len(lines)}
                    head=next((k for k in range((candidate or {}).get('rows',0))
                               if [bench.fold(mapped.get((k,j),'')) for j in range(3)]==['contact','adresse','dossier']),None)
                    exact=sum(bench.norm(mapped.get((head+1+i,j),''))==bench.norm(f)
                              for i,row in enumerate(cells) for j,f in enumerate(row)) if head is not None else 0
                    page['candidateCells']={'gridProposed':candidate is not None,'headerConfirmed':head is not None,
                        'exact':exact,'total':sum(map(len,cells))}
                if marker:=scoped.get('repeatMarker'):
                    page['repeatMarkerCount']=bench.fold(page_text).count(bench.fold(marker))
        records.append(dict(wall_ms=ms,peak_child_mib=rss,exit=rc,refusal=status,pages=obs))
        if rc: break
    r[key]=records
    bench.write(a.result,r)
