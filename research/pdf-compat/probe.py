"""Isolated child. Raw PDF enters over stdin; no PDF content is logged."""
from contextlib import closing
import hashlib
import io
import json
import math
import mmap
import os
import resource
import socket
import sys
import time
import unicodedata
from pathlib import Path
from isolation import seccomp
sys.path.insert(0,"/packages")

limit=32*1024*1024
mode=sys.argv[1]
def emit(d): print(json.dumps(d,ensure_ascii=True,separators=(',',':')))
def fail(label): emit({'opened':False,'reason':label})
def must_deny(call):
    try:
        call(); return False
    except (OSError, PermissionError):
        return True
def proof():
    seccomp(seal=True)
    s={
       'ipv4_denied':must_deny(lambda: socket.socket(socket.AF_INET)),
       'ipv6_denied':must_deny(lambda: socket.socket(socket.AF_INET6)),
       'unix_denied':must_deny(lambda: socket.socket(socket.AF_UNIX)),
       'host_sentinel_hidden':must_deny(lambda:Path(sys.argv[2]).read_bytes()),
       'host_home_hidden':not Path('/home').exists(),
       'writes_denied':must_deny(lambda:Path('/scratch-test').write_bytes(b'test')),
       'exec_denied':must_deny(lambda:os.execv(sys.executable,[sys.executable,'-c','pass'])),
       'pid_namespace':os.getpid()<=2,
    }
    emit(s)
    if not all(s.values()): sys.exit(5)
if mode=='proof':
    proof(); sys.exit(0)
if mode=='memory-limit':
    seccomp(seal=True)
    emit({'memory_limit_denied':must_deny(lambda:mmap.mmap(-1,1024**3))});sys.exit(0)
if mode=='crash':
    seccomp(seal=True); os.abort()
if mode=='sleep':
    seccomp(seal=True); time.sleep(120); sys.exit(0)
if mode=='output-limit':
    seccomp(seal=True)
    while True: sys.stdout.buffer.write(b'x'*8192)
start=time.monotonic()
if mode=='qpdf':
    import pikepdf
    seccomp(seal=True)
    source=sys.stdin.buffer.read(limit+1)
    if not source or len(source)>limit: sys.exit(3)
    try:
        q=pikepdf.Pdf.open(io.BytesIO(source),attempt_recovery=True,suppress_warnings=True)
        dst=io.BytesIO()
        q.save(dst,object_stream_mode=pikepdf.ObjectStreamMode.disable,compress_streams=False,normalize_content=False)
        warnings=q.get_warnings()
        result={'opened':True,'pages':len(q.pages),'warning_count':len(warnings),
                'xref_warning':any('xref' in s.lower() or 'cross-reference' in s.lower() for s in warnings),
                'recovery_warning':any('recover' in s.lower() or 'reconstruct' in s.lower() for s in warnings),
                'libqpdf':pikepdf.__libqpdf_version__,
                'peak_rss_mib':round(resource.getrusage(resource.RUSAGE_SELF).ru_maxrss/1024,1),
                'prepare_ms':round((time.monotonic()-start)*1000,1)}
        # Binary normalization goes only to the parent's anonymous FD.
        if dst.getbuffer().nbytes>limit: sys.exit(3)
        print(json.dumps(result),file=sys.stderr)
        sys.stdout.buffer.write(dst.getbuffer())
    except pikepdf.PasswordError:
        print('password_required',file=sys.stderr);sys.exit(4)
    except Exception:
        print('qpdf_error',file=sys.stderr);sys.exit(2)
    sys.exit(0)
if mode!='pdfium': sys.exit(6)
import pypdfium2 as p
from pypdfium2 import raw
from PIL import Image,ImageChops,ImageStat
try:
    import fitz
except ImportError:
    fitz=None
seccomp(seal=True)
source=sys.stdin.buffer.read(limit+1)
if not source or len(source)>limit:
    fail('input_budget');sys.exit(0)
try:
    doc=p.PdfDocument(source)
    count=len(doc)
except p.PdfiumError as e:
    fail('password_required' if getattr(e,'err_code',None)==raw.FPDF_ERR_PASSWORD else 'open_failed');sys.exit(0)
if not 0<count<=256:
    fail('page_budget');sys.exit(0)
opened=round((time.monotonic()-start)*1000,1)
try:
    ref=fitz.open(stream=source,filetype='pdf') if fitz else None
except Exception:
    ref=None
results=[]; rendered=0; rawxref=None
if hasattr(raw,'FPDF_DocumentHasValidCrossReferenceTable'):
    rawxref=bool(raw.FPDF_DocumentHasValidCrossReferenceTable(doc.raw))
for i in range(count):
    t0=time.monotonic()
    r={'number':i+1,'rendered':False}
    try:
        with closing(doc[i]) as page:
            w,h=page.get_size()
            if not (math.isfinite(w) and math.isfinite(h) and min(w,h)>0):raise ValueError()
            scale=min(144/72,2200/max(w,h),math.sqrt(4_000_000/(w*h)))
            r.update(width_points=round(w,2),height_points=round(h,2),scaled_to_budget=scale<2)
            with closing(page.render(scale=scale,draw_annots=False,may_draw_forms=False,
                             fill_color=(255,255,255,255))) as bmp:
                # A nonblank flag, plus an internal equality comparison across
                # variants. The hashes are removed by the supervisor.
                thumb=bmp.to_pil().convert('L').resize((160,160),Image.Resampling.BOX)
                r.update(rendered=True,bitmap_digest=hashlib.sha256(bmp.buffer).hexdigest(),
                         near_blank=sum(thumb.histogram()[:245])<20)
                rendered+=1
                if ref is not None and i<len(ref):
                    try:
                        pix=ref[i].get_pixmap(matrix=fitz.Matrix(scale,scale),colorspace=fitz.csGRAY,annots=False)
                        other=Image.frombytes('L',(pix.width,pix.height),pix.samples).resize((160,160),Image.Resampling.BOX)
                        r['mupdf_thumbnail_mean_abs_luma']=round(ImageStat.Stat(ImageChops.difference(thumb,other)).mean[0],3)
                    except Exception: r['mupdf_thumbnail_comparison_unavailable']=True
            r['render_and_reference_ms']=round((time.monotonic()-t0)*1000,1)
            try:
                with closing(page.get_textpage()) as tp:
                    chars=tp.count_chars()
                    if not 0<=chars<=250000: raise ValueError()
                    s=unicodedata.normalize("NFC",tp.get_text_range(0,chars,errors="replace")) if chars else ""
                    r.update(text_state='present' if s.strip() else 'empty',native_nonspace_chars=sum(not c.isspace() for c in s),
                             replacement_chars=s.count('\ufffd'),text_digest=hashlib.sha256(s.encode()).hexdigest())
            except Exception:
                r['text_state']='unavailable'
            try:
                r['image_objects_to_depth3']=sum(1 for _ in page.get_objects(filter=[raw.FPDF_PAGEOBJ_IMAGE],max_depth=3))
            except Exception:
                r['image_objects_to_depth3']=None
    except Exception:
        r['page_error']='page_operation_failed'
    r['total_page_ms']=round((time.monotonic()-t0)*1000,1)
    results.append(r)
emit({'opened':True,'page_count':count,'rendered':rendered,'pages':results,'xref_valid':rawxref,
      'reference_pages':len(ref) if ref is not None else None,'open_ms':opened,
      'peak_rss_mib':round(resource.getrusage(resource.RUSAGE_SELF).ru_maxrss/1024,1),
      'forms_mode':'not_initialized','pdfium':str(p.PDFIUM_INFO)})
