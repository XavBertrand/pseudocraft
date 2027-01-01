"""One real Windows product journey, restricted to the pinned fictional ACC-01."""
from __future__ import annotations

import hashlib
import json
import re
import time

# The companion native dialog guard checks the same immutable corpus version.
FIXTURE_SHA256 = "470d733f65ab9a344a8b495d87176353ed071d5d41d948ef7c7dd88a92504257"
IMPORT = "//button[contains(@class,'drop-zone')]"
SOURCE = 'pre[aria-label="Texte original du document"]'
SUMMARY = """
const bar = document.querySelector('.review-counts');
if (!bar) return null;
const counts = [...bar.children].map(node => Number.parseInt(node.textContent, 10));
return {
    active: counts[0], remaining: counts[1],
    error: [...document.querySelectorAll('.review-action-bar [role=alert], .review-footer [role=alert]')]
      .some(alert => alert.getClientRects().length > 0),
    preparationRefused: [...document.querySelectorAll('.review-action-bar [role=alert]')]
      .some(alert => alert.getClientRects().length > 0 &&
          alert.textContent.includes('Impossible de préparer des remplacements fiables.')),
};
"""
INLINE = "//*[@id='review-inline-decision']"
TARGET = "synthetic-acceptance.anon.txt"


class ProductFailure(RuntimeError):
    """A positive observation that the application violated a product gate."""


IMPORT_REFUSAL = "Aucun export n’est possible pour cette analyse"
SUGGESTIONS = "//button[normalize-space(.)='Suggestions facultatives']"


def open_false_positive_choices(driver, choice_xpath):
    """Use only offered controls; an unresolvable case remains a failure."""
    if driver.optional(choice_xpath):
        return
    if driver.optional(SUGGESTIONS):
        driver.click(SUGGESTIONS)
        return
    # Fixed DOM facts only; never emit text, selectors, values or document data.
    state = driver.script("""
        const card = document.querySelector('#review-inline-decision');
        const enabled = label => [...(card?.querySelectorAll('button') ?? [])].some(b =>
          b.getClientRects().length > 0 && !b.disabled && b.textContent.trim() === label);
        return {kind: card?.classList.contains('identity-pending-actions') ? 'identity' :
          card?.classList.contains('review-card') ? 'card' : 'other',
          exclude: enabled('Écarter le faux positif'),
          keep: enabled('Conserver en clair'),
          link: enabled('Associer à une identité existante'),
          create: enabled('Créer une nouvelle identité'),
          mask: enabled('Masquer sans attribuer d’identité')};
    """)
    if isinstance(state, dict) and state.get('kind') in ('identity', 'card', 'other'):
        flags = ('exclude', 'keep', 'link', 'create', 'mask')
        if all(type(state.get(key)) is bool for key in flags):
            print('PC_STATE ' + state['kind'] + ' ' + ''.join('1' if state[key] else '0' for key in flags), flush=True)
    raise RuntimeError('acceptance_no_safe_false_positive_action')


def terminal(args, verdict, reason):
    evidence(args, verdict=verdict, failure_reason=reason, passed=verdict == "pass")


def evidence(args, **changes):
    """Emit only small fixed metrics. Never log text, identities, paths or offsets."""
    previous = getattr(args, "legal_result", {})
    args.legal_result = {
        "schema": 1, "document": "ACC-01", "scenario": "s2_offline_native_webview2",
        "stage": "not_observed", "verdict": "infrastructure_failure",
        "failure_reason": "scenario_not_completed", "passed": False, **previous, **changes,
    }
    target = args.evidence.parent / "legal-acceptance-webview.json"
    target.write_text(json.dumps(args.legal_result, sort_keys=True) + "\n", encoding="utf-8")


def wait(driver, description, code, *args, timeout=30):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        observed = driver.script(code, *args)
        if observed:
            return observed
        time.sleep(0.2)
    raise RuntimeError(description)


def excerpt_owners(source, body, rows):
    """Match actual UI excerpts to exact oracle spans, never bare spellings."""
    owners = {}
    if any(ord(c) > 0xffff for c in body):
        return owners  # The React renderer slices by UTF-16 code unit.
    for span in rows:
        if span["status"] != "sensitive" or not span.get("identity"):
            continue
        start = len(source[:span["start"]].decode("utf-8"))
        end = len(source[:span["end"]].decode("utf-8"))
        line_start = body.rfind("\n", 0, start) + 1
        line_end = body.find("\n", end)
        if line_end < 0:
            line_end = len(body)
        first, last = max(start - 90, line_start), min(end + 90, line_end)
        selected = body[start:end] if end - start <= 200 else body[start:start+135] + "…" + body[end-54:end]
        signature = (
            ("…" if first > line_start else "") + body[first:start],
            selected,
            body[end:last] + ("…" if last < line_end else ""),
        )
        owners.setdefault(signature, set()).add(span["identity"])
    return owners


def decision_state(driver):
    state = driver.script(SUMMARY)
    if state and state.get("preparationRefused"):
        raise ProductFailure("replacement_preparation_refused")
    if state is None or state["active"] is None or state["remaining"] is None:
        raise RuntimeError("acceptance_review_counts_unavailable")
    if state["error"]:
        raise RuntimeError("acceptance_unclassified_review_alert")
    return state


def restore_exactly(driver, text, expected):
    """Paste `text` in the restoration screen and require `expected`, whole."""
    from run import check, paste_synthetic_restoration

    read_value = "return document.querySelector('#llm-response').value;"
    if driver.script(read_value):
        driver.click("//section[contains(@class,'restore-panel')]//button[normalize-space(.)='Effacer']")
    check("the visible Effacer action did not clear the textarea", driver.script(read_value) == "")
    paste_synthetic_restoration(driver, "//textarea[@id='llm-response']", text)
    check("native paste changed the exact restoration input", driver.script(read_value) == text)
    driver.wait_for("""
        const element = document.querySelector('[aria-label="Texte restauré"]');
        return element && element.getAttribute('aria-busy') !== 'true'
            && !element.querySelector('.placeholder, [role=alert]')
            && element.textContent === arguments[0];
    """, "exact historical restoration", expected)


def exercise(args, driver, source_file, gold_file):
    from run import Failure, check, literal

    source = source_file.read_bytes()
    check("acceptance_fixture_not_pinned", hashlib.sha256(source).hexdigest() == FIXTURE_SHA256)
    body = source.decode("utf-8")
    oracle = json.loads(gold_file.read_text(encoding="utf-8"))
    rows = oracle["spans"]
    check("acceptance_invalid_source_for_native_roundtrip",
          body and "\r" not in body and not body.startswith("\ufeff"))
    destination = args.evidence.parent / TARGET
    local_source = destination.with_name("synthetic-acceptance.txt")
    with local_source.open("xb") as file:
        file.write(source)
    evidence(args, stage="import", source_bytes=len(source))

    driver.button("Créer un dossier")
    driver.type("//label[normalize-space(text())='Nom du dossier']/input", "Acceptation juridique fictive")
    driver.button("Créer le dossier")
    driver.locate("//h1[normalize-space(.)='Acceptation juridique fictive']")
    driver.script("""
        window.__acceptanceImport = [];
        return window.__TAURI_INTERNALS__.invoke('plugin:event|listen', {
          event: 'document-import-progress',
          target: {kind: 'Any'},
          handler: window.__TAURI_INTERNALS__.transformCallback(({payload}) => {
            window.__acceptanceImport.push(payload.stage);
          }),
        });
    """)
    started = time.monotonic()
    driver.dialog(args.application, IMPORT, "Choisir un document", local_source)
    observed = wait(driver, "acceptance_native_review_not_reached", """
        if ([...document.querySelectorAll('[role=alert]')].some(alert =>
            alert.getClientRects().length > 0 && alert.textContent.includes(arguments[0])))
            return {refused: true};
        return document.querySelector('.identity-map') ?
          {stages: [...new Set(window.__acceptanceImport ?? [])]} : null;
    """, IMPORT_REFUSAL, timeout=900)
    if observed.get("refused"):
        raise ProductFailure("application_refused_import")
    stages = observed["stages"]
    check("acceptance_expected_s2_without_llm",
          "nemo_detect" in stages and not {"nemo_validate", "nemo_augment"}.intersection(stages)
          and driver.optional("//p[contains(@class,'review-path')][contains(.,'S2 n°2 expérimental')]"))
    check("acceptance_import_changed_source", driver.script(
        "return document.querySelector(arguments[0])?.textContent;", SOURCE) == body)
    evidence(args, stage="preparation", import_to_review_ms=round((time.monotonic()-started)*1000))
    preparation_start = time.monotonic()
    wait(driver, "acceptance_initial_preparation_did_not_finish", """
        const actions = document.querySelector('.review-action-bar');
        const preview = [...(actions?.querySelectorAll('button') ?? [])]
            .find(b => b.textContent.trim() === 'Aperçu avant export');
        const active = Number.parseInt(document.querySelector('.review-counts')?.firstElementChild?.textContent, 10);
        return (preview && !preview.disabled) || active > 0 || !!actions?.querySelector('[role=alert]');
    """)
    initial = decision_state(driver)
    evidence(args, preparation_observed_ms=round((time.monotonic()-preparation_start)*1000),
             stage="review", initial_active=initial["active"], initial_mandatory=initial["remaining"])
    before_actions = driver.actions
    last_remaining = initial["remaining"] + 1
    approval_clicks = 0
    group_confirmations = 0
    grouped_occurrences = 0
    contextual_owners = excerpt_owners(source, body, rows)

    # Gold informs only synthetic choices made via visible controls. There is
    # no direct JNI/IPC preparation, fake response, or forced acceptance.
    while True:
        state = decision_state(driver)
        if state["remaining"] == 0:
            break
        check("acceptance_decisions_did_not_advance", state["remaining"] < last_remaining)
        last_remaining = state["remaining"]
        driver.click("//div[contains(@class,'review-action-bar')]//button[starts-with(normalize-space(.),'Décisions (')]")
        driver.locate(INLINE)
        key = driver.script("""
            const row = document.querySelector('.identity-map-mention[aria-controls="review-inline-decision"]');
            return row?.dataset.mentionKey ?? null;
        """)
        check("acceptance_pending_row_not_identified", isinstance(key, str) and re.fullmatch(r"[0-9]+:[0-9]+", key))
        start, end = map(int, key.split(":"))
        check("acceptance_bad_pending_bounds", 0 <= start < end <= len(source))
        sensitive = [span for span in rows if span["status"] == "sensitive"
                     and start < span["end"] and span["start"] < end]
        if sensitive and not (
            len(sensitive) == 1 and sensitive[0]["start"] <= start < end <= sensitive[0]["end"]
        ):
            # A real, position-verified review row combines sensitive and
            # preserved source bytes. The fixed oracle cannot safely resolve
            # it as one occurrence; do not make a synthetic disclosure choice.
            raise ProductFailure("mixed_unresolved_ranges")
        # A group is confirmed only when every actual visible contextual
        # excerpt maps to an exact gold span with the same unambiguous owner.
        group = driver.script("""
            const card = document.querySelector('[aria-label="Rattachement groupé proposé"]');
            if (!card || !card.getClientRects().length) return null;
            return [...card.querySelectorAll('blockquote.review-excerpt')].map(quote => {
                const mark = quote.querySelector('mark');
                return [mark.previousSibling?.textContent ?? '', mark.textContent,
                        mark.nextSibling?.textContent ?? ''];
            });
        """)
        group_matches = [contextual_owners.get(tuple(quote), set()) for quote in (group or [])]
        qualified_group = (sensitive and len(group_matches) >= 2 and
            len(group_matches[0]) == 1 and all(owner == group_matches[0] for owner in group_matches))
        if qualified_group:
            driver.click("//*[contains(@aria-label,'Rattachement groupé proposé')]"
                         "//button[starts-with(normalize-space(.),'Confirmer le rattachement (')]")
            group_confirmations += 1
            grouped_occurrences += len(group_matches)
        else:
            if sensitive:
                choices = ("Remplacer cette valeur", "Créer une nouvelle identité", "Créer une identité distincte")
            else:
                choices = ("Écarter le faux positif", "Conserver en clair")
            choice_xpath = INLINE + "//button[" + " or ".join(
                "normalize-space(.)=" + literal(label) for label in choices
            ) + "]"
            if not sensitive:
                open_false_positive_choices(driver, choice_xpath)
            driver.click(choice_xpath)
        approval_clicks += 1
        wait(driver, "acceptance_decision_had_no_effect", """
            const counts = document.querySelector('.review-counts');
            const remaining = Number.parseInt(counts?.children[1]?.textContent, 10);
            return remaining < arguments[0] ||
                !!document.querySelector('.review-action-bar [role=alert], .review-footer [role=alert]');
        """, last_remaining)
    wait(driver, "acceptance_replacements_not_prepared", """
        const active = Number.parseInt(document.querySelector('.review-counts')?.firstElementChild?.textContent, 10);
        const preview = [...document.querySelectorAll('.review-action-bar button')].find(
          b => b.textContent.trim() === 'Aperçu avant export');
        return (active > 0 && preview && !preview.disabled) ||
            !!document.querySelector('.review-action-bar [role=alert], .review-footer [role=alert]');
    """)
    final = decision_state(driver)
    check("acceptance_no_active_substitution", final["active"] > 0)
    # Counts reflect actual WebDriver gesture events on this one fixture,
    # including opening the decision cards and optional fallback controls.
    evidence(args, stage="export", active_after_review=final["active"], remaining=final["remaining"],
             decision_clicks=approval_clicks, group_confirmation_clicks=group_confirmations,
             occurrences_in_confirmed_groups=grouped_occurrences,
             all_review_interactions=driver.actions-before_actions)
    driver.button("Aperçu avant export")
    driver.locate("//pre[@aria-label='Texte pseudonymisé']")
    projection = driver.script(
        "return document.querySelector('pre[aria-label=\"Texte pseudonymisé\"]').textContent;")
    check("acceptance_invalid_projection", isinstance(projection, str) and projection)
    if projection == body:
        raise ProductFailure("approved_projection_has_no_replacements")
    driver.dialog(args.application, "//button[normalize-space(.)='Exporter le TXT']",
                  "Enregistrer le document pseudonymisé / Save pseudonymized document", destination, save=True)
    wait(driver, "acceptance_export_did_not_publish", """
        const expected = [...document.querySelectorAll('.case-history .export-path')].some(
          n => n.textContent.trim().split(/[\\\\/]/).at(-1) === arguments[0]);
        return expected && !!document.querySelector('.case-history .history-status.published');
    """, destination.name)
    written = destination.read_bytes()
    if written != projection.encode("utf-8"):
        raise ProductFailure("published_export_differs_from_preview")
    if local_source.read_bytes() != source:
        raise ProductFailure("source_modified")
    critical = [span for span in rows if span["status"] == "sensitive" and span["critical"]]
    check("acceptance_critical_oracle_empty", critical)
    remaining_critical = sum(source[span["start"]:span["end"]] in written for span in critical)
    evidence(args, stage="restore", critical_verbatim_residuals=remaining_critical)
    if remaining_critical:
        raise ProductFailure("critical_literal_remains")
    driver.button("Retrouver les vrais noms")
    restoration_input = written.decode("utf-8")
    try:
        restore_exactly(driver, restoration_input, body)
    except Failure:
        # A locator/paste/timing failure is not a restore defect. Only a
        # settled result tied to this exact input can prove
        # that the application's restoration refused or corrupted the text.
        outcome = driver.script("""
            const result = document.querySelector('[aria-label="Texte restauré"]');
            if (document.querySelector('#llm-response')?.value !== arguments[0] ||
                !result || result.getAttribute('aria-busy') === 'true'
                || result.querySelector('.placeholder')) return null;
            if (result.querySelector('[role=alert]')) return 'restoration_refused';
            return result.textContent === arguments[1] ? null : 'restoration_not_exact';
        """, restoration_input, body)
        if outcome in ("restoration_refused", "restoration_not_exact"):
            raise ProductFailure(outcome) from None
        raise
    evidence(args, stage="complete", export_written=True, restoration_exact=True)
    terminal(args, "pass", "complete")
    print("PASS: native Windows legal acceptance ACC-01", flush=True)
