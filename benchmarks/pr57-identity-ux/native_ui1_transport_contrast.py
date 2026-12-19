"""Opt-in UI-1 v2 synthetic contrast; requires real WebView2 driver and trace.

No production data, scorer key, export, or persistence manipulation.
Leaves all original decisions unresolved after an explicit Undo.
"""
import re

NAME = "Élise Merlac".encode("utf-8")
MARKERS = {
    "greffe": ("consigne les entrées", "Le registre est paraphé", "confirme la date du dépôt"),
    "transport": ("réceptionne les enveloppes", "Le manifeste porte le paraphe", "demande une copie du manifeste"),
}

def exact_scope(source):
    rows = {kind: {} for kind in MARKERS}
    others = []
    pos = 0
    for line in source.splitlines(keepends=True):
        for m in re.finditer(re.escape(NAME), line):
            span = f"{pos+m.start()}:{pos+m.end()}"
            cues = [(k, c) for k, cs in MARKERS.items() for c in cs if c.encode() in line]
            if not cues:
                others.append(span)
                continue
            if len(cues) != 1: raise ValueError("Nonunique UI-1 context")
            kind, cue = cues[0]
            if cue in rows[kind]: raise ValueError("Duplicated UI-1 context")
            rows[kind][cue] = span
        pos += len(line)
    if any(set(rows[k]) != set(cs) for k, cs in MARKERS.items()) or len(others) != 1:
        raise ValueError("Wrong pinned UI-1 v2: need 3+3 exact mentions and one category-scope guard")
    return rows, others[0]

def exercise(browser, native, trace, source):
    scope, excluded_label = exact_scope(source)
    greffe = set(scope["greffe"].values())
    transport = set(scope["transport"].values())
    all_subjects = greffe | transport
    def click(xpath, action, target, key=None):
        trace.action(lambda: browser.click(xpath), input="pointer", action="click",
                     target_kind=target, semantic={"action":action,"target_id":key})
    def direct_gate():
        state=browser.script(r"""
          const find=label=>[...document.querySelectorAll('button')]
            .find(b=>b.textContent.trim()===label && b.getClientRects().length);
          const direct=find('Exporter le TXT'), preview=find('Aperçu avant export');
          return {direct_disabled:direct?.disabled===true,
                  preview_disabled:preview ? preview.disabled : null};
        """)
        if not state["direct_disabled"]:
            raise RuntimeError("The direct TXT action must be disabled while review is pending")
        return state
    gate_before=direct_gate()
    gid = browser.wait_for("""
      const matches=[...document.querySelectorAll('[data-identity-group]')]
        .filter(c=>c.querySelector('[data-group-toggle]')?.textContent.trim().startsWith('Élise Merlac'));
      return matches.length===1 ? matches[0].dataset.identityGroup : null;
    ""","one exact legacy Élise proposal")
    prefix = "//*[@data-identity-group="+native.literal(gid)+"]"
    click(prefix+"//*[@data-group-toggle and @aria-expanded='false']", "open_group", "transport_group", gid)
    observed=browser.script("""
      const [gid]=arguments;
      const card=[...document.querySelectorAll('[data-identity-group]')].find(x=>x.dataset.identityGroup===gid);
      return [...card.querySelectorAll('[data-group-member]')].map(e=>{
        const context=e.closest('li').querySelector('[data-group-context]');
        return [e.dataset.groupMember,context.textContent,e.checked,e.disabled];
      });
    """,gid)
    found={k:(ctx,checked,disabled) for k,ctx,checked,disabled in observed}
    if set(found)!=all_subjects or excluded_label in found:
        raise RuntimeError("Group does not cover exactly six permitted spans")
    for kind, members in scope.items():
        for cue,key in members.items():
            body,checked,disabled=found[key]
            if cue not in body or not checked or disabled:
                raise RuntimeError("Evidence missing or not actionable; never force a veto")
    # Read each distinct context in physical viewport. Advance with a native
    # wheel only when required; do not substitute DOM scroll or hidden text.
    cue_indices = browser.script(r"""
      const result={};
      for (const [cue,key] of arguments[0]) {
        const el=[...document.querySelectorAll('[data-group-context]')].find(x=>x.dataset.groupContext===key);
        if (!el) return null;
        const walk=document.createTreeWalker(el,NodeFilter.SHOW_TEXT);
        let node, words=[];
        while ((node=walk.nextNode())) words.push(...(node.data.match(/\S+/gu)||[]));
        const normalized=s=>s.toLowerCase().replace(/^[«(]+|[;:,.!»)]+$/gu,'');
        const find=cue.split(/\s+/u).map(normalized);
        const offsets=words.map((_,i)=>i).filter(i=>find.every((w,j)=>words[i+j]!==undefined && normalized(words[i+j])===w));
        if (offsets.length!==1) return null;
        result[key]=find.map((_,j)=>offsets[0]+j);
      }
      return result;
    """, [[cue,key] for members in scope.values() for cue,key in members.items()])
    if not cue_indices or set(cue_indices)!=all_subjects:
        raise RuntimeError("Not all six contrasting textual cues are individually locatable")
    inspected=set()
    for _ in range(10):
        trace.sample(browser)
        inspected |= {e["snippet_id"] for e in trace.events if e["kind"]=="impression"
                      and e.get("snippet_id") in cue_indices
                      and set(cue_indices[e["snippet_id"]])<=set(e.get("visible_token_indices") or [])}
        if inspected==all_subjects: break
        xpath=prefix+"//*[@data-group-context-scroll]"
        element=browser.locate(xpath)
        def wheel():
            return browser.cmd(browser.session+"/actions",{"actions":[{
                "type":"wheel","id":"transport-scroll","actions":[{
                    "type":"scroll","origin":{native.W3C_ELEMENT_FIELD:element},
                    "x":0,"y":0,"deltaX":0,"deltaY":240,"duration":120}]}]})
        trace.action(wheel,input="pointer",action="scroll",target_kind="context_panel",
                     semantic={"action":"read_more_context","target_id":gid})
    else:
        raise RuntimeError("Could not inspect all six distinct context snippets")
    for key in sorted(transport,key=lambda k:int(k.split(":")[0])):
        click(prefix+"//*[@data-group-member="+native.literal(key)+"]","remove_member","group_checkbox",key)
    def checked():
        return set(browser.script("""
          const card=[...document.querySelectorAll('[data-identity-group]')].find(x=>x.dataset.identityGroup===arguments[0]);
          return [...card.querySelectorAll('[data-group-member]:checked')].map(x=>x.dataset.groupMember);
        """,gid))
    if checked()!=greffe:
        raise RuntimeError("Scoped checkboxes do not leave exactly the unrelated greffe subset")
    detached=prefix+"//*[@data-group-detached]"
    click(detached,"preview_detached","transport_split",gid)
    browser.locate(detached+"[starts-with(normalize-space(.),'Confirmer une autre identité')]")
    gate_after_preview=direct_gate()
    if checked()!=greffe:
        raise RuntimeError("Detached preview changed the selected scopes")
    click(detached+"[starts-with(normalize-space(.),'Confirmer une autre identité')]",
          "confirm_detached","transport_split",gid)
    def owner_state(browser,keys):
        return browser.script("""
          return arguments[0].map(k=>{
            const e=[...document.querySelectorAll('[data-mention-key]')].find(n=>n.dataset.mentionKey===k);
            const c=e?.closest('[data-identity-owner]');
            return c && {owner:c.dataset.identityOwner,state:c.dataset.exportState};
          });
        """,list(keys))
    def await_state(keys,state):
        browser.wait_for("""
          const [k,state]=arguments;
          const e=[...document.querySelectorAll('[data-mention-key]')].find(n=>n.dataset.mentionKey===k);
          return e?.closest('[data-identity-owner]')?.dataset.exportState===state;
        ""","visible review state after action",next(iter(keys)),state)
    await_state(sorted(transport),"active")
    proof_actions=0
    if any(not x for x in owner_state(browser,sorted(transport))):
        click("//button[@aria-label='Élise Merlac : 3 occurrences' and @aria-expanded='false']",
              "proof_only_expand","validation_outside_user_cost")
        proof_actions+=1
    t=owner_state(browser,sorted(transport))
    g=owner_state(browser,sorted(greffe))
    if (any(not x or x["state"]!="active" or not x["owner"] for x in t)
        or len({x["owner"] for x in t})!=1
        or any(not x or x["state"]!="pending" for x in g)):
        raise RuntimeError("Transport scope / independent greffe protection did not survive")
    click("//*[@data-group-undo]","undo","restore_review",gid)
    await_state(sorted(transport),"pending")
    final=owner_state(browser,sorted(all_subjects))
    if any(not x or x["state"]!="pending" for x in final):
        raise RuntimeError("Undo did not restore all six pending decisions")
    gate_after_undo=direct_gate()
    visible={}
    for e in trace.events:
        if e["kind"]=="impression" and e["snippet_id"] in all_subjects:
            visible.setdefault(e["snippet_id"],set()).update(e.get("visible_token_indices") or [])
    return {"scenario":"native_ui1_transport_contrast_only","transport":3,
            "greffe_preserved_pending":3,"undo_restored_pending":6,
            "exported":False,"proof_only_actions":proof_actions,
            "ui_gate":{"before":gate_before,"after_preview":gate_after_preview,"after_undo":gate_after_undo},
            "distinct_contexts_visible":sum(bool(v) for v in visible.values()),
            "distinct_context_cues_visible":len(inspected),
            "distinct_visible_words":sum(map(len,visible.values()))}
