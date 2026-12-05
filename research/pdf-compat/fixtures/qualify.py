#!/usr/bin/env python3
"""Offline synthetic fixture validation and optional external JSON adapter probe."""
import argparse
import ctypes
import errno
import hashlib
import json
import os
from pathlib import Path
import platform
import resource
import shlex
import signal
import socket
import subprocess
import tempfile
import time
import unicodedata

import fitz

def offline():
    """Fail closed on Linux. No PDF viewers, JavaScript runners, or URI fetchers."""
    lib=ctypes.CDLL('libseccomp.so.2')
    lib.seccomp_init.argtypes=[ctypes.c_uint32]
    lib.seccomp_init.restype=ctypes.c_void_p
    lib.seccomp_syscall_resolve_name.argtypes=[ctypes.c_char_p]
    lib.seccomp_rule_add.argtypes=[ctypes.c_void_p,ctypes.c_uint32,ctypes.c_int,ctypes.c_uint]
    lib.seccomp_load.argtypes=[ctypes.c_void_p]
    lib.seccomp_release.argtypes=[ctypes.c_void_p]
    ctx=lib.seccomp_init(0x7fff0000)
    if not ctx: raise RuntimeError('seccomp init failed')
    for s in (b'socket',b'socketpair',b'io_uring_setup'):
        n=lib.seccomp_syscall_resolve_name(s)
        if n<0 or lib.seccomp_rule_add(ctx,0x50000|errno.EPERM,n,0): raise RuntimeError('seccomp rule failed')
    if lib.seccomp_load(ctx): raise RuntimeError('seccomp load failed')
    lib.seccomp_release(ctx)
    try:
        sock=socket.socket()
    except PermissionError:
        return
    sock.close()
    raise RuntimeError('unexpected network capability')

def safe_norm(text):
    return ' '.join(unicodedata.normalize('NFC',text).split())

def as_text_strings(value):
    if isinstance(value,str): yield value
    elif isinstance(value,list):
        for item in value:
            yield from as_text_strings(item)
    elif isinstance(value,dict):
        for key in ('text','native_text','content','lines','words','spans','blocks'):
            if key in value:
                yield from as_text_strings(value[key])

def as_strings(value):
    if isinstance(value,str): yield value
    elif isinstance(value,list):
        for e in value: yield from as_strings(e)

def tokens(spec,text):
    text=safe_norm(text)
    wanted=spec['native_tokens']; taboo=spec.get('forbidden_tokens',[])
    return {'native_markers':sum(safe_norm(x) in text for x in wanted),'native_expected':len(wanted),
            'superseded_markers_visible':sum(safe_norm(x) in text for x in taboo)}

def image_dark_fraction(doc, spec):
    page=doc[0]
    x0,y0,x1,y1=spec['image_rect_pdf']
    clip=fitz.Rect(x0,page.rect.height-y1,x1,page.rect.height-y0)
    pix=page.get_pixmap(clip=clip,colorspace=fitz.csGRAY,alpha=False)
    gray=pix.samples
    return {'clip_px':[pix.width,pix.height],'dark_fraction':round(sum(v<128 for v in gray)/len(gray),6),
            'gray_sha256':hashlib.sha256(gray).hexdigest(),
            'min_gray':min(gray),'max_gray':max(gray)}

def validate_reference(path,spec):
    fitz.TOOLS.mupdf_warnings()
    start=time.perf_counter()
    row={}
    kind=spec['kind']; expected=spec['expected_page_count']
    try:
        doc=fitz.open(path)
    except fitz.FileDataError as failure:
        row={'open':False,'error_class':type(failure).__name__,
             'repair_diagnostic':bool(fitz.TOOLS.mupdf_warnings()),
             'fixture_ok':kind=='unrecoverable'}
        row['process_probe_ms']=round((time.perf_counter()-start)*1000,3)
        return row
    with doc:
        row['open']=True
        row['encrypted']=bool(doc.needs_pass)
        row['repair_detected']=bool(doc.is_repaired)
        if doc.needs_pass:
            row['rejects_wrong_password']=not bool(doc.authenticate('incorrect-synthetic-password'))
            row['accepts_fixture_password']=bool(doc.authenticate(spec.get('fixture_password','')))
            if not row['accepts_fixture_password']:
                row['fixture_ok']=False
                return row
        row['page_count']=doc.page_count
        selected=[0,doc.page_count-1] if kind=='budget' else range(doc.page_count)
        text='\n'.join(doc[i].get_text() for i in selected)
        row.update(tokens(spec,text))
        ok=(expected==row['page_count'] and row['native_markers']==row['native_expected']
            and not row['superseded_markers_visible']
            and row['repair_detected']==(kind=='repairable')
            and row['encrypted']==(kind=='password'))
        if kind=='password':
            ok=ok and row['rejects_wrong_password'] and row['accepts_fixture_password']
        if 'image_filter' in spec:
            p=doc[0]
            embedded=p.get_images(full=True)
            href=embedded[0][0]
            declared=doc.xref_get_key(href,'Filter')[1]
            row['image_filter_match']=declared=='/'+spec['image_filter']
            row['rendered_image']=image_dark_fraction(doc,spec)
            ok=ok and len(embedded)==1 and row['image_filter_match'] and .025<=row['rendered_image']['dark_fraction']<=.16
        if 'form_values' in spec:
            values=[w.field_value for w in doc[0].widgets()]
            row['form_value_match']=values==spec['form_values']
            row['form_appearance_matches']=sum(x in text for x in spec['appearance_tokens'])
            row['form_conflict_detected']=bool(set(spec['appearance_tokens'])!=set(values))
            ok=(ok and row['form_value_match'] and row['form_appearance_matches']==len(spec['appearance_tokens'])
                and row['form_conflict_detected']==(kind=='form-conflict'))
        if 'expected_action_objects' in spec:
            # Read PDF dictionaries only. No link traversal and no interpreter.
            row['js_dictionary_present']='/JavaScript' in doc.xref_object(doc.pdf_catalog())
            row['uri_dictionary_present']=any(x.get('uri')=='https://example.invalid/synthetic-never-fetch'
                                               for x in doc[0].get_links())
            ok=ok and row['js_dictionary_present'] and row['uri_dictionary_present']
        row['fixture_ok']=bool(ok)
        row['repair_diagnostic']=bool(fitz.TOOLS.mupdf_warnings())
        row['process_probe_ms']=round((time.perf_counter()-start)*1000,3)
        return row

def run_candidate(label, template, path, spec, args, password):
    budget=spec.get('probe_page_limit',args.page_limit)
    argv=[s.format(pdf=str(path),password=password,page_limit=budget) for s in shlex.split(template)]
    env={**os.environ,'OMP_THREAD_LIMIT':'1','OMP_NUM_THREADS':'1','OPENBLAS_NUM_THREADS':'1'}
    def limit_child():
        resource.setrlimit(resource.RLIMIT_AS,(args.memory_mib*1024**2,)*2)
        resource.setrlimit(resource.RLIMIT_FSIZE,(2*1024**2,)*2)
        resource.setrlimit(resource.RLIMIT_CORE,(0,0))
    tick=time.perf_counter()
    with tempfile.TemporaryFile() as output, tempfile.TemporaryFile() as error:
        try:
            p=subprocess.Popen(argv,stdin=subprocess.DEVNULL,stdout=output,stderr=error,
                               env=env,close_fds=True,start_new_session=True,preexec_fn=limit_child)
        except OSError as e:
            return {'adapter':'launch_failed','error_class':type(e).__name__}
        try:
            code=p.wait(timeout=args.timeout)
        except subprocess.TimeoutExpired:
            os.killpg(p.pid,signal.SIGKILL)
            p.wait()
            return {'adapter':'timeout','wall_ms':round((time.perf_counter()-tick)*1000,3)}
        row={'returncode':code,'wall_ms':round((time.perf_counter()-tick)*1000,3),'probe_page_limit':budget}
        error.seek(0,os.SEEK_END); row['stderr_bytes']=error.tell()
        output.seek(0); raw=output.read(2*1024**2)
    try:
        obj=json.loads(raw)
    except (UnicodeDecodeError,json.JSONDecodeError):
        row['adapter']='invalid_or_missing_json'
        return row
    if not isinstance(obj,dict):
        row['adapter']='invalid_wrapper'
        return row
    status=obj.get('outcome',obj.get('status','unspecified'))
    row['adapter']='json'
    row['outcome']=status if status in ('ok','accepted','native','mixed','scanned','requires_ocr','unsupported',
        'unsupported_interactive','locked','password_required','encrypted','unrecoverable','refused','limited','budget',
        'page_limit','repaired','failed','error','quarantine','review_required') else 'unspecified'
    page_list=obj.get('pages')
    row['reported_pages']=len(page_list) if isinstance(page_list,list) else None
    page_count=obj.get('page_count')
    row['page_count']=page_count if type(page_count) is int and page_count>=0 else None
    extracts=obj.get('pages',obj)
    row.update(tokens(spec,' '.join(as_text_strings(extracts))))
    row['form_values_reported']=sum(x in set(as_strings(obj.get('form_values',[]))) for x in spec.get('form_values',[]))
    row['warns_repair']=obj.get('repaired') is True
    row['warns_source_action']=obj.get('has_active_content') is True
    row['reports_review_required']=obj.get('review_required') is True
    row['reported_page_budget_respected']=(row['reported_pages']<=budget if row['reported_pages'] is not None else None)
    return row

def main(args):
    offline()
    manifest=json.loads((args.fixture_dir/'manifest.json').read_text(encoding='utf-8'))['fixtures']
    results={}
    adapters={}
    for c in args.candidate:
        label,sep,cmd=c.partition('=')
        if not (sep and label in ('A','B','Q') and label not in adapters and '{pdf}' in cmd):
            raise ValueError('Specify each optional unique candidate A/B/Q as LABEL=COMMAND with {pdf}')
        adapters[label]=cmd
    for name,spec in manifest.items():
        path=args.fixture_dir/spec['file']
        if path.name!=spec['file'] or path.is_symlink() or path.stat().st_size>100_000:
            raise ValueError('Qualification is restricted to regular tiny generated fixtures')
        row={'fixture_bytes':path.stat().st_size,'reference':validate_reference(path,spec),'candidates':{}}
        for label,template in adapters.items():
            value={'without_password':run_candidate(label,template,path,spec,args,'')}
            if spec['kind']=='password' and '{password}' in template:
                value['with_fixture_password']=run_candidate(label,template,path,spec,args,spec['fixture_password'])
            row['candidates'][label]=value
        results[name]=row
    report={'reference_mupdf':fitz.VersionFitz,'reference_binding':fitz.VersionBind,'python':platform.python_version(),
            'candidate_labels':list(adapters),
            'candidates_run':len(adapters),'fixture_count':len(results),
            'reference_passed':sum(r['reference']['fixture_ok'] for r in results.values()),
            'results':results}
    args.output.write_text(json.dumps(report,indent=2,ensure_ascii=False)+'\n',encoding='utf-8')
    return 0 if report['reference_passed']==report['fixture_count'] else 2

if __name__=='__main__':
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('fixture_dir',type=Path)
    p.add_argument('--output',type=Path,required=True)
    p.add_argument('--candidate',action='append',default=[],help='Optional A/B/Q adapter, LABEL=COMMAND {pdf} {page_limit} {password}')
    p.add_argument('--page-limit',type=int,default=8)
    p.add_argument('--memory-mib',type=int,default=2048)
    p.add_argument('--timeout',type=float,default=15.)
    raise SystemExit(main(p.parse_args()))
