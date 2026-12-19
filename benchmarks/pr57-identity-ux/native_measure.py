"""WebView2 stimulus/evidence helpers. No fixture truth or product state writes."""
from contextlib import contextmanager
import hashlib
import json
from pathlib import Path
import time

# Count tokens intersecting the same visible viewport and all scroll/clip ancestors.
# Each blockquote is a stable snippet; ids are byte intervals, not label/identity truth.
VISIBLE = r"""
const selector = arguments[0];
function clip(r, a, ax, ay) {
  return [ax ? Math.max(r[0], a.left) : r[0], ay ? Math.max(r[1], a.top) : r[1],
          ax ? Math.min(r[2], a.right) : r[2], ay ? Math.min(r[3], a.bottom) : r[3]];
}
const out=[];
for (const el of document.querySelectorAll(selector)) {
  const block = el.getBoundingClientRect();
  if (!el.checkVisibility({opacityProperty:true,visibilityProperty:true}) ||
      !block.width || !block.height) continue;
  let visible=[0,0,window.innerWidth,window.innerHeight];
  for (let p=el; p; p=p.parentElement) {
    const s=getComputedStyle(p), b=p.getBoundingClientRect();
    const scrollInset = {left:b.left+p.clientLeft,top:b.top+p.clientTop,
      right:b.left+p.clientLeft+p.clientWidth,bottom:b.top+p.clientTop+p.clientHeight};
    visible=clip(visible,scrollInset,s.overflowX !== 'visible',s.overflowY !== 'visible');
  }
  const walker=document.createTreeWalker(el,NodeFilter.SHOW_TEXT);
  let n, i=0, ids=[];
  while ((n=walker.nextNode())) {
    const shown=n.parentElement.checkVisibility({opacityProperty:true,visibilityProperty:true});
    for (const word of n.data.matchAll(/\S+/gu)) {
      const r=document.createRange();
      r.setStart(n,word.index); r.setEnd(n,word.index+word[0].length);
      if (shown && Array.from(r.getClientRects()).some(b=>{
        const x=(b.left+b.right)/2, y=(b.top+b.bottom)/2;
        return b.width && b.height && x>=visible[0] && y>=visible[1] &&
          x<visible[2] && y<visible[3] && el.contains(document.elementFromPoint(x,y));
      })) ids.push(i);
      i++;
    }
  }
  out.push({snippet_id:el.getAttribute('data-group-context'),total_words:i,visible_token_indices:ids});
}
return out;
"""

class NativeEvidence:
    def __init__(self, mode, run_id):
        if mode not in ('U0','U1','U2') or not run_id:
            raise ValueError('Invalid native arm')
        self.mode, self.run_id = mode, run_id
        self.t0 = time.perf_counter_ns()
        self.events = []
        self._gesture = 0

    def event(self, kind, **properties):
        self.events.append(dict(seq=len(self.events)+1, run_id=self.run_id,mode=self.mode,
                                ts_monotonic_ms=(time.perf_counter_ns()-self.t0)/1e6,
                                kind=kind,**properties))

    def action(self, fn, *, input, action, target_kind, semantic=None):
        # The callable must represent one single native physical gesture;
        # use separate calls for key, paste, click, and explicit scroll.
        self._gesture += 1
        g = self._gesture
        self.event('physical',input=input,action=action,gesture_id=g,target_kind=target_kind)
        rv=fn()
        if semantic:
            self.event('semantic',gesture_id=g,**semantic)
        return rv

    def sample(self, driver, selector='[data-group-context]'):
        for row in driver.script(VISIBLE,selector):
            if row['snippet_id'] is None:
                raise ValueError('Visible snippets must have a stable ID')
            self.event('impression',**row)

    def proof(self, stage, result, **properties):
        if type(result) is not bool:
            raise ValueError('Proof is an observed assertion')
        self.event('proof',stage=stage,result=result,**properties)
        if not result:
            raise RuntimeError('Native proof failed: ' + stage)

    def timing(self, stage, duration_ms):
        # Supply actual backend timings for Rust stages; do not time the IPC
        # round trip and publish it as Rust compute duration.
        self.event('timing',stage=stage,duration_ms=duration_ms)

    def write(self, folder, **manifest):
        folder=Path(folder)
        folder.mkdir(parents=True,exist_ok=False)
        data = b''.join((json.dumps(e,ensure_ascii=False,allow_nan=False)+'\n').encode()
                        for e in self.events)
        if manifest.get('native') != 'windows-webview2':
            raise ValueError('Refusing to seal evidence not observed in Windows WebView2')
        (folder/'events.jsonl').write_bytes(data)
        (folder/'manifest.json').write_text(json.dumps({
            **manifest,'mode':self.mode,'run_id':self.run_id,
            'events_sha256':hashlib.sha256(data).hexdigest(),
        },ensure_ascii=False,allow_nan=False)+'\n',encoding='utf-8')
