"""Public runner; use a private input directory, prints/saves only aggregates."""
from pathlib import Path
import argparse, io, json, os, re, sys, tempfile
from isolation import run

def jsonout(out):
    try:
        v=json.loads(out)
        return v if isinstance(v,dict) else {}
    except (ValueError,TypeError):
        return {}

def elapsed(code,ms,rss):
    return {'exit':code,'wall_ms':ms,'sampled_tree_rss_mib':rss}
safe_reasons=set(("UnsupportedFile ReadFailed FileTooLarge LocalPathRequired InputTooLarge TooManyPages "
                  "StructureLimit DecodedResourceLimit WorkLimit TextLimit UnreliableMapping InvalidPdf "
                  "Encrypted ImageContent UnsupportedProfile NoNativeText IncompleteExtraction Render Limit Runtime BadAssets").split())

def summary_pdfcraft(code,out,err,ms,rss):
    stats=elapsed(code,ms,rss)
    if code:
        stats.update(opened=False,reason=next((x for x in re.findall('[A-Za-z]+',err.decode('utf-8','replace')) if x in safe_reasons),"worker_failed"))
        return stats
    pages=[jsonout(line) for line in out.splitlines() if line.startswith(b'{')]
    stats.update(opened=bool(pages),page_count=len(pages),pages=[])
    for p in pages:
        if not isinstance(p.get('page'),int):continue
        reason=set(p.get('notices',[]))
        rendered=not bool({'render_unavailable','raster_budget','page_not_admitted'}&reason)
        stats['pages'].append({'number':p['page'],'rendered':rendered,
              'kind':p.get('kind'),'coverage':p.get('coverage'),'native_verified_lines':p.get('nativeLines',0),
              'preview_lines':p.get('nonemptyLines',0),'page_ms':p.get('ms'),'notes':sorted(reason)})
    stats['rendered']=sum(p['rendered'] for p in stats['pages'])
    return stats

def diffs(a,b):
    if not(a.get('opened') and b.get('opened') and len(a.get('pages',[]))==len(b.get('pages',[]))):
        return None
    aa=a['pages']; bb=b['pages']
    return {f'{title}_identical':sum(x.get(key) is not None and x.get(key)==y.get(key)
             for x,y in zip(aa,bb)) for title,key in [('bitmaps','bitmap_digest'),('native_text','text_digest')]}

def sanitized(d):
    # No fingerprints, paths, errors with raw payload, input names or text.
    for p in d.get('pages',[]):
        p.pop('bitmap_digest',None);p.pop('text_digest',None)
    return d

def main():
    pa=argparse.ArgumentParser(description=__doc__)
    pa.add_argument('--packages',type=Path,required=True)
    pa.add_argument('--input',type=Path)
    pa.add_argument('--synthetic-fixtures',action='store_true',help='Use filenames only for generated public fixtures')
    pa.add_argument('--output',type=Path,required=True)
    pa.add_argument('--pdfcraft',type=Path)
    pa.add_argument('--ocr-models',type=Path)
    pa.add_argument('--ort',type=Path)
    pa.add_argument('--proof-only',action='store_true')
    pa.add_argument('--pdfium-only',action='store_true',help='Run only PDFium and QPDF+PDFium')
    p=pa.parse_args()
    runtime=Path(sys.base_prefix)
    here=Path(__file__).absolute().parent
    interpreter=f"/runtime/bin/{Path(sys.executable).name}"
    base=[(runtime,"/runtime"),(p.packages,"/packages"),(here/'isolation.py',"/worker/isolation.py"),(here/'probe.py',"/worker/probe.py")]
    prefix=[interpreter,'-B','/worker/probe.py']
    with tempfile.TemporaryDirectory(prefix='pdf-compat-proof-') as td:
        sentinel=Path(td)/'sentinel';sentinel.write_text('fictional workspace isolation proof\n')
        host_probe=run(prefix+['proof',str(sentinel)],base,timeout=10)
        proof=jsonout(host_probe[1])
    crash=run(prefix+['crash'],base,timeout=8)
    timeout=run(prefix+['sleep'],base,timeout=2)
    capped=run(prefix+['output-limit'],base,timeout=8,output=1024*1024)
    memory=run(prefix+['memory-limit'],base,timeout=8)
    with tempfile.TemporaryFile() as f:
        unnamed=os.fstat(f.fileno()).st_nlink==0
    proof.update(memory_limit_enforced=(memory[0]==0 and jsonout(memory[1]).get('memory_limit_denied') is True),
                 io_descriptors_unlinked=unnamed,crash_is_recoverable=crash[0]!=0,timeout_is_enforced=timeout[0]==124,
                 output_cap_enforced=capped[0]!=0 and len(capped[1])<=1024*1024)
    if host_probe[0] or not proof or not all(proof.values()):
        print(json.dumps({'sandbox_configuration_failed':proof,'stderr_excerpt':host_probe[2][:250].decode('utf-8','replace')}))
        raise SystemExit(2)
    result={'sandbox_checks':proof,'documents':{}}
    def save():p.output.write_text(json.dumps(result,indent=2,ensure_ascii=False)+'\n')
    save()
    if p.proof_only:return
    if not p.input or (not p.pdfium_only and not all((p.pdfcraft,p.ocr_models,p.ort))):pa.error('missing corpus or PDFCraft runtime inputs')
    def pdfium(data):
        code,out,_,ms,rss=run(prefix+['pdfium'],base,data)
        return {**elapsed(code,ms,rss),**(jsonout(out) if code==0 and jsonout(out) else {'opened':False,'reason':'worker_failed'})}
    def pdfcraft(file_data):
        mounts=[(p.pdfcraft,"/pdfcraft-ocr"),(p.ocr_models,"/models"),(p.ort,"/runtime-ort/lib.so")]
        return summary_pdfcraft(*run(["/pdfcraft-ocr","--stats","/models","/runtime-ort/lib.so","/in/document.pdf"],mounts,timeout=90,data_mounts=[(file_data,"/in/document.pdf")]))
    if p.synthetic_fixtures:
        inputs=[(f.stem,f) for f in sorted(p.input.glob('*.pdf')) if f.is_file()]
    else:
        inputs=[]
        for folder in sorted(p.input.glob('D[0-9][0-9]')):
            files=[x for x in folder.iterdir() if x.is_file()]
            if len(files)==1:inputs.append((folder.name,files[0]))
    for doc_id,file in inputs:
        if file.stat().st_size>32*1024**2:continue
        data=file.read_bytes()
        b=pdfium(data)
        qc,norm,heads,ms,rss=run(prefix+['qpdf'],base,data,timeout=30)
        q={**elapsed(qc,ms,rss),**jsonout(heads),'normalized_bytes':len(norm) if qc==0 else None}
        d=pdfium(norm) if qc==0 and norm else {'opened':False,'reason':'normalization_failed'}
        equality=diffs(b,d)
        doc={'B_pdfium':sanitized(b),'D_qpdf_then_pdfium':sanitized(d),'qpdf':q,'same_content_B_vs_D_proxy':equality}
        if not p.pdfium_only:
            doc['A_pdfcraft']=pdfcraft(data)
            if norm and qc==0:
                # bwrap mounts anonymous descriptor contents read-only.
                doc['C_qpdf_then_pdfcraft']=pdfcraft(norm)
            else:doc['C_qpdf_then_pdfcraft']={'opened':False,'reason':'normalization_failed'}
        result['documents'][doc_id]=doc
        save()
if __name__=='__main__':main()
