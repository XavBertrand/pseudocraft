/* Edgedriver execute/sync. Hit-tested area estimator; never records source text. */
const cfg=arguments[0];
const dd=document.documentElement;
if (window.visualViewport && (visualViewport.scale!==1 || visualViewport.offsetLeft!==0 || visualViewport.offsetTop!==0))
  throw new Error("Nonstandard visual viewport: do not compare its CSS area");
const view=[dd.clientWidth,dd.clientHeight];
const selectors=cfg.roles;
const roots=Object.fromEntries(Object.entries(selectors).map(([k,s])=>[k,[...document.querySelectorAll(s)]]));
const missing=Object.entries(roots).filter(([k,v])=>!v.length).map(([k])=>k);
const order=['overlay','technical_header','technical_footer','sidebar','candidate_content','source_content'];
if (Object.keys(roots).some(k=>!order.includes(k))) throw new Error('Unclassified layout role');
const raw=Object.fromEntries([...order,'other'].map(x=>[x,0]));
const counts={...raw}; let ambiguous=0;
function actuallyHit(e) {
  return e?.checkVisibility({opacityProperty:true,visibilityProperty:true}) &&
    !e.closest('[inert]');
}
function classify(e) {
  if (!actuallyHit(e)) return 'other';
  const claims=order.filter(k=>roots[k]?.some(r=>r===e||r.contains(e)));
  if (claims.includes('source_content')&&claims.includes('candidate_content')) ambiguous++;
  return claims[0]??'other';
}
const step=cfg.step||4;
if (!Number.isInteger(step)||step<1||step>16) throw new Error('Invalid area sampling grid');
for(let y=0;y<view[1];y+=step) for(let x=0;x<view[0];x+=step) {
  const dx=Math.min(step,view[0]-x),dy=Math.min(step,view[1]-y);
  const c=classify(document.elementFromPoint(x+dx/2,y+dy/2));
  raw[c]+=dx*dy; counts[c]++;
}
const samples=Object.values(counts).reduce((a,b)=>a+b,0);
const names=[...document.querySelectorAll(cfg.context||'[data-group-context]')];
const opaque=cfg.overlay ? [...document.querySelectorAll(cfg.overlay)] : [];
function exposures(el) {
  const id=el.getAttribute('data-group-context');
  if (!id) throw new Error('Missing stable occurrence context ID');
  const w=document.createTreeWalker(el,NodeFilter.SHOW_TEXT); let n,j=0;
  const seen=[];
  while ((n=w.nextNode())) for (const m of n.data.matchAll(/\S+/gu)) {
    const ix=j++; if (!actuallyHit(n.parentElement)) continue;
    const r=document.createRange(); r.setStart(n,m.index);r.setEnd(n,m.index+m[0].length);
    // Require center and all four inner corners of one CSS range fragment
    // exposed; covers clipping and fixed/modal overlaps better than bbox ratio.
    if ([...r.getClientRects()].some(b=>b.width>1&&b.height>1&&
      [[.5,.5],[.15,.22],[.85,.22],[.15,.78],[.85,.78]].every(([fx,fy])=>{
        const x=b.left+b.width*fx,y=b.top+b.height*fy;
        if (!(x>=0&&y>=0&&x<view[0]&&y<view[1])) return false;
        const h=document.elementFromPoint(x,y);
        return (h===el||el.contains(h))&&actuallyHit(h)&&!opaque.some(o=>o.contains(h));
      }))) seen.push(ix);
  }
  return {id,total_tokens:j,visible_tokens:seen};
}
const scrolls={};
for(const [id,sel] of Object.entries(cfg.scrolls||{})) {
  const e=sel==='document' ? document.scrollingElement : document.querySelector(sel);
  if(e) scrolls[id]={top:e.scrollTop,left:e.scrollLeft,max_top:Math.max(0,e.scrollHeight-e.clientHeight),height:e.clientHeight,width:e.clientWidth};
}
return {estimator:{kind:'weighted viewport center hit grid',step_css_px:step,samples,ambiguous_source_candidate_samples:ambiguous,
  role_matches:Object.fromEntries(Object.entries(roots).map(([k,v])=>[k,v.length])),missing},
  geometry:{viewport_client_css:view,window_inner_css:[innerWidth,innerHeight],window_outer_css:[outerWidth,outerHeight],
    screen_js_logical_css:[screen.width,screen.height],screen_avail_js_css:[screen.availWidth,screen.availHeight],
    device_pixel_ratio:devicePixelRatio,visual_viewport_css:visualViewport&&[visualViewport.width,visualViewport.height]},
  visible_area_css_px2:raw, contexts:names.map(exposures), scrolls};
