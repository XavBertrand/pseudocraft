"""One isolated synthetic UI2 scroll traversal from an already-open card."""
from pathlib import Path
import json
import time
from measure import sample,try_client_viewport,verify_geometry,measure_wheel,summarize_scroll
from display import foreground_display

def walk_open_group(driver,native,exe,group_id,case,out,*,expected_candidate_contexts=45,holder_occurrences=90):
    out=Path(out)
    out.mkdir(parents=True,exist_ok=False)
    monotonic=time.perf_counter_ns()
    frames=[]
    def capture(stage,s):
        path=out/(str(len(frames)).zfill(2)+'-'+stage+'.png')
        driver.screenshot(path)
        monitor=foreground_display(native.process_ids(exe))
        common={'physical_display_px':monitor['px'] if monitor else None,
                'display_probe':monitor['probe'] if monitor else None}
        frames.append({'stage':stage,'order':len(frames),'png':path.name,
         'relative_ms':(time.perf_counter_ns()-monotonic)/1e6,
         'client_comparison':verify_geometry(s,path,case,**common),
         'physical_comparison':verify_geometry(s,path,case,requested_space='physical_display_px',**common)})
    window_receipts,now=try_client_viewport(driver,case,group_id)
    if now['scrolls']['candidate']['top']!=0:
        raise RuntimeError('Open candidate list did not start at top')
    active={c['id'] for c in now['contexts']}
    if len(active)!=expected_candidate_contexts or len(now['contexts'])!=len(active):
        raise RuntimeError('Unexpected candidate membership or duplicate context IDs')
    capture('top',now)
    if now['visible_area_css_px2']['candidate_content']==0:
        report={'schema':1,'kind':'native_webview2_layout_only',
                'status':'candidate_offscreen_at_start_scroll_unmeasured',
                'layout':case,'window_resize_attempts':window_receipts,'frames':frames,
                'top_layout':now,'scroll_summary':None}
        (out/'ergonomics.json').write_text(json.dumps(report,indent=2,ensure_ascii=False)+'\n',encoding='utf-8')
        return report
    frames_src=[now]; events=[]
    def step(dy):
        nonlocal now
        e,after=measure_wheel(driver,native,group_id,dy,now)
        if {c['id'] for c in after['contexts']}!=active:
            raise RuntimeError('Measured group membership changed across scroll')
        now=after;frames_src.append(after);events.append(e)
    mid=False
    for _ in range(120):
        r=now['scrolls']['candidate']
        if r['max_top']-r['top']<=1:break
        before=r['top']
        step(240)
        b=now['scrolls']['candidate']
        if not mid and b['top']>=b['max_top']/2:
            mid=True;capture('middle',now)
        if b['top']<=before:
            raise RuntimeError('Native wheel failed to advance the candidate in the presented geometry')
    else: raise RuntimeError('Candidate bottom not reached within fixed budget')
    capture('bottom',now)
    step(240)   # boundary: list should remain still; outer bubbling is recorded
    step(-240)  # one reversal
    capture('reverse',now)
    report={
        'schema':1,'kind':'native_webview2_layout_only','comparative_quality_or_gestures':False,
        'layout':case,'window_resize_attempts':window_receipts,'frames':frames,
        'top_layout':frames_src[0],'bottom_layout':frames_src[-3], 'all_wheel_events':events,
        'scroll_summary':summarize_scroll(events,frames_src,expected_holder_occurrences=holder_occurrences,
                                         expected_candidate_contexts=expected_candidate_contexts)}
    (out/'ergonomics.json').write_text(json.dumps(report,indent=2,ensure_ascii=False)+'\n',encoding='utf-8')
    return report
