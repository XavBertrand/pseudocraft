#!/usr/bin/env python3
"""Official PP-StructureV3 reduced CPU preset; synthetic or provisioning only."""
import argparse, json, os, resource, time
from pathlib import Path
import bench

p=argparse.ArgumentParser(description=__doc__)
p.add_argument('--provision',action='store_true')
p.add_argument('--cache',type=Path,required=True)
p.add_argument('--synthetic',type=Path)
p.add_argument('--output',type=Path)
p.add_argument('--cases',nargs='+',help='Optional subset of generator case IDs')
p.add_argument('--repeat',type=int,default=2)
a=p.parse_args()
if a.provision and (a.synthetic or a.output or a.cases):
    p.error('model provisioning accepts no inputs')
if not a.provision and not (a.synthetic and a.output):
    p.error('offline validation requires synthetic inputs and result path')
os.environ.update(PADDLE_PDX_CACHE_HOME=str(a.cache),PADDLE_PDX_DISABLE_MODEL_SOURCE_CHECK='1',
                  OMP_NUM_THREADS='1',MKL_NUM_THREADS='1',OPENBLAS_NUM_THREADS='1')
if not a.provision: bench.offline(allow_local_pair=True)
from paddleocr import PPStructureV3

params=dict(device='cpu',cpu_threads=1,enable_mkldnn=False,
            use_doc_orientation_classify=True,use_doc_unwarping=False,use_textline_orientation=False,
            use_region_detection=False,use_seal_recognition=False,use_formula_recognition=False,
            use_chart_recognition=False,use_table_recognition=True,
            text_detection_model_name='PP-OCRv6_small_det',
            text_recognition_model_name='PP-OCRv6_small_rec',
            text_det_limit_side_len=1024,text_det_limit_type='max',
            wired_table_structure_recognition_model_name='SLANet_plus')
t=time.perf_counter(); model=PPStructureV3(**params); init=round((time.perf_counter()-t)*1000,1)
if a.provision:
    # The table sub-pipeline loads this lazily on the first table.
    from paddlex.inference.utils.official_models import official_models
    official_models['PP-LCNet_x1_0_textline_ori']
else:
    import re
    def clean(x):
        import html
        return html.unescape(re.sub(r'<[^>]+>', ' ', x))
    cases={}
    for j in sorted(a.synthetic.glob('*.json')):
        if a.cases and j.stem not in a.cases: continue
        png=j.with_suffix('.png'); truth=json.loads(j.read_text(encoding='utf-8')); times=[]
        for _ in range(a.repeat):
            b=time.perf_counter(); output=list(model.predict(str(png)))
            times.append(round((time.perf_counter()-b)*1000,1))
        m=output[0].json['res']; blocks=m.get('parsing_res_list',[])
        lines=[clean(b['block_content']) for b in blocks]
        tables=m.get('table_res_list',[])
        cases[j.stem]={'ms':times,**bench.score(truth,'\n'.join(lines)),
                       'table_count':len(tables),
                       'table_html':[t['pred_html'] for t in tables if 'pred_html' in t]}
        bench.write(a.output,{'init_ms':init,'params':params,'peak_rss_mib':resource.getrusage(resource.RUSAGE_SELF).ru_maxrss/1024,'cases':cases})
