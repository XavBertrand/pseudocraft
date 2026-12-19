const assert=require('node:assert/strict');
const fs=require('node:fs');
const capture=new Function(fs.readFileSync(__dirname+'/sample.js','utf8'));
const e=(layer)=>({layer,checkVisibility:()=>true,closest:()=>false,contains(x){return x?.layer===layer}});
const header=e('head'),source=e('source'),candidate=e('candidate'),overlay=e('overlay');
const bySel={header:[header],source:[source],candidate:[candidate],overlay:[overlay],context:[]};
global.document={documentElement:{clientWidth:100,clientHeight:100},
 querySelectorAll:s=>bySel[s]??[],
 elementFromPoint:(x,y)=>y<20?header:x<50?source:y<70?overlay:candidate};
global.visualViewport={width:100,height:100,offsetLeft:0,offsetTop:0,scale:1};
global.window={visualViewport};
Object.assign(global,{innerWidth:100,innerHeight:100,outerWidth:106,outerHeight:122,screen:{width:120,height:130,availWidth:120,availHeight:110},devicePixelRatio:1.5});
const spec={step:4,context:'context',roles:{technical_header:'header',source_content:'source',candidate_content:'candidate',overlay:'overlay'}};
const a=capture(spec);
assert.equal(a.visible_area_css_px2.technical_header,2000);
assert.equal(Object.values(a.visible_area_css_px2).reduce((x,y)=>x+y),10000);
assert.equal(a.visible_area_css_px2.source_content+a.visible_area_css_px2.candidate_content+a.visible_area_css_px2.overlay,8000);
assert.equal(a.estimator.ambiguous_source_candidate_samples,0);
const b=capture({...spec,step:1});
assert.deepEqual([b.visible_area_css_px2.source_content,b.visible_area_css_px2.overlay,b.visible_area_css_px2.candidate_content],[4000,2500,1500]);
assert.deepEqual(b.geometry.viewport_client_css,[100,100]);
assert.deepEqual(b.geometry.window_outer_css,[106,122]);
assert.deepEqual(b.geometry.screen_js_logical_css,[120,130]);
bySel.candidate = [source];
assert(capture(spec).estimator.ambiguous_source_candidate_samples>0);
console.log('5 grid/occlusion/geometry contract assertions pass (headless virtual DOM, not WebView2)');
