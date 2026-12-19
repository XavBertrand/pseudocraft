"""Paired UI-1 first decision: same unambiguous exact-name group, no export."""
import re
from native_review_actions import group_click

def _xp(key):
    if not re.fullmatch(r'[0-9]+:[0-9]+',key):
        raise ValueError('Unsafe mention geometry')
    return "//*[@data-mention-key='"+key+"']"

def inspect_scope(browser, keys):
    return browser.script("""
      return arguments[0].map(k=>{
        const row=[...document.querySelectorAll('[data-mention-key]')].find(x=>x.dataset.mentionKey===k);
        const owner=row?.closest('[data-identity-owner]');
        return owner ? {owner:owner.dataset.identityOwner,active:owner.dataset.exportState==='active'} : null;
      });
    """, keys)

def lucie_first_decision(browser,native,fixture,trace,evidence):
    # Fixed positive setup in public witness UI-1 v2. Use exact bytes, not the
    # evaluator holder table. None of the adversarial same-name rows is touched.
    source=(fixture/'texts'/'UI-1.txt').read_bytes()
    literal='Lucie Fontenelle'.encode('utf-8')
    keys=[f'{m.start()}:{m.end()}' for m in re.finditer(re.escape(literal),source)]
    if len(keys) != 4:
        raise RuntimeError('UI-1 v2 pure-group contract is not present')
    existing=inspect_scope(browser,keys)
    if any(n and n['active'] for n in existing):
        raise RuntimeError('Pure group not wholly undecided at measurement start')
    def click(xpath,action,target):
        trace.action(lambda:browser.click(xpath),input='pointer',action='click',
                     target_kind=target,semantic={'action':action})
    if trace.mode == 'U0':
        # The map folds repeated mentions. Only click real expansion button
        # when hidden; every complete pointer/modified click is counted.
        if not all(browser.optional(_xp(k)) for k in keys):
            click("//button[@aria-label='Lucie Fontenelle : 4 occurrences' and @aria-expanded='false']",
                  'expand_repeated','repeated_occurrences')
        for index,key in enumerate(keys):
            fn=browser.click if index==0 else browser.control_click
            trace.action(lambda fn=fn,key=key:fn(_xp(key)),input='pointer',action='click',
                         target_kind='mention',semantic={'action':'select_occurrence','target_id':key})
        browser.wait_for("""
            const r=document.querySelector('[aria-label="Actions sur les mentions sélectionnées"] [role=status]');
            return r?.textContent.trim().startsWith('4 ');
        """,'four occurrences really selected')
        scope="//*[@aria-label='Actions sur les mentions sélectionnées']"
        click(scope+"//button[normalize-space(.)='Regrouper']", 'group_pick','individual_multi_select')
        click(scope+"//button[normalize-space(.)='Créer le pseudonyme de la destination']",
              'confirm','individual_multi_create')
    else:
        gid=browser.wait_for("""
          const items=[...document.querySelectorAll('[data-identity-group]')]
            .filter(card=>card.querySelector('[data-group-toggle]')?.textContent.trim().startsWith('Lucie Fontenelle'));
          return items.length===1 ? items[0].getAttribute('data-identity-group') : null;
        """,'one pure Lucie proposal')
        prefix="//*[@data-identity-group="+native.literal(gid)+"]"
        opened=browser.script("""
          const c=[...document.querySelectorAll('[data-identity-group]')].find(x=>x.dataset.identityGroup===arguments[0]);
          return c.querySelector('[data-group-toggle]').getAttribute('aria-expanded')==='true';
        """,gid)
        if not opened: group_click(browser,trace,gid,'data-group-toggle','open_group')
        browser.step("waiting for exact review-card alias, " + trace.mode)
        def group_state():
            return browser.script("""
              const item=[...document.querySelectorAll('[data-identity-group]')]
                .find(x=>x.dataset.identityGroup===arguments[0]);
              if(!item) return {present:false};
              const toggle=item.querySelector('[data-group-toggle]');
              const checked=[...item.querySelectorAll('[data-group-member]:checked')]
                .map(e=>e.getAttribute('data-group-member'));
              const confirm=item.querySelector('[data-group-confirm]');
              const retry=item.querySelector('[data-group-preview]');
              return {present:true, expanded:toggle?.getAttribute('aria-expanded')==='true',
                checked, context_count:item.querySelectorAll('[data-group-context]').length,
                alert:!!item.querySelector('[role=alert]'),
                error_code:item.querySelector('[data-group-error]')?.getAttribute('data-group-error') || null,
                alias_present:!!item.querySelector('[data-group-alias]'),
                confirm_present:!!confirm, confirm_enabled:!!confirm && !confirm.disabled,
                preview_present:!!retry, preview_enabled:!!retry && !retry.disabled};
            """,gid)
        try:
            actual=browser.wait_for("""
              const item=[...document.querySelectorAll('[data-identity-group]')]
                .find(x=>x.dataset.identityGroup===arguments[0]);
              const checked=[...item.querySelectorAll('[data-group-member]:checked')].map(e=>e.getAttribute('data-group-member'));
              return item.querySelector('[data-group-confirm]:not(:disabled)') ? checked : null;
            """,'group alias preview and exact selected membership',gid)
        except Exception:
            state=group_state()
            (evidence/(trace.mode+'-card-state.json')).write_text(
                __import__('json').dumps(state)+'\\n',encoding='utf-8')
            browser.screenshot(evidence/(trace.mode+'-card-before-confirm-UI1.png'))
            raise
        if set(actual)!=set(keys) or len(actual)!=len(keys):
            raise RuntimeError('U1/U2 would select a different cohort; refuse cross-arm comparison')
        trace.sample(browser)
        browser.screenshot(evidence/(trace.mode+'-card-before-confirm-UI1.png'))
        click(prefix+"//*[@data-group-confirm]",'confirm','group_create')
    # The successful same-owner map folds exact duplicates again. Expand
    # once for verifier-only readout; this is not an approval gesture.
    proof_start=len(trace.events)
    browser.wait_for("return [...document.querySelectorAll('[data-mention-key]')].find(x=>x.dataset.mentionKey===arguments[0])?.closest('[data-identity-owner]')?.dataset.exportState==='active';",
                     'prepared active first occurrence', keys[0])
    if not all(browser.optional(_xp(k)) for k in keys):
        xpath="//button[@aria-label='Lucie Fontenelle : 4 occurrences' and @aria-expanded='false']"
        trace.action(lambda:browser.click(xpath),input='pointer',action='click',
                     target_kind='verification_only_fold',semantic={'action':'verify_expanded_scope'})
    verification_actions=sum(e['kind']=='physical' for e in trace.events[proof_start:])
    owners=browser.wait_for("""
      const rows=arguments[0].map(k=>[...document.querySelectorAll('[data-mention-key]')]
        .find(n=>n.dataset.mentionKey===k)?.closest('[data-identity-owner]'));
      return rows.every(n=>n?.dataset.exportState==='active') ? rows.map(n=>n.dataset.identityOwner) : null;
    """,'prepared active protection on the four independent ranges',keys)
    if not owners[0] or len(set(owners))!=1:
        raise RuntimeError('Expected one exact owner across pure Lucie subset')
    safety=browser.wait_for("""
      const direct=document.querySelector('button.review-preview-action');
      const preview=[...document.querySelectorAll('button')]
        .find(n=>n.textContent.trim()==='Aperçu avant export');
      const map=document.querySelector('.identity-map');
      return direct?.disabled && !document.querySelector('form#review-export')
          && map?.querySelector('[data-export-state=pending]')
          && {direct_export_disabled:true,preview_enabled:!!preview && !preview.disabled};
    """,'other pending identities remain and direct export is disabled')
    return {'scope':'first_decision_subset','selected_protected':4,
            'same_owner':True,'remaining_review_blocks_direct_export':safety['direct_export_disabled'],
            'preview_enabled':safety['preview_enabled'],
            'exported':False,'full_comparability':False,'verification_actions':verification_actions}
