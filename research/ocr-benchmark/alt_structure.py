#!/usr/bin/env python3
"""CPU document pipeline probe: LCNet + DocLayoutV3 + PP-OCRv6 small + SLANet+.

Not the complete PaddleX/PP-StructureV3 implementation. Its probes avoid
formulas, dewarping and specialized cell detectors; read results accordingly.
"""
import argparse
import json
from pathlib import Path
import re
import statistics
import time

import alt_paddle as p

def read_config(path):
    return p.yaml.safe_load(path.read_text(encoding="utf-8"))

def ort_model(weights, name, threads):
    return p.session(weights / name / "inference.onnx", threads)

def layout(model, im):
    h,w=im.shape[:2]
    x=p.cv2.resize(p.cv2.cvtColor(im,p.cv2.COLOR_BGR2RGB),(800,800),interpolation=p.cv2.INTER_CUBIC)
    pred, _, _=model.run(None,{"image":p.np.ascontiguousarray(x.transpose(2,0,1)[None].astype(p.np.float32)/255),
                             "im_shape":p.np.array([[800,800]],p.np.float32),
                             "scale_factor":p.np.array([[800/h,800/w]],p.np.float32)})
    blocks=[]
    for label,score,x1,y1,x2,y2,rank in pred:
        if score>=.5:
            b=(max(0,int(x1)),max(0,int(y1)),min(w,int(p.np.ceil(x2))),min(h,int(p.np.ceil(y2))))
            if b[2]>b[0] and b[3]>b[1]:
                blocks.append((int(rank),int(label),b,float(score)))
    return sorted(blocks)

def table(model, im, tokens):
    h,w=im.shape[:2]; ratio=488/max(h,w)
    aw,ah=round(w*ratio),round(h*ratio)
    resized=p.cv2.resize(im,(aw,ah),interpolation=p.cv2.INTER_LINEAR)
    x=p.np.zeros((1,3,488,488),p.np.float32)
    x[:,:,:ah,:aw]=p.normalize(resized)
    bounds, probs=model.run(None,{model.get_inputs()[0].name:x})
    if len(tokens)!=probs.shape[-1]:
        raise RuntimeError(f"Table vocab mismatch {len(tokens)} / {probs.shape[-1]}")
    tag, defined=[],[]
    for i, idx in enumerate(probs[0].argmax(-1)):
        s=tokens[idx]
        if s=="eos" and i>0:
            break
        if s=="sos":
            continue
        tag.append(s)
        if s in {"<td></td>","<td","<td>"}:
            quad=bounds[0,i].reshape(4,2) * [488/ratio,488/ratio]
            defined.append((float(quad[:,0].min()),float(quad[:,1].min()),float(quad[:,0].max()),float(quad[:,1].max())))
    return "".join(tag),defined

def pick_box(x,y,boxes):
    poss=[(i,max(1.,(r-l)*(b-t))) for i,(l,t,r,b) in enumerate(boxes) if l<=x<=r and t<=y<=b]
    return min(poss,key=lambda pair:pair[1])[0] if poss else None

def table_grade(html, cells, truth):
    counts=[len(re.findall(r"<td(?:\s|>)",row)) for row in re.findall(r"<tr>(.*?)</tr>",html)]
    flat_truth=[s for row in truth["cells"] for s in row]
    data_match=0
    for row_i,row in enumerate(truth["cells"]):
        # Synthetic tables all have one header. A genuine colspan=3 adds one preceding row.
        merged_offset=int(counts[:1]==[1])
        pred_row=row_i+1+merged_offset
        if pred_row>=len(counts):
            continue
        read=cells[sum(counts[:pred_row]):sum(counts[:pred_row+1])]
        for c, exp in enumerate(row):
            if c<len(read) and p.text_norm(exp)==p.text_norm(read[c]):
                data_match+=1
    return {"predicted_cells_by_row":counts,"colspan3_detected":'colspan="3"' in html,
            "associated_fields_exact":data_match,"associated_fields_total":len(flat_truth)}

def probe(im, ori, lay, det, rec, sla, tokens, chars, labels, truth):
    clock=time.perf_counter
    begin=clock()
    angle,confidence=p.doc_angle(ori,im,"center")
    if angle:
        im=p.np.rot90(im,angle//90).copy()
    a=clock(); blocks=layout(lay,im); b=clock()
    boxes=p.detect(det,im); c=clock()
    texts=[p.recognize(rec,p.crop(im,q),chars) for q in boxes]
    d=clock()
    block_idx=[pick_box(*q.mean(axis=0),[z[2] for z in blocks]) for q in boxes]
    struct=[]; ordered=[]
    for i,(_,label,box,score) in enumerate(blocks):
        inds=[j for j,k in enumerate(block_idx) if k==i]
        if labels[label]=="table":
            x1,y1,x2,y2=box
            html,cell_boxes=table(sla,im[y1:y2,x1:x2],tokens)
            per_cell=[[] for _ in cell_boxes]
            unassigned=0
            for j in inds:
                x,y=boxes[j].mean(axis=0)
                cidx=pick_box(x-x1,y-y1,cell_boxes)
                if cidx is None:
                    unassigned+=1
                else:
                    per_cell[cidx].append(texts[j])
            struct.append({"layout_score":score,"cells_detected":len(cell_boxes),
                           "ocr_lines_unassigned_inside_table":unassigned,
                           **table_grade(html,[" ".join(t) for t in per_cell],truth)})
        ordered.extend(texts[j] for j in inds)
    # Layout failure does not silently delete text; unresolved lines remain visible separately.
    ordered.extend(texts[j] for j,k in enumerate(block_idx) if k is None)
    e=clock()
    timings={k:(hi-lo)*1000 for k,lo,hi in (
        ("orientation",begin,a),("layout",a,b),("detection",b,c),("recognition",c,d),("table_and_order",d,e),("total",begin,e))}
    return {"angle":angle,"orientation_score":confidence,"layout_boxes":len(blocks),
            "ocr_lines_outside_all_blocks":block_idx.count(None),"tables":struct,
            "metrics":p.grade(truth,"\n".join(ordered))},timings

def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--weights",type=Path,required=True)
    parser.add_argument("--synthetic",type=Path,required=True)
    parser.add_argument("--output",type=Path,required=True)
    parser.add_argument("--threads",type=int,default=2)
    parser.add_argument("--repeat",type=int,default=3)
    args=parser.parse_args()
    if args.threads<1 or args.repeat<1:
        parser.error("threads and repeat must be positive")
    p.cv2.setNumThreads(1)
    start=time.perf_counter()
    names=("PP-LCNet_x1_0_doc_ori_onnx","PP-DocLayoutV3_onnx","PP-OCRv6_small_det_onnx","PP-OCRv6_small_rec_onnx","SLANet_plus_onnx")
    models=[ort_model(args.weights,n,args.threads) for n in names]
    tokens=read_config(args.weights/names[4]/"inference.yml")["PostProcess"]["character_dict"]
    if "<td>" in tokens:
        tokens.remove("<td>")
    if "<td></td>" not in tokens:
        tokens.append("<td></td>")
    tokens=["sos"]+tokens+["eos"]
    chars=[""]+read_config(args.weights/names[3]/"inference.yml")["PostProcess"]["character_dict"]+[" "]
    labels=read_config(args.weights/names[1]/"inference.yml")["label_list"]
    init=(time.perf_counter()-start)*1000
    results=[]
    for photo in sorted(args.synthetic.glob("*.png")):
        truth=json.loads(photo.with_suffix(".json").read_text(encoding="utf-8"))
        times=[]
        for _ in range(args.repeat):
            start=time.perf_counter()
            im=p.cv2.imread(str(photo)); decode=(time.perf_counter()-start)*1000
            if im is None:
                raise RuntimeError(f"Unreadable image: {photo}")
            row,t=probe(im,*models,tokens,chars,labels,truth); t["decode"]=decode; t["total"]+=decode
            times.append(t)
        hot=times[1:] if len(times)>1 else times
        results.append({"synthetic_id":photo.stem,**row,
                        "latency_ms":{"first":times[0],"hot":{k:statistics.median(i[k] for i in hot) for k in hot[0]}}})
    if not results:
        raise RuntimeError("no synthetic files")
    report={"init_ms":init,"peak_rss_mib_process":p.peak_rss_mib(),"cpu_intra_op_threads":args.threads,
            "weights_bytes":{name:(args.weights/name/"inference.onnx").stat().st_size for name in names},"rows":results}
    args.output.write_text(json.dumps(report,indent=2,ensure_ascii=False)+"\n",encoding="utf-8")

if __name__=="__main__":
    main()
