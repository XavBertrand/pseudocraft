"""Offline byte scoring; receives scorer key only after browser evidence is written."""
import hashlib
import json
from pathlib import Path
import re
import sys
import unicodedata

def sh(b):return hashlib.sha256(b).hexdigest()

def canonical(t):
    return re.sub(r'\s+',' ',unicodedata.normalize("NFC",t).casefold()).strip()

def score(source, preview, annotations):
    orig=source.decode("utf-8",errors="strict")
    rendered=preview.decode("utf-8",errors="strict")
    records=[]
    for a in annotations:
        s,e=a["start"],a["end"]
        v=source[s:e].decode('utf-8',errors='strict')
        if not (0<=s<e<=len(source)) or a["text"]!=v or a["decision"] not in ('protect','preserve','unresolved'):
            raise ValueError('Invalid displayed witness reference')
        records.append((s,e,a["decision"],a["kind"],v))
    # Approximation: normalized exact substring check. Retained pieces of a
    # value or semantic leakage require actual producing replacement ranges.
    normalized=canonical(rendered)
    misses=[{'span':[s,e],'kind':k,'decision':d} for s,e,d,k,v in records
            if d in ('protect','unresolved') and canonical(v) in normalized]
    preserve=sorted((s,e,k,v.encode()) for s,e,d,k,v in records if d=='preserve')
    # Preserve subjects through their exact independent source anchors, not
    # any copy of an equal number found elsewhere in the preview.
    mask=[(s,e) for s,e,d,*_ in records if d!='preserve']
    preserves=[]; offset=0
    for s,e,k,b in preserve:
        if any(s<t and x<e for x,t in mask): raise ValueError('Mixed or conflicting reference cannot be preserved')
        a=max([0]+[t for x,t in mask if t<=s])
        z=min([len(source)]+[x for x,t in mask if x>=e])
        # Do not silently include invalid UTF-8 fragments at an arbitrary radius.
        anchor=source[a:z].decode("utf-8",errors="strict").encode()
        found=preview.find(anchor)
        unique=found>=0 and preview.find(anchor,found+1)<0
        monotonic=found>=offset
        healthy=unique and monotonic
        if healthy: offset=found
        preserves.append({'span':[s,e],'kind':k,'anchor_bytes':len(anchor),'exact_unique_context':healthy})
    return {'source_sha256':sh(source),'preview_sha256':sh(preview),'preview_bytes':len(preview),
            'obligations_checked':sum(d in ('protect','unresolved') for _,_,d,_,_ in records),
            'preservation_anchors':preserves,'normalized_sensitive_literals_visible':misses,
            'exact_literal_and_anchor_diagnostic_pass':not misses and all(x['exact_unique_context'] for x in preserves),
            'holder_partition_proven':False,'authoritative_replacement_coverage_proven':False,
            'authorizes_publication':False,
            'limits':'No Rust producing ranges; absence of a full literal is not proof of complete range/holder or semantic privacy.'}

def main():
    source,preview,key,out=map(Path,sys.argv[1:])
    package=json.loads(key.read_text(encoding="utf-8"))
    match=[r for r in package['documents'] if r.get('id',r.get('document'))=='UI-1']
    if len(match)!=1: raise ValueError('Expected exact UI-1 scorer record')
    result=score(source.read_bytes(),preview.read_bytes(),match[0]['annotations'])
    out.write_text(json.dumps(result,ensure_ascii=False,indent=2)+'\n',encoding='utf-8')

if __name__=='__main__':main()
