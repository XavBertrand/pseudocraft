#!/usr/bin/env python3
"""Compare LiteParse/OCRia and Indra on the generated synthetic corpus offline.
Model setup is intentionally separate; nothing downloads while this runs.
"""
import argparse
import collections
import json
import os
import re
from html.parser import HTMLParser
from pathlib import Path
from statistics import median

from bench import fold, known, norm, offline, run, score, write


def parsers(s, engine):
    if engine == 'indra':
        return [json.loads(x) for x in s.splitlines() if x.strip()]
    return json.loads(s)['pages']


def text_of(p, engine):
    if engine == 'indra':
        # The README's textual lines preserve accents/order and contain no Markdown.
        return '\n'.join(x['text'] for x in p.get('lines', []))
    return p.get('text', '')


class TableRows(HTMLParser):
    def __init__(self):
        super().__init__(convert_charrefs=True)
        self.rows, self.row, self.cell = [], None, None

    def handle_starttag(self, tag, attrs):
        if tag == 'tr':
            self.row = []
        if tag in ('td', 'th') and self.row is not None:
            self.cell = []

    def handle_data(self, data):
        if self.cell is not None:
            self.cell.append(data)

    def handle_endtag(self, tag):
        if tag in ('td', 'th') and self.cell is not None:
            self.row.append(fold(''.join(self.cell)))
            self.cell = None
        if tag == 'tr' and self.row is not None:
            self.rows.append(self.row)
            self.row = None


def table_rows(markdown, truth):
    pipe_rows = []
    for line in markdown.splitlines():
        # This metric does not claim span-level HTML/JSON topology.
        if line.strip().startswith('|') and line.strip().endswith('|'):
            pipe_rows.append([fold(x) for x in line.strip()[1:-1].split('|')])
    parser = TableRows()
    parser.feed(markdown)
    candidates = pipe_rows + parser.rows
    hits = 0
    for row in truth['cells']:
        hits += any(len(x) == len(row) and all(known(s, c) for s, c in zip(row, x))
                    for x in candidates)
    return hits, bool(candidates)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('engine', choices=['ocria','indra'])
    p.add_argument('synth', type=Path)
    p.add_argument('output', type=Path)
    p.add_argument('--bin', required=True, type=Path)
    p.add_argument('--indra-model', type=Path)
    p.add_argument('--lit-home', type=Path)
    p.add_argument('--repeats', type=int, default=3)
    p.add_argument('--threads', type=int, default=1)
    args = p.parse_args()
    if args.repeats < 1:
        p.error('--repeats must be at least one')
    if args.engine == 'ocria':
        if not args.lit_home: p.error('requires --lit-home with preinstalled OCRia')
        os.environ['HOME'] = str(args.lit_home.resolve())
    else:
        if not args.indra_model: p.error('requires --indra-model with verified Indra weights')
    os.environ.update(HF_HUB_OFFLINE='1', HF_HUB_DISABLE_TELEMETRY='1',
                      OMP_NUM_THREADS=str(args.threads), OMP_THREAD_LIMIT=str(args.threads),
                      OPENBLAS_NUM_THREADS=str(args.threads), PYTHONUTF8='1')

    def cmd(pdf, fmt):
        if args.engine == 'indra':
            return [args.bin, pdf, '--model-dir', args.indra_model, '--cores', args.threads,
                    '--dpi', 200, '--no-math', '--keep-furniture', '--format', fmt]
        return [args.bin, 'parse', pdf, '--ocr-backend', 'ocria-nano', '--num-workers',
                args.threads, '--dpi', 200, '--keep-headers-footers', '--format', fmt,
                '--quiet'] + (['--extract-blocks'] if fmt == 'json' else ['--image-mode','off','--no-links'])

    # Restore OS-level confidentiality even if an upstream CLI setting changes.
    offline(allow_local_pair=args.engine == 'ocria')
    cases = {}
    for case in sorted(args.synth.glob('*.json')):
        truth = json.loads(case.read_text(encoding='utf-8'))
        pdf = case.with_suffix('.pdf')
        row = dict(status='ok', cli_wall_ms=[], peak_child_mib=0)
        for _ in range(args.repeats):
            s, _, ms, rss, status = run(cmd(pdf, 'json'))
            row['cli_wall_ms'].append(ms)
            row['peak_child_mib'] = max(rss, row['peak_child_mib'])
            if status:
                row.update(status='failed', exit=status)
                break
        if row['status'] != 'ok':
            cases[case.stem] = row
            write(args.output, cases)
            continue
        pages = parsers(s, args.engine)
        text = '\n'.join(text_of(page,args.engine) for page in pages)
        row.update(score(truth, text))
        normalized_text = norm(text)
        row['fields_case_sensitive'] = sum(
            bool(re.search(r'(?<!\w)'+re.escape(norm(f))+r'(?!\w)', normalized_text))
            for f in truth['fields']
        )
        # Field class counts use corpus labels only. The table address/class
        # grouping is positional; dates/references elsewhere follow corpus truth.
        kinds = (['name','address','reference'] * len(truth['cells'])
                 if truth['cells'] else ['name','address','date','reference'] * (len(truth['fields'])//4))
        fields = collections.defaultdict(lambda:[0,0])
        for kind, field in zip(kinds, truth['fields'], strict=True):
            fields[kind][0] += int(known(field,text))
            fields[kind][1] += 1
        row['exact_by_class'] = dict(fields)
        if args.engine == 'indra':
            row['independent_page_timings_ms'] = [{
                k:round(v,1) for k,v in x.get('timings', {}).items()}
                for x in pages]
            row['applied_rotation'] = [x.get('rotation') for x in pages]
            row['applied_deskew'] = [x.get('skew') for x in pages]
        if truth['cells'] or case.stem in ('columns','en-columns'):
            if args.engine=='indra':
                md = '\n'.join(x.get('markdown', '') for x in pages)
                ret = 0
            else:
                md, _, _, _, ret = run(cmd(pdf, 'markdown'))
            exact, detected = table_rows(md, truth) if not ret else (None,None)
            if truth['cells']:
                row['markdown_rows_exact'] = exact
            row['table_emitted'] = detected
        row['median_cli_wall_ms']=median(row['cli_wall_ms'])
        cases[case.stem]=row
        write(args.output, cases)


if __name__ == '__main__':
    main()
