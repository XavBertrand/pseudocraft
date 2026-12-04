#!/usr/bin/env python3
"""Measure amortized LiteParse batch throughput, not per-page warm inference."""
import argparse
import os
import re
import tempfile
from pathlib import Path
from statistics import median

from bench import offline, run, write


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('bin', type=Path)
    p.add_argument('home', type=Path)
    p.add_argument('synth', type=Path)
    p.add_argument('results', type=Path)
    p.add_argument('--repeats', type=int, default=3)
    args = p.parse_args()
    count = len(list(args.synth.glob('*.pdf')))
    if args.repeats < 1 or not count:
        p.error('requires at least one PDF and one measured repeat')
    os.environ.update(HOME=str(args.home.resolve()), OMP_NUM_THREADS='1',
                      OMP_THREAD_LIMIT='1', OPENBLAS_NUM_THREADS='1',
                      RAYON_NUM_THREADS='1')
    offline(allow_local_pair=True)
    wall, rss, laps = [], [], []
    for _ in range(args.repeats):
        with tempfile.TemporaryDirectory() as tmp:
            _,err,ms,mem,status = run([args.bin,'batch-parse',args.synth,tmp,
                                         '--extension','.pdf','--dpi',200,
                                         '--ocr-backend','ocria-nano','--num-workers',1,
                                         '--format','json','--extract-blocks'])
            if status or len(list(Path(tmp).glob('*.json'))) != count:
                raise RuntimeError(f'batch result incomplete (exit={status})')
        per_file = []
        for line in err.splitlines():
            match = re.match(r'^\[liteparse\] (.*?) → .*? \(([0-9.]+)ms\)$', line)
            if match:
                per_file.append([Path(match[1]).stem, float(match[2])])
        if len(per_file) != count:
            raise RuntimeError('missing per-document CLI elapsed times')
        laps.append(per_file)
        wall.append(ms)
        rss.append(mem)
    write(args.results,{'docs':count,'batch_wall_ms':wall,
                        'amortized_ms_per_doc':round(median(wall)/count,1),
                        'first_doc_ms': [lap[0][1] for lap in laps],
                        'hot_document_ms_by_batch': [dict(lap[1:]) for lap in laps],
                        'hot_all_docs_p50_ms':median(ms for lap in laps for _,ms in lap[1:]),
                        'max_batch_rss_mib':max(rss)})


if __name__ == '__main__':
    main()
