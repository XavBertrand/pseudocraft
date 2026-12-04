#!/usr/bin/env python3
"""Measure a reused Indra pipeline separately from process startup; Linux only."""
import argparse
import os
import time
from pathlib import Path
from statistics import median

from bench import offline, write


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('model', type=Path)
    p.add_argument('synth', type=Path)
    p.add_argument('results', type=Path)
    p.add_argument('--repeats', type=int, default=3)
    args = p.parse_args()
    inputs = sorted(args.synth.glob('*.pdf'))
    if args.repeats < 1 or not inputs:
        p.error('requires at least one PDF and one measured repeat')
    os.environ.update(HF_HUB_OFFLINE='1', HF_HUB_DISABLE_TELEMETRY='1',
                      OMP_NUM_THREADS='1', OMP_THREAD_LIMIT='1', OPENBLAS_NUM_THREADS='1')
    offline()
    t = time.perf_counter()
    import indra_ocr
    import resource
    imported = time.perf_counter()
    converter = indra_ocr.load(args.model, threads=1, dpi=200, mode='auto',
                               math=False, furniture=True,
                               providers=['CPUExecutionProvider'])
    loaded = time.perf_counter()
    list(converter.convert(inputs[0]))
    warmed = time.perf_counter()
    results = {'import_ms':round((imported-t)*1000,1),
               'init_session_ms':round((loaded-imported)*1000,1),
               'first_page_ms':round((warmed-loaded)*1000,1), 'cases':{}}
    for path in inputs:
        times=[]
        for _ in range(args.repeats):
            started=time.perf_counter()
            pages=list(converter.convert(path))
            assert pages
            times.append(round((time.perf_counter()-started)*1000,1))
        results['cases'][path.stem] = {'hot_doc_ms':times,'hot_doc_p50_ms':median(times)}
    results['peak_self_mib']=round(resource.getrusage(resource.RUSAGE_SELF).ru_maxrss/1024,1)
    write(args.results,results)


if __name__ == '__main__':
    main()
