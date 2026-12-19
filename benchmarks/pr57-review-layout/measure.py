"""Isolated optional WebView2 layout helper; no dependency on paired scorer."""
from pathlib import Path
import math
import struct
import time

SAMPLE = Path(__file__).with_name('sample.js').read_text(encoding='utf-8')
SOURCE = "pre[aria-label='Texte original du document']"
ROLES = {
    # Audit selector counts on each run; technical headers can legitimately
    # occupy viewport area even if a separate site toolbar does not.
    'source_content': SOURCE,
    'candidate_content': '[data-group-context-scroll]',
    'sidebar': '.sidebar',
    'technical_header': '.review-header, .review-meta, .review-action-bar, .identity-map-tools, .document-panel > h1',
    'technical_footer': '.review-footer',
    'overlay': '[role=dialog][aria-modal=true]',
}
DECLARED = {'full_hd': (1920,1080), 'wxga': (1366,768), 'runner_default': None}

def png_dimensions(path):
    head = Path(path).read_bytes()[:24]
    if len(head)!=24 or head[:8]!=b'\x89PNG\r\n\x1a\n' or head[12:16]!=b'IHDR':
        raise ValueError('Not a PNG screenshot')
    return list(struct.unpack('>II',head[16:24]))

def ratio_summary(sample):
    w,h=sample['geometry']['viewport_client_css']
    area=w*h
    groups=sample['visible_area_css_px2']
    if not area or sum(groups.values())!=area:
        raise ValueError('Viewport partition must add up exactly without double count')
    if sample['estimator']['ambiguous_source_candidate_samples']!=0:
        raise ValueError('Source/candidate roles overlap semantically')
    mandatory={'source_content','candidate_content'}
    if mandatory.intersection(sample['estimator']['missing']):
        raise ValueError('One measured content panel is missing')
    return {k:v/area for k,v in groups.items()}

def sample(driver, group_id=None, step=4):
    cfg={'roles':dict(ROLES),'step':step,'overlay':ROLES['overlay'],
         'scrolls':{'window':'document','source':SOURCE,'candidate':'[data-group-context-scroll]'}}
    # Never include unrelated cards in the same context-position union.
    if group_id is not None:
        gid=str(group_id)
        if not gid.isdecimal() or not gid.isascii():raise ValueError('Unsafe group ID')
        prefix=f'[data-identity-group="{gid}"] '
        cfg['context']=prefix+'[data-group-context]'
        cfg['scrolls']['candidate']=prefix+'[data-group-context-scroll]'
        cfg['roles']['candidate_content']=cfg['scrolls']['candidate']
    x=driver.script(SAMPLE,cfg)
    x['visible_fraction_of_viewport']=ratio_summary(x)
    return x

def verify_geometry(snapshot, screenshot, case, *, physical_display_px=None, display_probe=None, requested_space='client_css'):
    if case not in DECLARED: raise ValueError('Unknown planned size')
    if requested_space not in ('client_css','physical_display_px'): raise ValueError('Wrong coordinate space')
    c=snapshot['geometry']
    sw=png_dimensions(screenshot)
    target=DECLARED[case]
    probe_ok=physical_display_px and display_probe in ('EnumDisplaySettingsW-current-monitor','QueryDisplayConfig-current-monitor')
    v=c['viewport_client_css']
    measured=physical_display_px if requested_space=='physical_display_px' and probe_ok else v if requested_space=='client_css' else None
    status='runner_default_observed' if target is None else 'target_verified' if measured and tuple(measured)==target else 'target_not_verified'
    return {'size_case':case,'requested':target,'requested_space':requested_space,'attainment':status,
            'viewport_client_css':v,'window_inner_css':c['window_inner_css'],'window_outer_css':c['window_outer_css'],
            'dpr':c['device_pixel_ratio'],'screen_js_logical_css':c['screen_js_logical_css'],
            'png_bitmap_px':sw,'physical_display_px':physical_display_px if probe_ok else None,
            'physical_probe':display_probe if probe_ok else None}

def request_window(driver, case):
    # WebDriver sets OS window bounds, never a proof of client size or physical
    # display resolution. Call verify_geometry even if the request succeeds.
    v=DECLARED[case]
    if v is None:return {'attempted':False}
    try:
        actual=driver.cmd(driver.session+'/window/rect',{'width':v[0],'height':v[1]})
    except Exception as e:
        return {'attempted':True,'success':False,'error_kind':type(e).__name__}
    return {'attempted':True,'success':True,'window_rect_css':actual}

def measure_wheel(driver,native,group_id,dy,before):
    if not isinstance(dy,int) or dy==0:raise ValueError('Finite discrete requested wheel impulse required')
    if not str(group_id).isascii() or not str(group_id).isdecimal():raise ValueError('Unsafe group ID')
    path=f'//*[@data-identity-group="{group_id}"]//*[@data-group-context-scroll]'
    eid=driver.locate(path)
    driver.cmd(driver.session+'/actions',{'actions':[{'type':'wheel','id':'layout-wheel',
        'actions':[{'type':'scroll','origin':{native.W3C_ELEMENT_FIELD:eid},'x':0,'y':0,
                    'deltaX':0,'deltaY':dy,'duration':120}]}]})
    # Two equal consecutive layout samples after paint. Fail on instability;
    # do not substitute the requested delta for movement.
    last=None
    for _ in range(12):
        after=sample(driver,group_id,step=12)
        sc=after['scrolls']
        if last==sc:break
        last=sc
        time.sleep(.075)
    else: raise RuntimeError('Scroll did not settle')
    if set(before['scrolls'])!=set(sc):raise ValueError('Tracked container changed during wheel')
    return {'action':'wheel','requested_y_css_px':dy,'effective_by_region_css_px':
        {k:sc[k]['top']-before['scrolls'][k]['top'] for k in sc}},after

def summarize_scroll(events,samples,*,expected_holder_occurrences=90,expected_candidate_contexts=45):
    if not samples:raise ValueError('No viewport samples')
    labels={}; visible={}
    for s in samples:
        for c in s['contexts']:
            k=c['id']; n=c['total_tokens']; v=set(c['visible_tokens'])
            if len(v)!=len(c['visible_tokens']) or not v<=set(range(n)) or k in labels and n!=labels[k]:
                raise ValueError('Unstable context tokenization or index')
            labels[k]=n; visible.setdefault(k,set()).update(v)
    if len(labels)!=expected_candidate_contexts:
        raise ValueError('Observed list does not match pinned actionable group')
    changes={k:[e['effective_by_region_css_px'].get(k,0) for e in events]
             for k in sorted({k for e in events for k in e['effective_by_region_css_px']})}
    frames=[math.copysign(1,e['requested_y_css_px']) for e in events]
    return {'known_holder_occurrences':expected_holder_occurrences,'rendered_candidate_contexts':len(labels),
            'outside_candidate_not_counted_as_read':expected_holder_occurrences-len(labels),
            'physical_wheel_requests':len(events),'direction_reversals':sum(a!=b for a,b in zip(frames,frames[1:])),
            'requested_abs_css_px':sum(abs(e['requested_y_css_px']) for e in events),
            'no_effect_wheels':sum(not any(e['effective_by_region_css_px'].values()) for e in events),
            'effective_scroll_by_region':{k:{'down_css_px':sum(max(0,x) for x in v),'up_css_px':sum(-min(0,x) for x in v),
                                                  'net_css_px':sum(v),'nonzero_impulses':sum(x!=0 for x in v)}
                                          for k,v in changes.items()},
            'distinct_contexts_any_token_exposed':sum(bool(v) for v in visible.values()),
            'distinct_contexts_all_tokens_exposed_over_path':sum(bool(labels[k]) and len(v)==labels[k] for k,v in visible.items()),
            'distinct_contexts_all_tokens_exposed_single_sample':
                len({c['id'] for s in samples for c in s['contexts'] if c['total_tokens'] and len(c['visible_tokens'])==c['total_tokens']}),
            'distinct_tokens_exposed':sum(map(len,visible.values())),
            'interpretation':'visual exposure proxy, not reading or cognitive load directly measured'}

def try_client_viewport(driver, case, group_id=None):
    """Bounded attempt to achieve exact *client CSS viewport*, not monitor mode."""
    wanted=DECLARED[case]
    if wanted is None:return [],sample(driver,group_id)
    receipts=[]
    x=sample(driver,group_id)
    for _ in range(3):
        v=x['geometry']['viewport_client_css']
        if tuple(v)==wanted:return receipts,x
        ow,oh=x['geometry']['window_outer_css']
        rect={'width':max(240,min(3840,ow+wanted[0]-v[0])),
              'height':max(240,min(2160,oh+wanted[1]-v[1]))}
        try:
            actual=driver.cmd(driver.session+'/window/rect',rect)
        except Exception as e:
            receipts.append({'attempted_window_css':rect,'error_kind':type(e).__name__})
            return receipts,x
        receipts.append({'attempted_window_css':rect,'returned_window_rect':actual})
        prev=None
        for _ in range(12):
            x=sample(driver,group_id,step=12);v=x['geometry']['viewport_client_css']
            if prev==v:break
            prev=v
            time.sleep(.075)
        else:
            receipts[-1]['viewport_unstable']=True
            return receipts,x
    return receipts,sample(driver,group_id)
