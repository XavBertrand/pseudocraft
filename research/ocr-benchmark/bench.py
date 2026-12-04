#!/usr/bin/env python3
"""Offline scoring. Public run uses only generated truth; private mode emits counters."""
import argparse, collections, ctypes, errno, io, json, os, re, subprocess, time, unicodedata
from pathlib import Path
import fitz
import psutil
from PIL import Image

def offline(allow_local_pair=False):
    """Fail closed on Linux; inherited by exec and threads. No downloading in this runner."""
    lib=ctypes.CDLL('libseccomp.so.2')
    lib.seccomp_init.argtypes=[ctypes.c_uint32]
    lib.seccomp_init.restype=ctypes.c_void_p
    lib.seccomp_syscall_resolve_name.argtypes=[ctypes.c_char_p]
    lib.seccomp_rule_add.argtypes=[ctypes.c_void_p,ctypes.c_uint32,ctypes.c_int,ctypes.c_uint]
    lib.seccomp_load.argtypes=[ctypes.c_void_p]
    lib.seccomp_release.argtypes=[ctypes.c_void_p]
    ctx=lib.seccomp_init(0x7fff0000)
    if not ctx: raise RuntimeError('seccomp init failed')
    denied = [b'socket', b'io_uring_setup']
    if not allow_local_pair: denied.append(b'socketpair')
    for s in denied:
        n=lib.seccomp_syscall_resolve_name(s)
        if n<0 or lib.seccomp_rule_add(ctx,0x50000|errno.EPERM,n,0): raise RuntimeError('seccomp rule failed')
    if lib.seccomp_load(ctx): raise RuntimeError('seccomp load failed')
    lib.seccomp_release(ctx)
    import socket
    try:
        s=socket.socket()
    except PermissionError:
        return
    s.close()
    raise RuntimeError('unexpected network capability')

def norm(s): return ' '.join(unicodedata.normalize('NFC',s).split())
def fold(s): return norm(s).casefold()
def known(s,t,strict=False):
    clean=norm if strict else fold
    return re.search(r'(?<!\w)'+re.escape(clean(s))+r'(?!\w)',clean(t)) is not None
def distance(a,b):
    if len(a)<len(b): a,b=b,a
    prev=list(range(len(b)+1))
    for i,x in enumerate(a,1):
        curr=[i]
        for j,y in enumerate(b,1): curr.append(min(prev[j]+1,curr[-1]+1,prev[j-1]+(x!=y)))
        prev=curr
    return prev[-1]
def summarize(refs, text):
    ref=norm(' '.join(refs)); obs=norm(text)
    if not ref: return None
    rw=ref.split(); ow=obs.split()
    c,w=distance(ref,obs),distance(rw,ow)
    com=collections.Counter(w.casefold() for w in rw)&collections.Counter(w.casefold() for w in ow)
    def accent(w): return any(unicodedata.combining(ch) for ch in unicodedata.normalize('NFD',w))
    return {'char_errors':c,'chars':len(ref),'word_errors':w,'words':len(rw),
            'words_present':sum(com.values()),'accented_words':sum(map(accent,rw)),
            'accented_present':sum(n for v,n in com.items() if accent(v))}
def score(truth,text):
    got=fold(text)
    order=[got.find(fold(x)) for x in truth['order']]
    order_hits=sum(0<=a<b for a,b in zip(order,order[1:]))
    # Textual proxy, not a measured table topology or merged-cell metric.
    lines=[fold(l) for l in text.splitlines() if l.strip()]
    return {**summarize(truth['lines'],text),'fields_total':len(truth['fields']),
            'fields_exact':sum(known(x,text,strict=True) for x in truth['fields']),
            'fields_casefold':sum(known(x,text) for x in truth['fields']),
            'order_pairs':max(0,len(order)-1),'order_pairs_ok':order_hits,
            'rows_total':len(truth['cells']),
            'rows_colocated':sum(any(all(known(s,l) for s in r) for l in lines) for r in truth['cells'])}
def run(cmd,inp=None,timeout=140):
    t=time.perf_counter()
    # Temporary files avoid pipe back-pressure and never touch files staged for publication.
    import tempfile
    with tempfile.TemporaryFile() as x,tempfile.TemporaryFile() as y,tempfile.TemporaryFile() as source:
        if inp is not None: source.write(inp); source.seek(0)
        child=subprocess.Popen([str(c) for c in cmd],stdin=source,stdout=x,stderr=y)
        peak=0; deadline=t+timeout
        while child.poll() is None:
            if time.perf_counter()>deadline:
                child.kill(); child.wait()
                return '','',int((time.perf_counter()-t)*1000),peak,124
            try:
                peak=max(peak,psutil.Process(child.pid).memory_info().rss)
            except psutil.NoSuchProcess: pass
            time.sleep(.015)
        x.seek(0); y.seek(0)
        return x.read().decode('utf-8','replace'),y.read().decode('utf-8','replace'),round((time.perf_counter()-t)*1000,1),round(peak/1048576,1),child.returncode
def tess(png,config,psm):
    return run([config.tess,'stdin','stdout','--tessdata-dir',config.tessdata,'-l','fra+eng','--oem','1','--psm',str(psm)],png,timeout=100)
def preview(pdf,config):
    return run([config.native,config.models,config.ort,pdf],timeout=260)
def split_preview(out):
    rows={}
    for s in out.splitlines():
        try:
            t=json.loads(s); rows[int(t['page'])]='\n'.join(t['lines'])
        except (KeyError,ValueError,TypeError): pass
    return rows
def write(dest,obj): dest.write_text(json.dumps(obj,ensure_ascii=False,indent=2)+'\n',encoding='utf-8')
def synth(c):
    sources=sorted(c.src.glob('*.json'))
    out={}
    prior=json.loads(c.prior.read_text(encoding='utf-8')) if c.prior else {}
    for file in sources:
        name=file.stem; pdf=file.with_suffix('.pdf'); png=file.with_suffix('.png').read_bytes()
        truth=json.loads(file.read_text(encoding='utf-8')); cell=prior.get(name,{})
        for label in ('tess-3','tess-1','native'):
            if (label=='native' and not c.native) or label in cell: continue
            timings=[]; peaks=[]; sample=''; status=0
            for _ in range(c.repeats):
                got,err,ms,rss,status=preview(pdf,c) if label=='native' else tess(png,c,int(label[-1]))
                sample=split_preview(got).get(1,'') if label=='native' else got
                timings.append(ms); peaks.append(rss)
                if status: break
            cell[label]={'exit':status,'ms':timings,'peak_child_mib':max(peaks),
                         **score(truth,sample),'sample':sample}
        out[name]=cell
        write(c.out,out)
def private(c):
    out={}
    prior=json.loads(c.prior.read_text(encoding='utf-8')) if c.prior else {}
    def ref(tokens,got):
        observed=collections.Counter(fold(got).split())
        wanted=collections.Counter(fold(tokens).split())
        return {'native_token_count':sum(wanted.values()),'native_tokens_matched':sum((wanted&observed).values())}
    patterns={
        'email':r'(?i)\b[A-Z0-9._%+-]+@[A-Z0-9.-]+\.[A-Z]{2,}\b',
        'date':r'(?<!\d)\d{1,2}[/.-]\d{1,2}[/.-](?:\d{4}|\d{2})(?!\d)',
        'phone_fr':r'(?<!\d)(?:(?:\+33[ .-]?[1-9])|0[1-9])(?:[ .-]?\d{2}){4}(?!\d)',
        'iban_fr':r'(?i)\bFR[ ]?\d{2}(?:[ ]?[A-Z0-9]){23}\b'
    }
    for i,d in enumerate(sorted(c.src.glob('D[0-9][0-9]')),1):
        files=[x for x in d.iterdir() if x.is_file()]
        if len(files)!=1: continue
        pdf=files[0]; docid=f'D{i:02}'
        try: d_pdf=fitz.open(pdf)
        except Exception:
            out[docid]={'status':'could-not-open'}; continue
        p_rows={}
        if c.native:
            got,err,ms,rss,status=preview(pdf,c)
            safe_errors={'InputTooLarge','TooManyPages','StructureLimit','DecodedResourceLimit','WorkLimit','TextLimit','UnreliableMapping','InvalidPdf','Encrypted','ImageContent','UnsupportedProfile','NoNativeText','IncompleteExtraction','UnsupportedFile','ReadFailed','FileTooLarge','LocalPathRequired','Render','Limit','Runtime','BadAssets','MissingAssets','Engine'}
            reason=next((x for x in re.findall(r'[A-Za-z]+',err) if x in safe_errors),None)
            p_rows=split_preview(got)
            native={'exit':status,'render_infer_doc_ms':ms,'peak_child_mib':rss,
                    'pages_returned':len(p_rows),'refusal':reason}
        else: native=None
        summary={'page_count':len(d_pdf),'native_ocr':native,'pages':[]}
        for page in d_pdf:
            started=time.perf_counter()
            # Bounds this independent renderer; no execution of links/scripts.
            if page.rect.width*200/72>4000 or page.rect.height*200/72>4000:
                summary['pages'].append({'page':page.number+1,'status':'render-limit'}); continue
            text=page.get_text(sort=True); images=page.get_image_info()
            png=page.get_pixmap(dpi=200,colorspace=fitz.csGRAY,alpha=False).tobytes('png')
            item={'page':page.number+1,'pdf_declared_deg':page.rotation,
                  'raster_objects':len(images),'render_ms':round((time.perf_counter()-started)*1000,1),'engines':{}}
            ref_fields={k:re.findall(v,text) for k,v in patterns.items()}
            outputs={}
            old=prior.get(docid,{}).get('pages',[])
            old_entry=next((x for x in old if x['page']==page.number+1),{})
            for ps in (3,1):
                if f'tess-{ps}' in old_entry.get('engines',{}):
                    item['engines'][f'tess-{ps}']=old_entry['engines'][f'tess-{ps}']; continue
                got,_,ms,rss,status=tess(png,c,ps)
                outputs[f'tess-{ps}']=got
                item['engines'][f'tess-{ps}']={'exit':status,'process_ms':ms,'peak_child_mib':rss}
            if page.number+1 in p_rows:
                outputs['native']=p_rows[page.number+1]
                item['engines']['native']={'exit':0}
            for label,got in outputs.items():
                item['engines'][label].update(extracted_words=len(norm(got).split()),**ref(text,got),
                    pattern_native={k:[sum(known(f,got) for f in fs),len(fs)] for k,fs in ref_fields.items()})
            if 'tess3_to_1' in old_entry: item['tess3_to_1']=old_entry['tess3_to_1']
            if outputs.get('tess-1') and outputs.get('tess-3'):
                # Directional set overlap, not accuracy or ground truth.
                item['tess3_to_1']=ref(outputs['tess-3'],outputs['tess-1'])
            summary['pages'].append(item)
        out[docid]=summary
        write(c.out,out)
def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('mode',choices=['synthetic','private'])
    p.add_argument('src',type=Path); p.add_argument('out',type=Path)
    p.add_argument('--tess',default='tesseract')
    p.add_argument('--tessdata',required=True,type=Path)
    p.add_argument('--native',type=Path); p.add_argument('--models',type=Path); p.add_argument('--ort',type=Path)
    p.add_argument('--prior',type=Path,help='Reuse results from the same mode and same unchanged inputs')
    p.add_argument('--repeats',type=int,default=3); p.add_argument('--threads',type=int,default=1)
    c=p.parse_args()
    if c.native and not (c.models and c.ort): p.error('--native needs --models and --ort')
    os.environ.update(OMP_THREAD_LIMIT=str(c.threads),OMP_NUM_THREADS=str(c.threads),OPENBLAS_NUM_THREADS=str(c.threads))
    offline()
    synth(c) if c.mode=='synthetic' else private(c)
if __name__=='__main__': main()
