"""Real UI-1 import and fail-closed/group visibility smoke; not a paired benchmark."""
import hashlib
from pathlib import Path
from native_review_actions import goto_review, group_click

def check_startup(browser, native, exe, fixture, trace, work, evidence, *, open_group=True):
    goto_review(browser,native,exe,fixture,trace,'UI-1')
    state = browser.wait_for("""
      const btn=[...document.querySelectorAll('button')]
        .find(n=>n.textContent.trim()==='Aperçu avant export');
      const map=document.querySelector('.identity-map');
      const direct=document.querySelector('button.review-preview-action');
      if(!btn || !direct || !map || !map.querySelector('[data-export-state=pending]')) return null;
      if(arguments[0] !== 'U0' && !document.querySelector('[data-identity-group]')) return null;
      const group=document.querySelector('[data-identity-group]');
      return {preview_disabled:btn.disabled, direct_export_disabled:direct.disabled, pending:true,
        group_id:group?.getAttribute('data-identity-group') || null,
        experimental:!!document.querySelector('[data-grouped-review]')};
    """, "real UI-1 with pending identities and export gate",trace.mode)
    if not state['direct_export_disabled']:
        raise RuntimeError('UI-1 unresolved review does not block direct export')
    if trace.mode == 'U0':
        if state['experimental'] or state['group_id'] is not None:
            raise RuntimeError('Experimental grouped view visible in U0')
    else:
        if not state['experimental'] or state['group_id'] is None:
            raise RuntimeError('Expected opt-in grouped view or group card missing')
        if state['group_id'] is not None and open_group:
            group_click(browser,trace,state['group_id'],'data-group-toggle','open_group')
    expected=((fixture/'texts'/'UI-1.txt').read_bytes())
    # This proves the created UI checkpoint and the unresolved-UI gate only.
    # Do not claim final disposition nor the bytes of a nonexistent export.
    return dict(mode=trace.mode,stage='unresolved_ui1_import_native',
                input_sha256=hashlib.sha256(expected).hexdigest(),
                preview_disabled=state['preview_disabled'],
                direct_export_disabled=state['direct_export_disabled'],
                pending=state['pending'],grouped_view=state['experimental'],
                group_rendered=state['group_id'] is not None)
