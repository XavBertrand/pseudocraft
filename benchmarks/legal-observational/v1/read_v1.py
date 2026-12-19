"""Compare exactly observed V1 stage/labels, never promote legacy aggregates."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import unittest

PINS={'base':'ff0e9c078e79e58de6bb948bbc65be653e265c32',
      'head':'39bdf03d1e745a90f789107938557c97590457b4'}
TAG=re.compile(r'[a-z][a-z0-9_]{0,80}\Z')

def pair(a,b):
    for role,arm in (('base',a),('head',b)):
        if arm.get('role')!=role or arm.get('engine_sha')!=PINS[role]:
            raise ValueError('Wrong pinned comparison arm')
    pa,pb=a.get('receipt'),b.get('receipt')
    def dst(p):
        return None if p is None else {k:p.get(k) if isinstance(p.get(k),str) and TAG.fullmatch(p[k]) else None
               for k in ('stage','verdict','failure_reason')}
    x,y=dst(pa),dst(pb)
    exact_evidence=all(a.get(k) and a.get(k)==b.get(k) for k in
        ('evaluator_sha','corpus_manifest_sha256','probe_sha256'))
    same=bool(exact_evidence and x and y and x==y and all(x.values()) and x['verdict']=='product_failure')
    return {'scope':'v1_native_legacy_step_diagnostic_only','trusted_common_inputs_verified':exact_evidence,
       'same_observed_product_blocker':same,'base':x,'head':y,
       'comparison':'unknown', 'can_merge':False,'occurrence_coverage':'unknown','dpapi_webview_restart':'unknown'}

def load(root):
    p=Path(root)
    m=json.loads((p/'v1-observation.json').read_text(encoding='utf-8-sig'))
    claim=m.get('webview_receipt_sha256')
    if claim is not None:
        proof=(p/'v1-webview-aggregate.json').read_bytes()
        if hashlib.sha256(proof).hexdigest()!=claim:raise ValueError('Receipt hash mismatch')
        m['receipt']=json.loads(proof)
    return m

class Tests(unittest.TestCase):
    def test_not_verdict(self):
        r={'evaluator_sha':'p','corpus_manifest_sha256':'p','probe_sha256':{'probe':'p'},
           'receipt':{'stage':'review','verdict':'product_failure','failure_reason':'not_removable'}}
        x=pair(dict(r,role='base',engine_sha=PINS['base']),dict(r,role='head',engine_sha=PINS['head']))
        self.assertTrue(x['same_observed_product_blocker'])
        self.assertEqual(x['comparison'],'unknown')

if __name__=='__main__':
    p=argparse.ArgumentParser()
    p.add_argument('--base')
    p.add_argument('--head')
    p.add_argument('--self-test',action='store_true')
    o=p.parse_args()
    if o.self_test: unittest.main(argv=['read_v1'])
    elif o.base and o.head: print(json.dumps(pair(load(o.base),load(o.head)),sort_keys=True))
    else:p.error('two independently collected arm folders required')
