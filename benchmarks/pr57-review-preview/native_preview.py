"""Native UI-1 preview-only run. Receives no truth, does not publish or mutate review choices."""
import hashlib
import json

def read_preview(browser, native, exe, fixture, trace, work, evidence):
    from native_review_actions import goto_review
    goto_review(browser,native,exe,fixture,trace,'UI-1')
    expected=(fixture/'texts'/'UI-1.txt').read_bytes()
    state=browser.wait_for("""
      const direct=document.querySelector('button.review-preview-action');
      const preview=[...document.querySelectorAll('button')].find(x=>x.textContent.trim()==='Aperçu avant export');
      const original=document.querySelector('pre[aria-label="Texte original du document"]');
      const pending=[...document.querySelectorAll('[data-export-state=pending]')].length;
      return direct && preview && original && pending ? {
        direct_disabled:direct.disabled, preview_disabled:preview.disabled,
        original:original.textContent,pending_DOM_groups:pending } : null;
    ""","native unresolved source and public controls")
    if state.pop('original').encode('utf-8') != expected or not state['direct_disabled']:
        raise RuntimeError('Pinned source not rendered exactly or unsafe direct TXT affordance')
    browser.screenshot(evidence/'unresolved-before-preview.png')
    if not state['preview_disabled']:
        browser.button('Aperçu avant export')
        outcome=browser.wait_for("""
           const preview=document.querySelector('pre[aria-label="Texte pseudonymisé"]');
           const approval=document.querySelector('form#review-export');
           const err=[...document.querySelectorAll('.review-footer [role=alert]')].filter(e=>e.getClientRects().length);
           if (preview && approval) return {state:'preview',text:preview.textContent,
               preview_level_publication_affordance:!!document.querySelector('[form="review-export"]:not([disabled])')};
           if (err.length) return {state:'explicit_ui_rejection'};
           return null;
        ""","settled native unresolved preview or visible rejection")
        if outcome['state']=='preview':
            data=outcome.pop('text').encode('utf-8')
            if not data:
                raise RuntimeError('Empty preview is not an export proof')
            (work/'preview-private.txt').write_bytes(data)
            outcome['preview_sha256']=hashlib.sha256(data).hexdigest()
            browser.screenshot(evidence/'native-provisional-preview.png')
    else:
        outcome={'state':'preview_affordance_disabled'}
    result={
       'scope':'native_unresolved_preview_only','input_sha256':hashlib.sha256(expected).hexdigest(),
       'before':state,'outcome':outcome,'publication_attempted':False,
       'disk_export_proven':False,'backend_guard_rejection_proven':False,
       'owner_partition_proven':False,'restoration_proven':False,
    }
    (evidence/'native-preview.json').write_text(json.dumps(result,indent=2)+'\n',encoding='utf-8')
    return result
