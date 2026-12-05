"""Generate and score only the bundled, entirely synthetic corpus."""
import argparse
from collections import Counter
import copy
import json
import os
from pathlib import Path
import platform
import re
import resource
import subprocess
import sys
import tempfile
import time
import unicodedata
import numpy as np
from PIL import Image
import pdfplumber
from geometry import (Word, align, assign, grid_tables, pdf_words, pdfium,
                      raster_segments, render_words, vector_segments, within)
from markdown import associate_ranges, canonical_cells, emit, fenced_literal
from corpus import generate


def pgm(img,path):
    img=img.convert("L")
    path.write_bytes(f"P5\n{img.width} {img.height}\n255\n".encode()+img.tobytes())


def ptime(): return time.process_time_ns()/1e6
def wall(): return time.perf_counter_ns()/1e6


def recognize(args, images, working, upright=False):
    if not images:
        return [],0.,0.,0.
    paths=[]
    for i,img in enumerate(images):
        path=working/f"{'cell' if upright else 'page'}-{i:03}.pgm"
        pgm(img,path)
        paths.append(str(path))
    start=wall()
    r=subprocess.run([args.reader,*(["--upright"] if upright else []),args.models,args.ort,*paths],
                     timeout=240,check=True,capture_output=True,env={**os.environ,"OMP_NUM_THREADS":"1","RAYON_NUM_THREADS":"1"})
    rows=[json.loads(line) for line in r.stdout.decode().splitlines()]
    if len(rows)!=len(paths):
        raise RuntimeError("incorrect adapter frame count")
    return rows,wall()-start,sum(x.get("cpuMs") or 0 for x in rows),max(x.get("peakRssKiB") or 0 for x in rows)


def transform(bounds, degrees):
    l,t,r,b=bounds
    if degrees==90:return t,1-r,b,1-l
    if degrees==180:return 1-r,1-b,1-l,1-t
    if degrees==270:return 1-b,l,1-t,r
    return l,t,r,b




def ocr_lines(row, degrees, width,height):
    return [Word(s["text"],tuple(x*f for x,f in zip(transform(s["bounds"],degrees),
                                                   (width,height,width,height))),"stock_ocr")
            for s in row.get("lines",[]) if s["text"].strip()]


def tesseract(args, image, work, width,height):
    path=work/"tess.pgm"
    pgm(image,path)
    cmd=["tesseract",str(path),"stdout","--tessdata-dir",args.tessdata,"-l","fra+eng","--psm","11","-c","tessedit_create_tsv=1"]
    old=resource.getrusage(resource.RUSAGE_CHILDREN)
    r=subprocess.run(cmd,check=True,capture_output=True,timeout=45,env={**os.environ,"OMP_THREAD_LIMIT":"1"})
    u=resource.getrusage(resource.RUSAGE_CHILDREN)
    words=[]
    records=r.stdout.decode("utf-8").splitlines()
    if not records or not records[0].startswith("level\tpage_num\t"):
        return [], (u.ru_utime+u.ru_stime-old.ru_utime-old.ru_stime)*1000
    for line in records[1:]:
        fields=line.split("\t",11)
        if len(fields)!=12 or fields[0]!="5" or not fields[-1].strip():continue
        x,y,w,h=map(int,fields[6:10])
        words.append(Word(fields[-1],(x*width/image.width,y*height/image.height,
                            (x+w)*width/image.width,(y+h)*height/image.height),"tesseract"))
    return words, (u.ru_utime+u.ru_stime-old.ru_utime-old.ru_stime)*1000


def plumber(page):
    tables=[]
    for t in page.find_tables():
        xs=sorted({x for i in t.cells for x in (i[0],i[2])})
        ys=sorted({y for i in t.cells for y in (i[1],i[3])})
        cells=[]
        for i in t.cells:
            a,b,c,d=i
            words=page.crop(i).extract_words()
            value=" ".join(w["text"] for w in words)
            cells.append(dict(row=ys.index(b),col=xs.index(a),rowspan=ys.index(d)-ys.index(b),
                              colspan=xs.index(c)-xs.index(a),bbox=list(i),text=value))
        tables.append(dict(origin="pdfplumber_lines",bbox=list(t.bbox),cells=cells))
    return tables


def raster_crop(image, box, width,height):
    x,y,r,b=box
    sx,sy=image.width/width,image.height/height
    coords=(int(x*sx)+2,int(y*sy)+2,int(r*sx)-2,int(b*sy)-2)
    inner=image.crop(coords).convert("L")
    pad=Image.new("L",(inner.width+24,inner.height+24),255)
    pad.paste(inner,(12,12))
    return pad


def geometry_score(ground,prediction):
    return max(0,min(ground[2],prediction[2])-max(ground[0],prediction[0]))*max(0,min(ground[3],prediction[3])-max(ground[1],prediction[1]))


def pair_tables(truth,pred):
    remaining=set(range(len(pred)))
    result=[]
    for expected in truth:
        selected=None
        if remaining:
            candidate=max(remaining,key=lambda i:geometry_score(expected["bbox"],pred[i]["bbox"]))
            p=pred[candidate]; inter=geometry_score(expected["bbox"],p["bbox"])
            if inter>=.33*geometry_score(expected["bbox"],expected["bbox"]) and inter>=.33*geometry_score(p["bbox"],p["bbox"]):
                selected=p
                remaining.remove(candidate)
        result.append((expected,selected))
    return result,len(remaining)


def norm(s):
    return " ".join(unicodedata.normalize("NFC",s).split())


NUMBER=re.compile(r"(?<![\w/])[-−]?\d+(?:[ \u00a0\u202f]\d{3})*(?:[.,]\d+)?(?![\w/])")
def nums(s):return [v.replace(" ","").replace("\u00a0","").replace("\u202f","").replace("−","-") for v in NUMBER.findall(s)]


def score(truth,tables,complete_text):
    expected_cells=[c for t in truth for c in t["cells"]]
    keys=lambda c:(c["row"],c["col"],c["rowspan"],c["colspan"])
    exact=assigned=eps=epn=merges=grid=row_good=col_good=numbers=0
    pair,extras=pair_tables(truth,tables)
    numbers_expected=sum(len(nums(c["text"])) for c in expected_cells)
    words_expected=sum(len(norm(c["text"]).split()) for c in expected_cells)
    dims=lambda cells:(max(c["row"]+c["rowspan"] for c in cells),max(c["col"]+c["colspan"] for c in cells))
    for gt,ret in pair:
        a={keys(c):c for c in gt["cells"]}
        b={} if ret is None else {keys(c):c for c in ret["cells"]}
        epn+=len(b)
        if b:
            r,s=dims(a.values()); i,j=dims(b.values())
            row_good+=r==i
            col_good+=s==j
            grid+=a.keys()==b.keys()
        eps+=len(a.keys()&b.keys())
        for k in a.keys()&b.keys():
            source=norm(a[k]["text"]); predicted=norm(b[k]["text"])
            exact+=source==predicted
            merges+=max(k[2:])>1
            assigned+=sum((Counter(source.split())&Counter(predicted.split())).values())
            numbers+=sum((Counter(nums(source))&Counter(nums(predicted))).values())
    text_truth=Counter(w for c in expected_cells for w in norm(c["text"]).split())
    retained=sum((text_truth&Counter(norm(complete_text).split())).values())
    all_pred=[norm(c["text"]) for t in tables for c in t["cells"]]
    all_nums=Counter(n for c in expected_cells for n in nums(c["text"]))
    numeric_retained=sum((all_nums&Counter(nums(complete_text))).values())
    return dict(tables=len(truth),predicted=len(tables),false_tables=extras,grid_exact=grid,
                row_exact=row_good,column_exact=col_good,cells=len(expected_cells),
                cells_predicted=sum(len(x["cells"]) for x in tables),cell_shape_hit=eps,
                cell_text_exact=exact,words_cell=assigned,words_expected=words_expected,
                words_predicted=sum(len(x.split()) for x in all_pred),
                words_retained=retained,numeric_cell=numbers,numeric_expected=numbers_expected,
                numeric_retained=numeric_retained,numeric_predicted=sum(len(nums(x)) for x in all_pred),
                merges_hit=merges,merges_expected=sum(max(c["rowspan"],c["colspan"])>1 for c in expected_cells))


def emits(value):
    tables, rest, alerts=value[:3]
    text="\n".join([*(c["text"] for t in tables for c in t["cells"]),rest])
    return text,emit(tables,rest,alerts)


def table_words(words,tables):
    rest,crossed=assign(words,tables)
    return render_words(rest),(["mots_non_assignes"] if crossed else [])


def table_ocr(args,tables,image,width,height,work,page_lines):
    cells=[c for t in tables for c in t["cells"]]
    rows,elapsed,cpu,rss=recognize(args,[raster_crop(image,c["bbox"],width,height) for c in cells],work,True)
    alerts=[]
    for c,r in zip(cells,rows):
        c["text"]=r.get("text","")
        if r.get("status")!="ok" or "unreadableRegion" in r.get("notices",[]):
            alerts.append("cellule_non_transcrite")
    outside=[]
    inside=[]
    for word in page_lines:
        if any(within(word.xy,t["bbox"]) for t in tables):inside.append(word)
        else:outside.append(word)
    # Exact whole-page OCR evidence not accounted for by the crop recognitions
    # remains available in a flagged annex. Never silently drop it.
    check=Counter(norm(" ".join(c["text"] for c in cells)).split())
    unmatched=[]
    for line in inside:
        tokens=norm(line.text).split()
        missed=[]
        for token in tokens:
            if check[token]:check[token]-=1
            else:missed.append(token)
        if missed:
            unmatched.append(" ".join(missed))
    if unmatched:alerts.append("ecart_relecture_cellules")
    rest=render_words(outside)
    if unmatched:rest+="\n[Transcription OCR non attribuée]\n"+"\n".join(unmatched)
    return rest,alerts,elapsed,cpu,rss


def roundtrip(reader):
    cells=[{"row":0,"col":0,"text":"Facture fictive"},
           {"row":0,"col":1,"text":"Montant : 918,74 EUR"},
           {"row":1,"col":0,"text":"IBAN : FR76 30006 00001 12345678901 89"},
           {"row":1,"col":1,"text":"Référence fictive M6A-413"},
           {"row":2,"col":0,"text":"Téléphone : 01 22 33 44 55"},
           {"row":2,"col":1,"text":"Échéance fictive : 19/02/2099"}]
    src,ranges=canonical_cells(cells)
    cp=subprocess.run([reader,"roundtrip"],input=src,capture_output=True,timeout=15,check=True)
    data=json.loads(cp.stdout)
    expected=data["text"].encode()
    projection=associate_ranges(src,expected,ranges,data["spans"])
    return dict(exact_restore=data["exact"],substitutions=data["substitutions"],
                cell_map=bool(projection),money_unchanged=bool(projection and projection[1]==cells[1]["text"]),
                reference_unchanged=bool(projection and projection[3]==cells[3]["text"]))


def cautious(candidate, baseline):
    tables, rest, alerts, ms, cpu, rss = candidate
    if not tables or any(t["origin"]=="aligned" for t in tables) or alerts:
        # Keep the original reading. If crop rereads recovered additional
        # material when topology failed, preserve that as a separate unbound
        # hypothesis, never as another apparently authoritative table.
        ocr_cells="\n".join(c["text"] for t in tables if t["origin"]=="bitmap"
                            for c in t["cells"] if c["text"])
        text=baseline
        if ocr_cells:
            text+="\n[Relecture des zones : ordre et attribution non vérifiés]\n"+ocr_cells
        return [],text,alerts+["repli_sans_structure_certifiee"],ms,cpu,rss
    return candidate


def evaluate(args,doc,page,truth,plumber_page,work):
    width,height=page.get_size()
    svg_start,svg_wall=ptime(),wall()
    words=pdf_words(page)
    h,v=vector_segments(page)
    get_native_ms=ptime()-svg_start
    get_native_wall=wall()-svg_wall
    degrees=0
    raster=not bool(words)
    image=None; scan=[]; entire=[]
    ocr_wall=ocr_cpu=ocr_mem=0.
    result={}
    if raster:
        start,ws=ptime(),wall()
        bitmap=page.render(scale=200/72)
        image=bitmap.to_pil().copy().convert("L")
        bitmap.close()
        rows,ow,oc,om=recognize(args,[image],work)
        row=rows[0]
        if row.get("status")!="ok":
            raise RuntimeError("stock OCR frame failed")
        degrees=row["orientation"]["applied"]
        raw_width,raw_height=width,height
        if degrees in (90,270):width,height=height,width
        image=image.rotate(degrees,expand=True)
        ocr_wall=wall()-ws+get_native_wall
        ocr_cpu=ptime()-start+oc+get_native_ms
        ocr_mem=om
        scan=ocr_lines(row,degrees,width,height)
        entire=scan
    else:
        entire=words
    baseline=render_words(entire)
    result["linear"]=([],baseline,["structure_non_reconstituee"],get_native_wall+ocr_wall if not raster else ocr_wall,
                      get_native_ms+ocr_cpu if not raster else ocr_cpu,ocr_mem)
    vt,ve=grid_tables(h,v,"vector")
    a0,w0=wall(),ptime()
    at,ae=align(entire)
    align_wall,align_cpu=wall()-a0,ptime()-w0
    if not raster:
        a,w=wall(),ptime()
        pr=plumber(plumber_page)
        # Keep all native evidence when reference assignment is incomplete; do
        # not use PDFium to “help” pdfplumber's cell transcription.
        pr_rest,v_error=table_words(words,copy.deepcopy(pr))
        result["pdfplumber_lines"]=(pr,pr_rest,v_error,wall()-a+get_native_wall,ptime()-w+get_native_ms,0)
    a,w=wall(),ptime()
    remain,warn=table_words(words,vt)
    if not raster:
        result["vector"]=(vt,remain or (baseline if not vt else ""), ve+warn,
                          wall()-a+get_native_wall,ptime()-w+get_native_ms,0)
    a,w=wall(),ptime()
    ar,aw=table_words(entire,at)
    if at: ae.append("hypothese_alignement_sans_bordures")
    if raster and not at: ae.append("geometrie_ocr_ligne_insuffisante")
    result["aligned"]=(at,ar,ae+aw,wall()-a+align_wall+(ocr_wall if raster else get_native_wall),
                       ptime()-w+align_cpu+(ocr_cpu if raster else get_native_ms),ocr_mem)
    if not raster:
        result["hybrid_stock"]=result["vector"] if vt else result["aligned"]
        result["hybrid_words"]=result["hybrid_stock"]
        result["hybrid_adaptive"]=result["hybrid_stock"]
        result["hybrid_guarded"]=cautious(result["hybrid_adaptive"],baseline)
        return result,degrees
    a,w=wall(),ptime()
    rh,rv=raster_segments(image,width,height)
    rt,re=grid_tables(rh,rv,"bitmap")
    detect_wall,detect_cpu=wall()-a,ptime()-w
    a,w=wall(),ptime()
    quick=copy.deepcopy(rt)
    rem, crossed = assign(entire,quick)
    # A cell is empty only when the inset crop also has no substantial
    # ink. Otherwise the line reader may have missed or coalesced it.
    needs_cell_ocr = crossed>0 or any(
        c["text"]=="" and np.count_nonzero(np.asarray(raster_crop(image,c["bbox"],width,height))<125)>40
        for t in quick for c in t["cells"])
    quick_wall,quick_cpu=wall()-a,ptime()-w
    rr,re2,read_wall,read_cpu,mem=table_ocr(args,rt,image,width,height,work,entire) if rt else (baseline,["grille_non_confirmee"],0,0,0)
    result["image"]=(rt,rr,re+re2,ocr_wall+detect_wall+read_wall,ocr_cpu+detect_cpu+read_cpu,max(mem,ocr_mem))
    result["hybrid_stock"]=result["image"] if rt else result["aligned"]
    if quick and not needs_cell_ocr:
        result["hybrid_adaptive"]=(quick,render_words(rem),[],ocr_wall+detect_wall+quick_wall,
                                   ocr_cpu+detect_cpu+quick_cpu,ocr_mem)
    elif rt:
        result["hybrid_adaptive"]=(rt,rr,re+re2,ocr_wall+detect_wall+quick_wall+read_wall,
                                   ocr_cpu+detect_cpu+quick_cpu+read_cpu,max(mem,ocr_mem))
    else:
        result["hybrid_adaptive"]=result["aligned"]
    if rt:
        result["hybrid_words"]=result["image"]
    else:
        a,w=wall(),ptime()
        ts,cpu=tesseract(args,image,work,width,height)
        bt,be=align(ts)
        rest,be2=table_words(ts,bt)
        # Compare reference TSV as a separate path. A changed OCR engine cannot
        # be credited as a geometry-only gain or substitute for production OCR.
        if ts:
            result["hybrid_words"]=(bt,rest,be+be2,ocr_wall+detect_wall+wall()-a,ocr_cpu+detect_cpu+ptime()-w+cpu,ocr_mem)
        else:
            result["hybrid_words"]=([],baseline,["comparateur_sans_sortie"],ocr_wall+detect_wall+wall()-a,
                                    ocr_cpu+detect_cpu+ptime()-w+cpu,ocr_mem)
    if row["orientation"]["status"]!="automatic":
        for key in ("image","aligned","hybrid_stock","hybrid_words","hybrid_adaptive"):
            result[key][2].append("orientation_non_confirmee")
    result["hybrid_guarded"]=cautious(result["hybrid_adaptive"],baseline)
    return result,degrees


def run(args):
    with tempfile.TemporaryDirectory(prefix="m6a-public-synthetic-") as tmp:
        base=Path(tmp)/"fixtures"
        if args.stress:
            from stress import generate as stress_generate
            stress_generate(base)
        else:
            generate(base)
        manifest=json.loads((base/"truth.json").read_text())
        results=[]
        examples={}
        for doc in manifest:
            if args.only and doc["id"] not in args.only:continue
            for truth in doc["pages"]:
                work=Path(tmp)/"working"; work.mkdir(exist_ok=True)
                name=doc["id"]+"-"+str(truth["page"]+1)
                with pdfium.PdfDocument(base/doc["file"]) as pdf, pdfplumber.open(base/doc["file"]) as prop:
                    methods,degrees=evaluate(args,doc,pdf[truth["page"]],truth,prop.pages[truth["page"]],work)
                data=dict(id=name,scan=truth["raster"],rotation=truth["rotation"],applied=degrees,methods={})
                for k,entry in methods.items():
                    tables,_,warnings,ms,cpu,rss=entry
                    whole,md=emits(entry)
                    data["methods"][k]={**score(truth["tables"],tables,whole),
                        "wall_ms":round(ms,2),"cpu_ms":round(cpu,2),"reader_peak_kib":rss,
                        "notices":sorted(set(warnings))}
                    if k=="linear":
                        examples[name]={"before":fenced_literal(entry[1])}
                    if k in ("hybrid_stock","hybrid_words","hybrid_guarded"):
                        examples[name][k]=md
                results.append(data)
                print(name,file=sys.stderr,flush=True)
        report=dict(pdfium=str(pdfium.PDFIUM_INFO),pypdfium2=str(pdfium.PYPDFIUM_INFO),
                    numpy=np.__version__,platform=platform.platform(),dpi=200,
                    python_peak_kib=resource.getrusage(resource.RUSAGE_SELF).ru_maxrss,
                    core_roundtrip=roundtrip(args.reader), pages=results)
        Path(args.output).write_text(json.dumps(report,ensure_ascii=False,indent=2)+"\n")
        if args.examples:
            ex="\n".join(
                f"## {key}\n\n### Avant : lecture linéaire\n\n{v['before']}\n\n### Après : hybride, OCR stock\n\n{v['hybrid_stock']}"+
                (f"\n### Repli prudent\n\n{v['hybrid_guarded']}" if v["hybrid_stock"]!=v["hybrid_guarded"] else "")
                for key,v in examples.items() if args.stress or key in {"native_invoice_ruled-1","native_merged_multiline-1","scan_merged_turned90-1","scan_salary_borderless-1"})
            Path(args.examples).write_text("# Exemples générés, toutes données fictives\n\n"+ex)


if __name__=="__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    for name in ("reader","models","ort","tessdata","output"):
        parser.add_argument("--"+name,required=True)
    parser.add_argument("--examples")
    parser.add_argument("--stress",action="store_true")
    parser.add_argument("--only",action="append")
    run(parser.parse_args())
