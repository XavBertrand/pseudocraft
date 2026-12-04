#!/usr/bin/env python3
"""Build a public report from public synthetic metrics and private *aggregate* counters."""
import argparse, json, statistics as stats
from pathlib import Path

p=argparse.ArgumentParser(description=__doc__)
p.add_argument('--root',type=Path,required=True)
p.add_argument('--baseline',type=Path,required=True)
p.add_argument('--private',type=Path,required=True)
p.add_argument('--private-v6',type=Path)
p.add_argument('--private-indra',type=Path)
p.add_argument('--private-ocria',type=Path)
a=p.parse_args()
def read(path): return json.loads(path.read_text(encoding='utf-8')) if path and path.is_file() else {}
def load(name): return read(a.root/name)
def pct(n,d): return f'{100*n/d:.1f} %' if d else '—'
def count(n,d): return f'{n}/{d}' if d else '—'
def sum_col(rows,key): return sum(x.get(key,0) for x in rows)
def med(xs): return round(stats.median(xs)) if xs else '—'
def tq(row): return row.get('exit',0)==0 and row.get('status','ok')=='ok'
def mapped_alt(js):
    out={}
    for d in js.get('rows',[]):
        m=d['metrics']
        out[d['synthetic_id']]={**m,'chars':m['ref_chars'],'words':m['ref_words'],
              'accented_words':m.get('accented_total',0),'order_pairs':m.get('anchor_pairs_total',0),
              'order_pairs_ok':m.get('anchor_pairs_ok',0),
              'ms':[d.get('latency_ms',{}).get('hot',{}).get('total',0)],
              'peak_child_mib':js['peak_rss_mib_process']}
    return out
base=read(a.baseline)
engines={}
for mode,name in [('tess-3','Tess. PSM 3'),('tess-1','Tess. + OSD'),('native','Pile native')]:
    rows={k:x[mode] for k,x in base.items() if mode in x}
    if rows: engines[name]=rows
for f,name in [('alt_small_off.json','v6 small'),('alt_small_center.json','v6 small + LCNet'),('alt_medium_off.json','v6 medium'),('alt_medium_center.json','v6 medium + LCNet'),('alt_structure.json','Composition ONNX')]:
    d=mapped_alt(load(f))
    if d: engines[name]=d
for f,name in [('ocria_indra_metrics.json','Indra'),('ocria_liteparse_1cpu_metrics.json','OCRia (1 CPU)')]:
    d=load(f)
    if d: engines[name]={k:{**v,'fields_exact':v.get('fields_case_sensitive',v.get('fields_exact',0))} for k,v in d.items()}
docstruct={}
for f in ('structure_vendor_tables.json','structure_vendor_rotations.json','structure_vendor_metrics.json'):
    st=load(f)
    for k,v in st.get('cases',{}).items():
        docstruct[k]={**v,'peak_child_mib':st['peak_rss_mib']}
if docstruct: engines['PP-Structure V3 (CPU)']=docstruct
s=['# Résultats expérimentaux', '', '## Synthétique : agrégats sur vérité terrain', '',
   '| Moteur / pipeline | Pages OK / essayées | Champs exacts | CER | WER | Mots retrouvés | Mots accentués retrouvés | Adjacences d’ordre | Même ligne (tableaux) | Médiane indicative ms | Pic RSS Mio |',
   '|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|']
for name,d in engines.items():
    rs=list(d.values()); ok=sum(map(tq,rs))
    # Failures in the reference benchmark still count as missing outputs.
    ms=[stats.median(x['ms'] if 'ms' in x else x.get('cli_wall_ms',[])) for x in rs if tq(x) and (x.get('ms') or x.get('cli_wall_ms'))]
    f=lambda n,d:count(sum_col(rs,n),sum_col(rs,d))
    q=lambda n,d:pct(sum_col(rs,n),sum_col(rs,d))
    vals=[name,count(ok,len(rs)),f('fields_exact','fields_total'),q('char_errors','chars'),q('word_errors','words'),
          q('words_present','words') if any('words_present' in x for x in rs) else '—',f('accented_present','accented_words'),
          f('order_pairs_ok','order_pairs'),f('rows_colocated','rows_total'),med(ms),round(max((x.get('peak_child_mib',0) for x in rs),default=0)) or '—']
    s.append('| '+' | '.join(map(str,vals))+' |')
s+=['','Un tiret indique une mesure non effectuée ou non applicable, pas un score nul. La colonne « même ligne » concerne le texte plat, pas la grille HTML (voir les annexes). Champs stricts (casse comprise) sauf relevé PaddleX officiel sans distinction de casse ; voir les JSON et notes d’adaptateur pour les champs supplémentaires. Pour les CLI, l’appel comprend un redémarrage du processus ; pour v6, la colonne temps est le banc chaud, poids déjà chargés. On ne compare pas ces chiffres comme s’ils couvraient le même chemin.','',
    '### Détail synthétique par document (champs exacts / attendus)', '']
s+=['| Cas | '+' | '.join(engines)+' |','|---'+'|---:'*len(engines)+'|']
cases=sorted({x for d in engines.values() for x in d})
for case in cases:
    row=[]
    for d in engines.values():
        x=d.get(case,{})
        row.append(count(x.get('fields_exact',0),x.get('fields_total',0)) if x else '—')
    s.append('| '+case+' | '+' | '.join(row)+' |')
s+=['','### Détail synthétique par document (CER / WER)', '',
    '| Cas | '+' | '.join(engines)+' |','|---'+'|---:'*len(engines)+'|']
for case in cases:
    row=[]
    for d in engines.values():
        x=d.get(case,{})
        row.append(pct(x.get('char_errors',0),x.get('chars',0))+' / '+pct(x.get('word_errors',0),x.get('words',0)) if x else '—')
    s.append('| '+case+' | '+' | '.join(row)+' |')
priv=read(a.private); v6=read(a.private_v6).get('docs',{}); indra=read(a.private_indra); ocria=read(a.private_ocria)
s+=['','## Pièces privées : agrégats sans contenu', '',
    'Cellules : nombre de mots émis / recouvrement exact de la couche texte existante. Le dénominateur est un nombre de mots (avec répétitions, normalisés), jamais une vérité terrain des scans. Aucun relevé de noms, valeurs, images ou texte des pièces ne figure dans les sorties publiées.',
    '', '| Doc | Pages | Pages avec texte / image | Tess. PSM 3 | Tess. + OSD | Pile native | v6 small brut | v6 small + LCNet | Indra | OCRia |',
    '|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|']
public={}
def display(r):
    if not r: return '—'
    return str(sum_col(r,'words'))+' / '+pct(sum_col(r,'hit'),sum_col(r,'ref'))
for k,x in priv.items():
    pages=x['pages']
    nt=sum(bool(p.get('engines',{}).get('tess-3',{}).get('native_token_count')) for p in pages)
    ni=sum(bool(p.get('raster_objects')) for p in pages)
    ninfo=x.get('native_ocr') or {}
    counters={'pages':x['page_count'],'with_text':nt,'with_image':ni,'native_preview':ninfo,'engines':{}}
    def group(label,rows,doc_ms=None,rss=None,per_page=None):
        if not rows: return '—'
        counters['engines'][label]={'words_emitted':sum_col(rows,'words'),'reference_tokens':sum_col(rows,'ref'),
            'reference_tokens_matched':sum_col(rows,'hit'),'pages_observed':len(rows)}
        if doc_ms is not None: counters['engines'][label]['doc_ms']=doc_ms
        if rss is not None: counters['engines'][label]['peak_child_mib']=rss
        if per_page:
            ordered=sorted(per_page)
            counters['engines'][label]['page_ms_p50']=round(stats.median(ordered),1)
            counters['engines'][label]['page_ms_max']=round(max(ordered),1)
        return display(rows)
    def tess(label):
        r=[p['engines'][label] for p in pages if label in p.get('engines',{})]
        return group(label,[{'words':q.get('extracted_words',0),'ref':q.get('native_token_count',0),'hit':q.get('native_tokens_matched',0)} for q in r],
                     (ninfo.get('render_infer_doc_ms') if label=='native' else sum(p.get('render_ms',0) for p in pages)+sum_col(r,'process_ms')),
                     (ninfo.get('peak_child_mib') if label=='native' else max((q.get('peak_child_mib',0) for q in r),default=0)),
                     [p.get('render_ms',0)+p['engines'][label]['process_ms'] for p in pages if label in p.get('engines',{})] if label!='native' else None)
    def pp(label):
        d=v6.get(k,{})
        r=[p['engines'][label] for p in d.get('pages',[]) if label in p.get('engines',{})]
        return group(label,[dict(words=q['extracted_words'],hit=q['native_tokens'][0],ref=q['native_tokens'][1]) for q in r],
                     round(sum_col(r,'infer_ms')+sum_col(d.get('pages',[]),'render_ms')
                           +(sum_col(d.get('pages',[]),'lcnet_ms') if label.endswith('lcnet') else 0),1) if r else None,
                     per_page=[p.get('render_ms',0)+p['engines'][label]['infer_ms']+(p.get('lcnet_ms',0) if label.endswith('lcnet') else 0) for p in d.get('pages',[]) if label in p.get('engines',{})])
    def cli(label,record):
        r=[p for p in record.get('pages',[]) if p.get('extracted')]
        return group(label,[dict(words=q.get('words',0),hit=q.get('native_tokens_matched',0),ref=q['native_token_count']) for q in r],
                     record.get('process_ms'),record.get('peak_child_mib'))
    vals=[k,x['page_count'],str(nt)+' / '+str(ni),tess('tess-3'),tess('tess-1'),tess('native'),
          pp('small-raw'),pp('small-lcnet'),cli('indra',indra.get(k,{})),cli('ocria',ocria.get(k,{}))]
    public[k]=counters
    s.append('| '+' | '.join(map(str,vals))+' |')
s+=['','Le fichier [private-aggregate.json](private-aggregate.json) contient les compteurs, temps par document et éventuels refus. Pondérer les scores par le volume n’en fait pas une mesure annotée. Pour un moteur qui choisit de conserver une couche texte, un bon recouvrement est attendu mais ne renseigne pas sur ce qui manque dans les images.','']
a.root.joinpath('private-aggregate.json').write_text(json.dumps(public,indent=2)+'\n',encoding='utf-8')
a.root.joinpath('MEASURES.md').write_text('\n'.join(s),encoding='utf-8')
