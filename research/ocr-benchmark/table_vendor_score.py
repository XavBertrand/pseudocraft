#!/usr/bin/env python3
"""Check row/column and colspan in PP-Structure output from synthetic fixtures."""
import argparse, json
from html.parser import HTMLParser
from pathlib import Path
import bench
class Table(HTMLParser):
    def __init__(self):
        super().__init__()
        self.rows=[]; self.capture=False; self.span=1; self.parts=[]
    def handle_starttag(self,tag,attrs):
        if tag=='tr': self.rows.append([])
        if tag in ('td','th'):
            self.capture=True; self.span=int(dict(attrs).get('colspan','1')); self.parts=[]
    def handle_data(self,data):
        if self.capture: self.parts.append(data)
    def handle_endtag(self,tag):
        if tag in ('td','th') and self.rows:
            self.rows[-1].append((bench.norm(' '.join(self.parts)),self.span)); self.capture=False
p=argparse.ArgumentParser(description=__doc__)
p.add_argument('synthetic',type=Path);p.add_argument('structure_json',type=Path)
a=p.parse_args()
raw=json.loads(a.structure_json.read_text(encoding='utf-8'))['cases']
for key in ('ruled','unruled','merged'):
    if key not in raw: continue
    truth=json.loads((a.synthetic/(key+'.json')).read_text(encoding='utf-8'))['cells']
    tables=raw[key]['table_html']; q=Table()
    for t in tables: q.feed(t)
    shapes=[[span for _,span in row] for row in q.rows]
    top=([[3]] if key=='merged' else [])+[[1,1,1]]*5
    contents=q.rows[len(top)-4:] if len(q.rows)==len(top) else []
    good=sum(bench.fold(expected)==bench.fold(actual[0])
             for row_observed,row_truth in zip(contents,truth)
             for actual,expected in zip(row_observed,row_truth))
    print(key,'tables',len(tables),'topology_exact',shapes==top,'fields_in_exact_cell',f'{good}/{sum(map(len,truth))}')
