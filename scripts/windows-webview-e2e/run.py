#!/usr/bin/env python3
"""Real staged Tauri/WebView2 smoke, with native Windows dialogs and no mock IPC."""
from __future__ import annotations

import argparse
import base64
import hashlib
import json
import os
from pathlib import Path
import socket
import re
import subprocess
import time
import urllib.request
from urllib.error import HTTPError

# Public W3C WebDriver serialized element property: https://www.w3.org/TR/webdriver/#elements
W3C_ELEMENT_FIELD = "element-6066-11e4-a52e-4f735466cecf"
# Public SHA-256 of crates/anonym-service/tests/fixtures/ocr-review/printed.pdf.
SYNTHETIC_PDF_SHA256 = "c22ae01cab3a79737a8b9c87f15d6166badb2ac2ae697dfe9dddeaaaa858df33"


class Failure(Exception):
    pass


class Driver:
    def __init__(self, base: str):
        self.base, self.session = base, ""
        self.actions = 0
        self.stage = "startup"
        self.opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))

    def cmd(self, endpoint: str, data=None, method=None, timeout=100):
        body = json.dumps(data).encode() if data is not None else None
        req = urllib.request.Request(
            self.base + endpoint, data=body, method=method,
            headers={"Content-Type": "application/json"},
        )
        try:
            with self.opener.open(req, timeout=timeout) as response:
                return json.load(response)["value"]
        except HTTPError as exc:
            code = json.load(exc).get("value", {}).get("error") if exc.headers.get("Content-Type", "").startswith("application/json") else None
            if code not in {"session not created", "no such element", "stale element reference",
                            "element click intercepted", "invalid argument", "invalid session id",
                            "unknown error", "element not interactable", "timeout"}:
                code = None
            raise Failure(f"WebDriver HTTP {exc.code}" + (f": {code}" if code else "")) from None

    def start(self, exe: Path):
        created = self.cmd("/session", {"capabilities": {"alwaysMatch": {
            "browserName": "webview2", "ms:edgeOptions": {"binary": str(exe)},
        }}})
        self.session = "/session/" + created["sessionId"]
        self.cmd(self.session + "/timeouts", {"script": 10000, "implicit": 0})

    def stop(self):
        if self.session:
            self.cmd(self.session, method="DELETE", timeout=12)
            self.session = ""

    def text(self, xpath):
        return self.cmd(f"{self.session}/element/{self.locate(xpath)}/text")

    def clear(self, xpath):
        self.cmd(f"{self.session}/element/{self.locate(xpath)}/clear", {})

    def script(self, code, *args):
        return self.cmd(self.session + "/execute/sync", {"script": code, "args": list(args)})

    def step(self, label):
        self.stage = label
        print(f"WebView2: {label}", flush=True)

    def wait_for(self, code, name, *args):
        for _ in range(120):
            result = self.script(code, *args)
            if result:
                return result
            time.sleep(.2)
        raise Failure(f"timed out waiting for {name}")

    def locate(self, xpath):
        # Wait only for visible, enabled matches. Hidden alternate French labels
        # and sticky/inline duplicate buttons cannot satisfy it accidentally.
        code = """
            const matches = document.evaluate(arguments[0], document, null,
              XPathResult.ORDERED_NODE_SNAPSHOT_TYPE, null);
            for (let i = 0; i < matches.snapshotLength; i++) {
              const node = matches.snapshotItem(i);
              if (node.getClientRects().length && !node.disabled) return node;
            }
            return null;
        """
        for _ in range(210):
            node = self.script(code, xpath)
            if node:
                return node[W3C_ELEMENT_FIELD]
            time.sleep(.2)
        # Report only closed, content-free UI state. Do not print selector
        # literals, candidate aliases, source text, screenshots or host paths.
        state = self.script("""
            const one = selector => Boolean(document.querySelector(selector));
            return {
              source: one('pre[aria-label="Texte original du document"]'),
              selection_form: one('.review-selection-action'),
              alias_editor: one('.identity-alias-editor'),
              alias_buttons: document.querySelectorAll('.identity-map-alias').length,
              map_rows: document.querySelectorAll('.identity-map-mention').length,
              restoration_picker: one('#restoration-export'),
              visible_alerts: [...document.querySelectorAll('[role=alert]')].filter(n => n.getClientRects().length).length,
              selection_alert: one('.review-selection-action [role=alert]'),
              draft_alert: one('.review-card [role=alert]'),
              preparation_rejected: one('.review-action-bar [role=alert]'),
              footer_rejected: one('.review-footer [role=alert]'),
              active_groups: document.querySelectorAll('.identity-map-group[data-export-state="active"]').length,
              unresolved_groups: document.querySelectorAll('.identity-map-group[data-export-state="pending"]').length,
            };
        """)
        raise Failure("visible enabled control unavailable; " + json.dumps(state, sort_keys=True))


    def optional(self, xpath):
        return bool(self.script("""
            const result = document.evaluate(arguments[0], document, null,
                XPathResult.FIRST_ORDERED_NODE_TYPE, null).singleNodeValue;
            return result && result.getClientRects().length && !result.disabled;
        """, xpath))

    def control_click(self, xpath):
        element_id = self.locate(xpath)
        self.scroll_to(element_id)
        element = {W3C_ELEMENT_FIELD: element_id}
        self.cmd(self.session + "/actions", {"actions": [
            {"type": "key", "id": "keyboard", "actions": [
                {"type": "keyDown", "value": "\ue009"},
                {"type": "pause", "duration": 0}, {"type": "pause", "duration": 0},
                {"type": "keyUp", "value": "\ue009"},
            ]},
            {"type": "pointer", "id": "mouse", "parameters": {"pointerType": "mouse"}, "actions": [
                {"type": "pointerMove", "duration": 0, "x": 0, "y": 0, "origin": element},
                {"type": "pointerDown", "button": 0}, {"type": "pointerUp", "button": 0},
                {"type": "pause", "duration": 0},
            ]},
        ]})
        self.actions += 1

    def scroll_to(self, element):
        # WebDriver scrolls the target to an edge if necessary. A sticky toolbar
        # can then cover it inside the split pane; center it before genuine input.
        self.script("""
            arguments[0].scrollIntoView({block: 'center', inline: 'nearest', behavior: 'instant'});
        """, {W3C_ELEMENT_FIELD: element})

    def click(self, xpath):
        element = self.locate(xpath)
        self.scroll_to(element)
        self.cmd(f"{self.session}/element/{element}/click", {})
        self.actions += 1

    def screenshot(self, path):
        # Capture only the explicitly synthetic review, to local disk only.
        data = base64.b64decode(self.cmd(self.session + "/screenshot"), validate=True)
        check("WebDriver did not provide a PNG", data.startswith(b"\x89PNG\r\n\x1a\n"))
        with path.open("xb") as file:
            file.write(data)

    def hover(self, xpath):
        element = self.locate(xpath)
        self.scroll_to(element)
        self.pointer([{"type": "pointerMove", "duration": 120, "x": 0, "y": 0, "origin": {W3C_ELEMENT_FIELD: element}}])

    def pointer(self, actions):
        self.cmd(self.session + "/actions", {"actions": [{
            "type": "pointer", "id": "mouse", "parameters": {"pointerType": "mouse"}, "actions": actions,
        }]})

    def drag(self, source, destination):
        start, end = self.locate(source), self.locate(destination)
        self.scroll_to(start)
        # WebDriver element origins are not a promise that both endpoint
        # centres are visible inside the independently scrolling map. Choose
        # and verify both viewport points before initiating any pointer input.
        points = self.script("""
            const [source, target] = arguments;
            function hit(node, yOffset = 0) {
                const r = node.getBoundingClientRect();
                const x = Math.round(r.left + Math.min(20, r.width / 2));
                const y = Math.round(r.top + r.height / 2 + yOffset);
                return {x, y, visible: node.contains(document.elementFromPoint(x, y))};
            }
            const graph = source.closest('.identity-map-graph');
            if (graph && !hit(target).visible) {
                const bounds = graph.getBoundingClientRect();
                const endpoint = target.getBoundingClientRect();
                const center = endpoint.top + endpoint.height / 2;
                if (center < bounds.top + 18) graph.scrollTop += center - bounds.top - 18;
                if (center > bounds.bottom - 18) graph.scrollTop += center - bounds.bottom + 18;
            }
            return [hit(source), hit(target)];
        """, {W3C_ELEMENT_FIELD: start}, {W3C_ELEMENT_FIELD: end})
        check("drag fixture does not expose both hit-testable endpoints", all(p["visible"] for p in points))
        first, last = points
        # Capture only fixed labels/booleans, not HTML, pseudonyms, coordinates
        # or selection contents. Listeners observe genuine WebDriver input.
        self.script("""
            const [source, target] = arguments;
            const trace = {downOnSource: false, moved: false, upOverTarget: false,
              nativeDrag: false, cancelled: false, compatibleAtRelease: false};
            const observe = event => {
              if (event.type === 'pointerdown') trace.downOnSource = source.contains(event.target) && event.isTrusted;
              if (event.type === 'pointermove' && (event.buttons & 1)) trace.moved ||= event.isTrusted;
              if (event.type === 'dragstart') trace.nativeDrag = true;
              if (event.type === 'pointercancel') trace.cancelled = true;
              if (event.type === 'pointerup') {
                trace.upOverTarget = target.contains(document.elementFromPoint(event.clientX, event.clientY)) && event.isTrusted;
                trace.compatibleAtRelease = !!target.closest('.identity-drop-active');
              }
            };
            const types = ['pointerdown', 'pointermove', 'pointerup', 'pointercancel', 'dragstart'];
            for (const type of types) window.addEventListener(type, observe, true);
            window.__syntheticPcDragTrace = () => {
                for (const type of types) window.removeEventListener(type, observe, true);
                delete window.__syntheticPcDragTrace;
                return trace;
            };
        """, {W3C_ELEMENT_FIELD: start}, {W3C_ELEMENT_FIELD: end})
        def move(point, duration, dx=0):
            return {"type": "pointerMove", "duration": duration,
                    "x": point["x"] + dx, "y": point["y"], "origin": "viewport"}
        try:
            self.pointer([
                move(first, 100),
                {"type": "pointerDown", "button": 0},
                move(first, 130, 12),
                move(last, 350),
                {"type": "pause", "duration": 200},
                {"type": "pointerUp", "button": 0},
            ])
        finally:
            trace = self.script("return window.__syntheticPcDragTrace?.()")
            print("WebView2 drag input: " + json.dumps(trace, sort_keys=True), flush=True)
        self.actions += 1
        check("trusted pointer input missed the drag source", trace and trace["downOnSource"])
        check("trusted pointer input never moved with the primary button down", trace["moved"])
        check("WebView2 redirected the internal drag into a native drag", not trace["nativeDrag"] and not trace["cancelled"])
        check("trusted pointer release missed the drag destination", trace["upOverTarget"])
        check("product did not mark the destination as a compatible drop", trace["compatibleAtRelease"])

    def button(self, text):
        self.click(f"//button[normalize-space(.)='{text}']")

    def type(self, xpath, text):
        self.cmd(f"{self.session}/element/{self.locate(xpath)}/value", {"text": text})
        self.actions += 1

    def dialog(self, exe, button_xpath, title, path, *, save=False):
        # Native Win32 dialog driver runs outside the WebView, armed before click in case
        # the WebDriver's click waits for the application's modal dialog.
        pid_args = []
        if save:
            pids = process_ids(exe)
            check("native Save requires one exact staged executable process", len(pids) == 1)
            pid_args = ["-ExpectedPid", str(next(iter(pids)))]
        with subprocess.Popen([
            "powershell.exe", "-NoProfile", "-NonInteractive", "-STA", "-File",
            str(Path(__file__).with_name("native-dialog.ps1").resolve()),
            "-Application", str(exe), "-Title", title, "-Path", str(path),
            "-Mode", "Save" if save else "Open", *pid_args,
        ], stderr=subprocess.DEVNULL) as native:
            try:
                self.click(button_xpath)
                result = native.wait(timeout=36)
                if result:
                    raise Failure(f"native Windows dialog did not complete (check status {result})")
            finally:
                if native.poll() is None:
                    native.kill()


def check(stage, statement):
    if not statement:
        raise Failure(stage)


def run(args, driver):
    exe, work, fixture = args.application.resolve(), args.work.resolve(), args.fixture.resolve()
    check("fixture SHA-256 mismatch", hashlib.sha256(fixture.read_bytes()).hexdigest() == SYNTHETIC_PDF_SHA256)
    doc = work / "synthetic-webview.pdf"
    doc.write_bytes(fixture.read_bytes())
    export = work / "synthetic-new.anon.md"
    case_name = "Windows identité synthétique" if args.identity_study else "Windows WebView2 synthetic"
    check("synthetic output path exists", not export.exists())

    driver.step("opening staged production release executable")
    driver.start(exe)
    # Strictly distinguish app WebView2 from regular Edge/demo/mocked backend.
    driver.locate("//button[normalize-space(.)='Créer un dossier']")
    url = driver.cmd(driver.session + "/url")
    check("unexpected non-Tauri origin", url.split("/", 3)[:3] in (
        ["http:", "", "tauri.localhost"], ["https:", "", "tauri.localhost"], ["tauri:", "", "localhost"],
    ))
    driver.button("Créer un dossier")
    driver.type("//label[normalize-space(text())='Nom du dossier']/input", case_name)
    driver.button("Créer le dossier")
    driver.locate("//h1[normalize-space(.)=" + literal(case_name) + "]")

    driver.step("opening synthetic PDF through native file picker")
    driver.dialog(exe, "//button[contains(@class,'drop-zone')]", "Choisir un document", doc)
    # Exercise the actual LPAC OCR first; then append labelled synthetic test
    # data using the existing OCR correction form so it is deterministic.
    editor = "//textarea[ancestor::*[contains(@class,'ocr-text-pane')]]"
    driver.locate(editor)
    recognized = driver.script("return document.querySelector('.ocr-text-pane textarea').value")
    check("OCR did not recognize the synthetic source anchor", "FIC-0427" in recognized)
    if args.identity_study:
        from identity_study import MEASURE, study_fixture, totals
        study = study_fixture()
        fixture_text = "\n".join(line["text"] for line in study["lines"])
    else:
        fixture_text = "\n".join([
            "Le gabarit reste à relire.", "Cette page porte un repère de suivi.",
            "Contact : service@exemple.invalid.", "Relire le gabarit.",
        ])
    driver.step("preparing synthetic revisions in the OCR editor")
    driver.type(editor, "\ue009\ue010\ue000\n\n" + fixture_text)
    driver.step("pseudonymizing the corrected synthetic document")
    driver.button("Pseudonymiser le document")
    driver.locate("//section[contains(@class,'identity-map')]")

    if args.identity_study:
        observed = driver.script(MEASURE, study["lines"][0]["text"])
        check("synthetic identity fixture was altered before review", observed and observed["text"] == fixture_text)
        print("Native identity study, before manual edits: " + json.dumps(totals(study, observed), sort_keys=True))
        if args.identity_study == "measure":
            return
        study_direct(driver, study, fixture_text, exe, export, case_name, work if args.local_screenshots else None)
        return

    email_mention = "service@exemple.invalid"
    email_group = mention_group(email_mention)
    field = driver.text(email_group + "[@data-export-state='active']//strong[starts-with(@id,'identity-replacement-')]")
    check("automatic email is missing a verified replacement", field and field != email_mention)
    driver.locate(email_group + "[@data-export-state='active']//*[contains(@class,'identity-map-connector')]/*[local-name()='svg']")

    print("WebView2: opening manual review and selecting end-of-document occurrences", flush=True)
    total = "return document.querySelector('.identity-map-totals')?.textContent"
    before = int(driver.script(total).strip().split()[0])
    def wait_active_count(expected):
        driver.wait_for(r"""
            const label = document.querySelector('.identity-map-totals')?.textContent;
            return !!label && Number(label.trim().split(/\s+/)[0]) === arguments[0];
        """, "verified active replacement count", expected)
    source_mention(driver, "gabarit")
    print("WebView2: manual source-selection form displayed", flush=True)
    click_add(driver)
    print("WebView2: manual source-selection form submitted", flush=True)
    group = mention_group("gabarit")
    alias = alias_value(driver, group)
    check("Personne must have a concrete alias immediately", alias and not alias.startswith("Nouvelle identité"))
    print("WebView2: generated concrete alias displayed", flush=True)
    wait_active_count(before + 1)
    source_mention(driver, "gabarit")
    choose_option(driver, "(" + FORM + "//select)[2]/option[contains(normalize-space(.)," + literal(alias) + ")]")
    click_add(driver)
    driver.locate(group + "//button[contains(@aria-label,'2 occurrences')]")
    print("WebView2: second occurrence linked", flush=True)
    wait_active_count(before + 2)

    # An explicitly added harmless word can be excluded without losing the
    # already-associated manual mentions or ordinary business text.
    driver.step("adding the disposable third occurrence")
    source_mention(driver, "repère")
    click_add(driver)
    driver.step("waiting for the disposable third occurrence")
    disposable = mention_group("repère")
    driver.locate(disposable)
    wait_active_count(before + 3)
    driver.step("removing the disposable third occurrence")
    driver.click(disposable + "//button[starts-with(@aria-label,'Supprimer l’ajout')]")
    wait_active_count(before + 2)
    # Regeneration, reassignment, then a different final concrete alias. The
    # association counters prove both ranges remain linked after these edits.
    driver.step("clicking the active pseudonym generation control")
    driver.click(group + "//button[starts-with(@aria-label,'Générer un autre pseudonyme')]")
    driver.step("waiting for Rust to prepare a different active pseudonym")
    generated = alias_value(driver, group, not_alias=alias)
    check("regenerated alias did not change", generated and generated != alias)
    driver.step("editing the first custom pseudonym")
    set_alias(driver, group, "Alice Montrival")
    driver.step("editing the second custom pseudonym")
    set_alias(driver, group, "Luc Valdepin")
    check("both occurrences should retain the edited alias", alias_value(driver, group) == "Luc Valdepin")
    driver.locate(group + "//button[contains(@aria-label,'2 occurrences')]")
    first_emitted = emitted_alias(driver, mention_row("gabarit"))

    accepted = driver.script(
        '''return document.querySelector('pre[aria-label="Texte original du document"]').textContent;'''
    )
    driver.step("exporting the first Markdown revision")
    old_bytes, old_projection = save(driver, exe, export)
    verify_export(old_bytes, first_emitted)
    check("confirmed map value differs from preview or Markdown",
          field in old_projection and field in old_bytes.decode("utf-8-sig")
          and email_mention not in old_projection)
    check("source changed", hashlib.sha256(doc.read_bytes()).hexdigest() == SYNTHETIC_PDF_SHA256)
    original_pids = process_ids(exe)
    check("staged executable process was not observed", original_pids)
    driver.step("stopping the first application process")
    driver.stop()
    for _ in range(80):
        if not (original_pids & process_ids(exe)):
            break
        time.sleep(.25)
    else:
        raise Failure("old native PseudoCraft process did not close")
    driver.step("reopening the historical review after process restart")
    driver.start(exe)
    check("application did not restart into a new native process", process_ids(exe) and not (original_pids & process_ids(exe)))
    driver.click("//button[@aria-label=" + literal(case_name) + "]")
    driver.button("Documents")
    history = "//li[contains(@class,'result-card')][.//p[contains(.,'synthetic-new.anon.md')]]"
    driver.click(history + "//button[normalize-space(.)='Modifier les mappings']")
    driver.locate("//section[contains(@class,'identity-map')]")
    reopened = driver.script(
        '''return document.querySelector('pre[aria-label="Texte original du document"]').textContent;'''
    )
    check("history reopen changed the accepted source", accepted == reopened)
    check("history reopen lost the prior alias", alias_value(driver, group) == "Luc Valdepin")
    check("history reopen lost the prior rendered value", emitted_alias(driver, mention_row("gabarit")) == first_emitted)
    driver.locate(group + "//button[contains(@aria-label,'2 occurrences')]")
    check("history reopen reintroduced the removed manual mention", not driver.script(
        "return [...document.querySelectorAll('.identity-map-mention')].some(item => item.firstElementChild.textContent === 'repère')"
    ))

    set_alias(driver, group, "Emma Brumeflor")
    second_emitted = emitted_alias(driver, mention_row("gabarit"))
    check("second revision reused the first rendered alias", first_emitted != second_emitted)
    export_v2 = work / "synthetic-v2.anon.md"
    driver.step("exporting the second Markdown revision")
    new_bytes, new_projection = save(driver, exe, export_v2)
    verify_export(new_bytes, second_emitted)
    check("old Markdown export changed", export.read_bytes() == old_bytes)
    driver.step("restoring both historical Markdown revisions")
    driver.button("Restaurer une réponse")
    text_field = "//textarea[@id='llm-response']"
    restored = "//div[@role='region' and @aria-label='Texte restauré']"
    install_restore_trace(driver)
    revision_evidence = []
    for name, known_alias, projection, written in (
        (export.name, first_emitted, old_projection, old_bytes),
        (export_v2.name, second_emitted, new_projection, new_bytes),
    ):
        driver.locate("//select[@id='restoration-export']")
        choose_option(driver, "//select[@id='restoration-export']/option[contains(., " + literal(name) + ")]")
        check("restoration did not bind the exact historical export", name in driver.script(
            "return document.querySelector('#restoration-export').selectedOptions[0].textContent"
        ))
        driver.clear(text_field)
        driver.type(text_field, known_alias)
        driver.locate(restored + "[not(@aria-busy='true')]/mark[normalize-space(.)='gabarit']")
        check("historical/current alias does not restore exactly", driver.script(
            '''return document.querySelector('[aria-label="Texte restauré"]').textContent;'''
        ) == "gabarit")
        restored_projection = qualify_restoration(driver, text_field, name, projection, accepted)
        restored_file = qualify_restoration(driver, text_field, name + " (written Markdown)",
                                            written.decode("utf-8"), accepted)
        check("file restoration did not use the producing projection's export and revision",
              (restored_file["operationId"], restored_file["revisionId"])
              == (restored_projection["operationId"], restored_projection["revisionId"]))
        restored_projection["passed"] = restored_projection["passed"] and restored_file["passed"]
        revision_evidence.append(restored_projection)
    check("historical exports did not use independent operations and revisions",
          len({(item["operationId"], item["revisionId"]) for item in revision_evidence}) == 2
          and len({item["revisionId"] for item in revision_evidence}) == 2)
    check("historical projection did not restore exactly",
          all(item["passed"] for item in revision_evidence))
    print("PASS: native Tauri OCR, manual edits, Markdown, full process restart, history reopening and exact alias restoration", flush=True)


def study_direct(driver, study, fixture_text, exe, export, case_name, screenshots=None):
    from identity_study import MEASURE, totals

    before = driver.actions
    driver.step("creating two synthetic homonymous occurrences")
    source_mention(driver, "gabarit")
    click_add(driver)
    group = mention_group("gabarit")
    first = alias_value(driver, group)
    check("direct study initial manual identity missing", first and not first.startswith("Nouvelle identité"))
    source_mention(driver, "gabarit")
    choose_option(driver, "(" + FORM + "//select)[2]/option[contains(normalize-space(.)," + literal(first) + ")]")
    click_add(driver)
    driver.locate(group + "//button[contains(@aria-label,'2 occurrences')]")

    # A third annotation tests direct mention-to-mention native drag, not a
    # programmatic application callback. Filtering keeps both endpoints onscreen.
    driver.step("creating a separate synthetic drag target")
    source_mention(driver, "repère")
    click_add(driver)
    second = mention_group("repère")
    target_alias = alias_value(driver, second)
    check("drag fixture must begin with two different aliases", target_alias and first != target_alias)
    choose_option(driver, "//section[contains(@class,'identity-map')]//select/option[@value='manual']")
    first_row = mention_row("gabarit")
    second_row = mention_row("repère")
    target_rendered = emitted_alias(driver, second_row)
    keys = driver.script("""
        return [...document.querySelectorAll('pre mark[data-mention]')]
          .filter(mark => mark.textContent === arguments[0])
          .map(mark => mark.dataset.mention);
    """, "gabarit")
    check("drag fixture lost one of its original occurrences", len(keys) == 2)

    driver.step("revealing a folded map occurrence by clicking its source mark")
    original_second = f"//pre//mark[@data-mention={literal(keys[1])}]"
    driver.click(original_second)
    driver.locate(f"{first_row}[@data-mention-key={literal(keys[1])}]")
    if screenshots:
        driver.screenshot(screenshots / "synthetic-map-before.png")
    driver.step("dragging just one visible original mention onto another")
    first_exact = f"{first_row}[@data-mention-key={literal(keys[0])}]"
    start_gesture = driver.actions
    driver.drag(first_exact, second_row)
    single_drag_actions = driver.actions - start_gesture
    driver.step("verifying the single-drag assignment and prepared destination alias")
    moved_group = first_exact + "/ancestor::*[contains(@class,'identity-map-group')][1]"
    driver.locate(moved_group + f"//*[@id[starts-with(.,'identity-replacement-')] and normalize-space(.)={literal(target_alias)}]")
    check("drag did not retain the destination alias", alias_value(driver, moved_group) == target_alias)
    check("drag changed the exact destination replacement", emitted_alias(driver, second_row) == target_rendered)
    check("drag reused a reverse key for a different source spelling", emitted_alias(driver, first_exact) != target_rendered)
    unchanged = f"{first_row}[@data-mention-key={literal(keys[1])}]/ancestor::*[contains(@class,'identity-map-group')][1]"
    check("drag moved an occurrence that was not selected", alias_value(driver, unchanged) == first)
    colors = driver.script("""
        const marks = [...document.querySelectorAll('pre mark[data-mention]')];
        function color(mark) { return getComputedStyle(mark).getPropertyValue('--mention-color').trim(); }
        const [moved, untouched] = arguments[0].map(key => marks.find(mark => mark.dataset.mention === key));
        const target = marks.find(mark => mark.textContent === 'repère');
        return moved && untouched && target ? [color(moved), color(untouched), color(target)] : null;
    """, keys)
    check("drag did not synchronize the document colors", colors and colors[0] and colors[0] == colors[2] != colors[1])

    if screenshots:
        driver.screenshot(screenshots / "synthetic-map-after.png")

    # Reset just the tested drag, without changing historical aliases, so the
    # existing separation and reclassification scenarios remain independent.
    driver.step("undoing the drag and locating the source from the card")
    driver.button("Annuler l’action")
    driver.locate(group + f"//*[@id[starts-with(.,'identity-replacement-')] and normalize-space(.)={literal(first)}]")
    driver.script("const pane = document.querySelector('.review-document-scroll'); pane.scrollTop = pane.scrollHeight;")
    check("source navigation fixture did not place the occurrence offscreen", not in_source_view(driver, "repère"))
    driver.click(second_row)
    driver.locate("//pre//mark[contains(@class,'source-mention-active') and normalize-space(.)='repère']")
    check("clicking the card did not bring the original into view", in_source_view(driver, "repère"))
    start_scroll = driver.script("return document.querySelector('.review-document-scroll').scrollTop")
    driver.hover(first_row + "[1]")
    check("card hover unexpectedly scrolled original source", start_scroll == driver.script(
        "return document.querySelector('.review-document-scroll').scrollTop"
    ))
    driver.step("selecting two source occurrences with the persistent occurrence expansion")
    clear_map_selection(driver)
    first_exact, other_exact = [f"{first_row}[@data-mention-key={literal(key)}]" for key in keys]
    driver.click(first_exact)
    expand_pair_for_selection(driver, group, other_exact)
    driver.control_click(other_exact)
    assert_selection_count(driver, 2)
    driver.step("dragging both selected occurrences onto the destination")
    start_gesture = driver.actions
    driver.drag(first_exact, second_row)
    multi_drag_actions = driver.actions - start_gesture
    driver.step("verifying the multi-drag assignment and prepared destination alias")
    wait_folded_alias(driver, group, target_alias)
    check("multi-drag altered the destination pseudonym", alias_value(driver, second) == target_alias)
    check("multi-drag changed the exact destination replacement", emitted_alias(driver, second_row) == target_rendered)
    driver.button("Annuler l’action")
    wait_folded_alias(driver, group, first)
    driver.button("Rétablir l’action")
    wait_folded_alias(driver, group, target_alias)
    driver.button("Annuler l’action")
    wait_folded_alias(driver, group, first)

    driver.step("grouping Ctrl-selected mentions directly with the final selected target")
    clear_map_selection(driver)
    start_gesture = driver.actions
    driver.click(first_exact)
    expand_pair_for_selection(driver, group, other_exact)
    driver.control_click(other_exact)
    driver.control_click(second_row)
    assert_selection_count(driver, 3)
    driver.button("Regrouper")
    direct_group_actions = driver.actions - start_gesture
    wait_folded_alias(driver, group, target_alias)
    check("direct grouping changed the chosen target pseudonym", alias_value(driver, second) == target_alias)
    check("direct grouping opened an unnecessary identity picker", not driver.optional(
        "//div[contains(@class,'identity-target-picker')]//input[@type='search']"
    ))
    driver.button("Annuler l’action")
    wait_folded_alias(driver, group, first)
    driver.button("Rétablir l’action")
    wait_folded_alias(driver, group, target_alias)
    driver.button("Annuler l’action")
    wait_folded_alias(driver, group, first)

    driver.step("using the separate search to associate with another identity")
    clear_map_selection(driver)
    driver.click(second_row)
    driver.button("Associer à une autre identité")
    driver.type("//div[contains(@class,'identity-target-picker')]//input[@type='search']", "gabarit")
    driver.click("//div[contains(@class,'identity-target-picker')]//button"
                 + "[.//strong[normalize-space(.)='gabarit'] and "
                 + ".//span[normalize-space(.)=" + literal(first) + "]]")
    wait_shared_prepared_alias(driver, first_exact, second_row, first)

    driver.step("editing the pseudonym directly before detaching an occurrence")
    set_alias(driver, group, "Référent Alpha")
    driver.step("checking both prepared occurrences after the alias edit")
    wait_shared_prepared_alias(driver, first_exact, second_row, "Référent Alpha")
    first = "Référent Alpha"

    driver.step("selecting just the occurrence to detach")
    clear_map_selection(driver)
    driver.click(second_row)
    assert_selection_count(driver, 1)
    driver.step("detaching the selected occurrence while preserving the original group alias")
    driver.button("Dissocier")
    remaining = first_exact + "/ancestor::*[contains(@class,'identity-map-group')][1]"
    wait_alias(driver, remaining, first)
    detached_alias = alias_value(driver, second, not_alias=first)
    check("detaching one mention did not prepare a distinct pseudonym", detached_alias)
    driver.step("selecting the detached occurrence for recategorization")
    clear_map_selection(driver)
    driver.click(second_row)
    assert_selection_count(driver, 1)
    choose_option(driver, "//div[contains(@class,'identity-selection-actions')]//select/option[@value='location']")
    driver.button("Appliquer la catégorie")
    driver.locate("//pre[@aria-label='Texte original du document']//mark[@title='Lieu' and normalize-space(.)='repère']")
    driver.step("removing the recategorized synthetic occurrence")
    driver.click(second + "//button[starts-with(@aria-label,'Supprimer l’ajout')]")
    check("manual noise still in map", not driver.optional(second + "//button[contains(@class,'identity-map-mention')]"))

    driver.step("adding adjacent synthetic fragments through the map search")
    # Manual selection in the source is already covered above. Seed this
    # separate merge scenario through the real map search controls, so it
    # does not depend on a JS Range surviving scroll and source rerenders.
    add_person_mentions_from_map(driver, ("motif", "central"))
    driver.step("selecting both prepared adjacent mentions for the merge")
    clear_map_selection(driver)
    driver.click(mention_row("motif"))
    assert_selection_count(driver, 1)
    driver.control_click(mention_row("central"))
    assert_selection_count(driver, 2)
    driver.step("merging the selected fragments and checking the prepared replacement")
    driver.button("Fusionner les fragments")
    # The merged span is a structural edit, not an individually added mention.
    # Leaving the manual-only filter active hides the row even after Rust has
    # prepared the exact replacement successfully.
    choose_option(driver, "//section[contains(@class,'identity-map')]//select/option[@value='all']")
    fused = mention_group("motif central")
    fused_alias = alias_value(driver, fused)
    fused_replacement = emitted_alias(driver, mention_row("motif central"))
    check("merged span has no exact replacement", fused_replacement != "motif central")

    driver.step("opening a pending identity decision directly from its status on the map")
    pending = "//button[@data-decision-key and normalize-space(.)='À décider']"
    pending_camille = mention_group("Camille") + pending
    driver.click(pending_camille if driver.optional(pending_camille) else pending)
    inline = "//*[@id='review-inline-decision']"
    driver.locate(inline + "//button[starts-with(normalize-space(.),'Associer à une identité existante')]")
    driver.locate(inline + "//button[starts-with(normalize-space(.),'Créer une nouvelle identité')]")
    driver.step("masking only the eligible unresolved person mentions")
    batch = "//button[contains(@class,'identity-neutral-batch')]"
    neutral_label = re.search(r"\(([1-9]\d*)\)", driver.text(batch))
    check("the synthetic study did not exercise an eligible unresolved person", neutral_label)
    neutral_count = int(neutral_label.group(1))
    clear_map_selection(driver)
    expand_map_occurrences(driver)
    before_mask = driver.script(MAP_OCCURRENCE_STATE + "return result;")
    eligible = set()
    for key in before_mask["pending"]:
        driver.click(f"//button[@data-decision-key={literal(key)}]")
        if driver.optional(inline + "//button[normalize-space(.)='Masquer sans attribuer d’identité']"):
            eligible.add(key)
    check("visible per-occurrence neutral actions disagree with the batch count",
          len(eligible) == neutral_count and len(before_mask["pending"]) == len(set(before_mask["pending"])))

    driver.click(batch)
    def read_neutral_mask():
        after = driver.wait_for(MAP_OCCURRENCE_STATE + """
            return result && arguments[0].every(key => result.active[key]) ? result : null;
        """, "one prepared neutral marker per eligible occurrence", sorted(eligible))
        active = after["active"]
        old_active = {key: value for key, value in active.items() if key not in eligible}
        check("batch masking changed a non-eligible occurrence",
              old_active == before_mask["active"]
              and set(after["pending"]) == set(before_mask["pending"]) - eligible
              and set(after["rows"]) == set(before_mask["rows"]))
        added = {key: neutral_marker(active[key]) for key in eligible}
        baseline = neutral_markers_by_occurrence(before_mask["active"])
        existing = neutral_markers_by_occurrence(old_active)
        check("neutral masking reused an alias across independent ambiguous occurrences",
              len(added) == neutral_count and len(set(added.values())) == neutral_count
              and not set(added.values()).intersection(baseline.values()) and not driver.optional(batch))
        check("batch masking changed pre-existing neutral markers", existing == baseline)
        return baseline | added

    expand_map_occurrences(driver)
    expected_neutral = read_neutral_mask()
    synthetic_source = driver.script(
        """return document.querySelector('pre[aria-label="Texte original du document"]').textContent;"""
    ).encode("utf-8")
    heading_key = "9:14"
    check("unexpected synthetic heading or offsets", synthetic_source[:14] == b"FICHE DE SUIVI")
    check("the synthetic heading was already masked before adding its anchor",
          heading_key not in expected_neutral)
    # Keep one verified multi-drop in the producing revision. Use a fresh
    # synthetic control word so the earlier removal test still preserves "repère".
    driver.step("preparing a separate synthetic destination for the producing drag")
    choose_option(driver, "//section[contains(@class,'identity-map')]//select/option[@value='manual']")
    clear_map_selection(driver)
    add_person_mentions_from_map(driver, ("suivi",))
    producing_row = mention_row("suivi")
    producing_group = mention_group("suivi")
    producing_alias = alias_value(driver, producing_group)
    producing_rendered = emitted_alias(driver, producing_row)
    choose_option(driver, "//section[contains(@class,'identity-map')]//select/option[@value='all']")
    expand_map_occurrences(driver)
    post_anchor = driver.wait_for(MAP_OCCURRENCE_STATE + """
        return result?.active[arguments[0]] ? result.active : null;
    """, "guard preparation for synthetic heading SUIVI after the manual anchor", heading_key)
    post_anchor_neutral = neutral_markers_by_occurrence(post_anchor)
    heading_marker = post_anchor_neutral.get(heading_key)
    check("adding the lowercase anchor did not introduce exactly the expected neutral heading mask",
          heading_marker and heading_marker not in expected_neutral.values()
          and post_anchor_neutral == expected_neutral | {heading_key: heading_marker})
    expected_neutral = post_anchor_neutral
    print("Native neutral causal evidence: synthetic SUIVI [9,14) first masked after adding the lowercase "
          "Personne anchor, before drag; all 31 previous markers unchanged.", flush=True)
    check("producing drag fixture must begin with distinct aliases", alias_value(driver, group) != producing_alias)
    clear_map_selection(driver)
    driver.click(first_exact)
    expand_pair_for_selection(driver, group, other_exact)
    driver.control_click(other_exact)
    assert_selection_count(driver, 2)
    driver.step("dragging both selected occurrences into the producing revision")
    driver.drag(first_exact, producing_row)
    wait_folded_alias(driver, group, producing_alias)
    producing_moved = emitted_alias(driver, first_exact)
    check("producing drag did not preserve the exact destination alias",
          emitted_alias(driver, producing_row) == producing_rendered)
    check("producing drag reused a reverse key for a different source spelling",
          producing_moved != producing_rendered)
    choose_option(driver, "//section[contains(@class,'identity-map')]//select/option[@value='all']")
    observed = driver.script(MEASURE, study["lines"][0]["text"])
    check("direct actions corrupted the original", observed and observed["text"] == fixture_text)
    print("Native identity study, after direct actions: " + json.dumps(
        {**totals(study, observed), "webdriver_actions": driver.actions - before,
         "single_drag_actions": single_drag_actions, "selected_multi_drag_actions": multi_drag_actions,
         "direct_group_actions_including_selection": direct_group_actions,
         "neutral_replacements": neutral_count}, sort_keys=True))
    accepted = driver.script(
        '''return document.querySelector('pre[aria-label="Texte original du document"]').textContent;'''
    )
    expand_map_occurrences(driver)
    producing_map_snapshot = driver.script(MAP_OCCURRENCE_STATE + "return result;")
    check("diagnostic: producing identity map unavailable", producing_map_snapshot is not None)
    producing_map_neutral = neutral_markers_by_occurrence(producing_map_snapshot["active"])
    check("later edits changed the exact post-anchor neutral replacements", producing_map_neutral == expected_neutral)
    print("Native neutral map evidence: " + json.dumps({
        "before_later_edits": len(expected_neutral),
        "at_export": len(producing_map_neutral),
        "missing_keys": len(expected_neutral.keys() - producing_map_neutral.keys()),
        "extra_keys": len(producing_map_neutral.keys() - expected_neutral.keys()),
        "changed_values_at_same_keys": sum(expected_neutral[k] != producing_map_neutral[k]
            for k in expected_neutral.keys() & producing_map_neutral.keys()),
        "missing_source_keys": sorted(expected_neutral.keys() - producing_map_neutral.keys()),
        "extra_source_keys": sorted(producing_map_neutral.keys() - expected_neutral.keys()),
        "changed_source_keys": sorted(k for k in expected_neutral.keys() & producing_map_neutral.keys()
            if expected_neutral[k] != producing_map_neutral[k]),
    }, sort_keys=True), flush=True)
    output, projection = save(driver, exe, export)
    output_text = output.decode("utf-8-sig")
    check("merged replacement is inconsistent between the map and export",
          fused_replacement in projection and fused_replacement in output_text
          and "motif central" not in projection and "motif central" not in output_text)
    check("reference wording has been altered", "son père" in projection and "DEMO-2031" in output_text
          and "repère" in projection and "repère" in output_text)
    for result in (projection, output_text):
        check("producing drag was not written with the selected destination and both moved spellings",
              f"Le {producing_moved} reste à relire." in result
              and f"Relire le {producing_moved}." in result
              and f"repère de {producing_rendered}." in result)
    expected_order = [value for _, value in sorted(expected_neutral.items(),
                                                     key=lambda item: int(item[0].split(":")[0]))]
    for label, result in (("preview", projection), ("file", output_text)):
        actual = NEUTRAL_MARKER.findall(result)
        print("Native neutral " + label + " evidence: " + json.dumps({
            "expected_total": len(expected_order), "actual_total": len(actual),
            "actual_distinct": len(set(actual)),
            "missing_expected": len(set(expected_order) - set(actual)),
            "unexpected": len(set(actual) - set(expected_order)),
            "same_order": actual == expected_order, "same_multiset": sorted(actual) == sorted(expected_order),
            "absent_prepared_keys": sorted(k for k, v in producing_map_neutral.items() if v not in actual),
            "actual_source_key_order": [{v: k for k, v in producing_map_neutral.items()}.get(v, "extra")
                for v in actual],
            "same_as_producing_map_order": actual == [v for k, v in
                sorted(producing_map_neutral.items(), key=lambda item: int(item[0].split(":")[0]))],
        }, sort_keys=True), flush=True)
    for result in (projection, output_text):
        check("active neutral markers differ by occurrence between the map and export",
              NEUTRAL_MARKER.findall(result) == expected_order)
    driver.step("restarting the application and reopening the direct-study mapping")
    old_pids = process_ids(exe)
    check("direct-study staged executable process was not observed", old_pids)
    driver.stop()
    for _ in range(80):
        if not (old_pids & process_ids(exe)):
            break
        time.sleep(.25)
    else:
        raise Failure("old direct-study native process did not close")
    driver.start(exe)
    driver.click("//button[@aria-label=" + literal(case_name) + "]")
    new_pids = process_ids(exe)
    check("direct-study application did not restart into a new native process",
          new_pids and not (old_pids & new_pids))
    driver.button("Documents")
    history = f"//li[contains(@class,'result-card')][.//p[contains(.,{literal(export.name)})]]"
    driver.click(history + "//button[normalize-space(.)='Modifier les mappings']")
    driver.locate("//section[contains(@class,'identity-map')]")
    check("direct-study reopen changed the accepted source", driver.script(
        """return document.querySelector('pre[aria-label="Texte original du document"]').textContent;"""
    ) == accepted)
    wait_alias(driver, fused, fused_alias)
    check("historical review changed the merged span replacement",
          emitted_alias(driver, mention_row("motif central")) == fused_replacement)
    wait_folded_alias(driver, group, producing_alias)
    check("historical review did not retain the producing drag and destination spelling",
          emitted_alias(driver, first_exact) == producing_moved
          and emitted_alias(driver, producing_row) == producing_rendered)
    expand_map_occurrences(driver)
    reopened_neutral = driver.wait_for(MAP_OCCURRENCE_STATE + """
        return result && arguments[0].every(key => result.active[key]) ? result.active : null;
    """, "persisted neutral markers after restart", sorted(expected_neutral))
    check("historical review changed a neutral mask or introduced another",
          neutral_markers_by_occurrence(reopened_neutral) == expected_neutral)
    check("direct-study reopen changed the exported Markdown file", export.read_bytes() == output)
    driver.button("Annuler la revue")
    driver.step("restoring the edited Markdown exactly after application restart")
    driver.button("Restaurer une réponse")
    choose_option(driver, "//select[@id='restoration-export']/option[contains(., " + literal(export.name) + ")]")
    check("direct-study restoration did not select the historical export", export.name in driver.script(
        "return document.querySelector('#restoration-export').selectedOptions[0].textContent"
    ))
    text_field = "//textarea[@id='llm-response']"
    install_restore_trace(driver)
    restored_projection = qualify_restoration(driver, text_field, export.name, projection, accepted)
    restored_file = qualify_restoration(driver, text_field, export.name + " (written Markdown)",
                                        output.decode("utf-8"), accepted)
    check("reviewed batch projection or Markdown did not restore exactly",
          restored_projection["passed"] and restored_file["passed"]
          and (restored_file["operationId"], restored_file["revisionId"])
          == (restored_projection["operationId"], restored_projection["revisionId"]))
    print("PASS: native single/multiple drags, direct grouping, Markdown, full process restart and exact restoration", flush=True)



def install_restore_trace(driver):
    # Synthetic test only: inspect the actual IPC using a copy of the response.
    check("passive restoration trace could not be installed", driver.script("""
        if (window.__syntheticRestoreTrace) return true;
        const endpoint = window.__TAURI_INTERNALS__.convertFileSrc('deanonymize_text', 'ipc');
        const original = window.fetch;
        const records = [];
        window.__syntheticRestoreTrace = records;
        window.fetch = function(url, options) {
            if (String(url) !== endpoint || options?.method !== 'POST')
                return original.apply(this, arguments);
            const payload = JSON.parse(options.body);
            const item = {text: payload.text, target: payload.target};
            records.push(item);
            return original.apply(this, arguments).then(response => {
                response.clone().json().then(result => {
                    item.result = result;
                    item.status = response.headers.get('Tauri-Response');
                    item.complete = true;
                }, () => { item.complete = true; item.status = 'unreadable'; });
                return response;
            });
        };
        return true;
    """))


def exact_text_evidence(expected, observed):
    if not isinstance(observed, str):
        return {"exact": False, "observed": "unavailable"}
    first = next((i for i, (left, right) in enumerate(zip(expected, observed))
                  if left != right), min(len(expected), len(observed)))

    def point(text):
        return f"U+{ord(text[first]):04X}" if first < len(text) else "END"

    return {
        "exact": expected == observed,
        "expected_bytes": len(expected.encode("utf-8")),
        "observed_bytes": len(observed.encode("utf-8")),
        "expected_cr_lf": (expected.count("\r"), expected.count("\n")),
        "observed_cr_lf": (observed.count("\r"), observed.count("\n")),
        "first_difference": None if expected == observed else {
            "codepoint_offset": first, "utf8_offset": len(expected[:first].encode("utf-8")),
            "expected": point(expected), "observed": point(observed),
        },
    }


def qualify_restoration(driver, text_field, filename, projection, accepted):
    read_value = "return document.querySelector('#llm-response').value;"
    operation = driver.script("return document.querySelector('#restoration-export').value;")
    check("restoration did not bind an explicit export operation", operation)
    erase = "//section[contains(@class,'restore-panel')]//button[normalize-space(.)='Effacer']"
    if driver.script(read_value):
        driver.click(erase)
    check("the visible Effacer action did not clear the textarea", driver.script(read_value) == "")
    driver.script("window.__syntheticRestoreTrace.length = 0;")
    paste_synthetic_restoration(driver, text_field, projection)
    readback = driver.script(read_value)

    def trace(label, value):
        snapshot = None
        for _ in range(80 if value else 1):
            snapshot = driver.script("""
                const element = document.querySelector('[aria-label="Texte restauré"]');
                const records = window.__syntheticRestoreTrace;
                const current = [...records].reverse().find(item => item.target?.operationId === arguments[0]
                    && item.text === arguments[1]);
                return {record: current ?? null, displayed: element?.textContent,
                        busy: element?.getAttribute('aria-busy') === 'true',
                        requests: records.length,
                        last: records.at(-1) ? {text: records.at(-1).text, target: records.at(-1).target} : null};
            """, operation, projection)
            if snapshot["record"] and snapshot["record"].get("complete") and not snapshot["busy"]:
                break
            time.sleep(.2)
        record = snapshot["record"] or {}
        result = record.get("result")
        result = result if isinstance(result, dict) else {}
        target = (record or snapshot["last"] or {}).get("target") or {}
        segments = result.get("segments")
        joined = "".join(part["text"] for part in segments) if isinstance(segments, list) else None
        evidence = {
            "input": exact_text_evidence(projection, value),
            "sent": exact_text_evidence(projection, (record or snapshot["last"] or {}).get("text")),
            "rust_plain": exact_text_evidence(accepted, result.get("plain_text")),
            "rust_segments": exact_text_evidence(accepted, joined),
            "react": exact_text_evidence(accepted, snapshot["displayed"]),
            "ipc_status": record.get("status"), "ipc_requests": snapshot["requests"],
            "selected_operation": operation, "target": target, "export": filename,
        }
        print("Native restore " + label + ": " + json.dumps(evidence, sort_keys=True), flush=True)
        return {
            "operationId": target.get("operationId"), "revisionId": target.get("revisionId"),
            "passed": record.get("complete") and record.get("status") == "ok"
                and target.get("operationId") == operation and bool(target.get("revisionId"))
                and not snapshot["busy"]
                and all(evidence[key]["exact"] for key in ("input", "sent", "rust_plain", "rust_segments", "react")),
        }

    return trace("native paste", readback)


def paste_synthetic_restoration(driver, xpath, text):
    # The only clipboard we overwrite is the disposable hosted Windows runner.
    check("synthetic clipboard exercise requires a hosted Windows runner",
          os.name == "nt" and os.environ.get("GITHUB_ACTIONS") == "true"
          and os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted")
    subprocess.run(["powershell.exe", "-NoProfile", "-NonInteractive", "-STA", "-Command", r"""
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms
[Console]::InputEncoding = [System.Text.UTF8Encoding]::new($false, $true)
$exact = [Console]::In.ReadToEnd()
if (!$exact) { throw 'Synthetic paste fixture is empty' }
[System.Windows.Forms.Clipboard]::SetText($exact, [System.Windows.Forms.TextDataFormat]::UnicodeText)
if (![String]::Equals($exact,
    [System.Windows.Forms.Clipboard]::GetText([System.Windows.Forms.TextDataFormat]::UnicodeText),
    [StringComparison]::Ordinal)) { throw 'Synthetic clipboard readback differs' }
"""], input=text.encode("utf-8"), stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                   check=True, timeout=10)
    driver.click(xpath)
    check("restoration textarea does not have focus", driver.script(
        "return document.activeElement === document.querySelector('#llm-response');"))
    driver.cmd(driver.session + "/actions", {"actions": [
        {"type": "key", "id": "keyboard", "actions": [
            {"type": "keyDown", "value": "\ue009"},
            {"type": "keyDown", "value": "v"}, {"type": "keyUp", "value": "v"},
            {"type": "keyUp", "value": "\ue009"},
        ]},
    ]})
    driver.actions += 1


FORM = "//form[contains(@class,'review-selection-action')]"


def literal(value):
    # XPath 1.0 supports quotes but no backslash escapes.
    if "'" not in value:
        return "'" + value + "'"
    if '"' not in value:
        return '"' + value + '"'
    return "concat(" + ", \"'\", ".join("'" + part + "'" for part in value.split("'")) + ")"


def choose_option(driver, xpath):
    # Scroll the actual select, not its popup option (which has no DOM box).
    select = driver.locate(f"({xpath})/parent::select")
    driver.scroll_to(select)
    option = driver.cmd(driver.session + "/element", {"using": "xpath", "value": xpath})[W3C_ELEMENT_FIELD]
    driver.cmd(f"{driver.session}/element/{option}/click", {})
    driver.actions += 1


def source_mention(driver, mention):
    selected = driver.script("""
        const source = document.querySelector('pre[aria-label="Texte original du document"]');
        if (!source) return null;
        const walker = document.createTreeWalker(source, NodeFilter.SHOW_TEXT);
        let node;
        while ((node = walker.nextNode())) {
            const offset = node.textContent.indexOf(arguments[0]);
            if (offset >= 0 && !node.parentElement.closest('mark')) {
                const range = document.createRange();
                range.setStart(node, offset);
                range.setEnd(node, offset + arguments[0].length);
                range.getBoundingClientRect(); // ensure geometry is computed in the actual WebView
                const selection = window.getSelection();
                selection.removeAllRanges();
                selection.addRange(range);
                const pane = source.closest('.review-document-scroll');
                const rect = range.getBoundingClientRect();
                pane.scrollTop += rect.top - pane.getBoundingClientRect().top - 12;
                source.dispatchEvent(new MouseEvent('mouseup', {bubbles:true}));
                return selection.toString();
            }
        }
        return null;
    """, mention)
    check("manual anchor is not available in the original source", selected == mention)
    driver.locate(FORM + "//strong[normalize-space(.)=" + literal(mention) + "]")
    check("manual selection did not default to Personne", driver.script(
        "return document.querySelector('.review-selection-action select').value;"
    ) == "person")


def in_source_view(driver, mention):
    return driver.script("""
        const pane = document.querySelector('.review-document-scroll');
        const mark = [...pane.querySelectorAll('pre mark[data-mention]')]
          .find(node => node.textContent === arguments[0]);
        if (!mark) return false;
        const part = mark.getBoundingClientRect(), box = pane.getBoundingClientRect();
        return part.top >= box.top && part.bottom <= box.bottom;
    """, mention)


def click_add(driver):
    driver.click(FORM + "//button[normalize-space(.)='Ajouter cette mention']")


def add_person_mentions_from_map(driver, mentions):
    toggle = "//section[contains(@class,'identity-map')]//button[normalize-space(.)='Ajouter une mention']"
    panel = "//div[contains(@class,'identity-map-add')]"
    search = panel + "//input[@type='text' or not(@type)]"
    driver.click(toggle)
    choose_option(driver, panel + "//select/option[@value='person']")
    for mention in mentions:
        driver.step(f"finding and adding the synthetic {mention} span through the map")
        driver.click(search)
        driver.type(search, "\ue009a\ue000" + mention)
        check("map search did not receive the exact synthetic term", driver.script(
            "return document.querySelector('.identity-map-add label input')?.value === arguments[0];",
            mention,
        ))
        hit = (panel + "//ul[contains(@class,'identity-map-hits')]//button[.//mark[normalize-space(.)="
               + literal(mention) + "]]")
        driver.locate(hit)
        check("expected one free occurrence of the synthetic fragment", driver.script("""
            const hits = document.evaluate(arguments[0], document, null,
                XPathResult.ORDERED_NODE_SNAPSHOT_TYPE, null);
            return hits.snapshotLength === 1;
        """, hit))
        driver.click(hit)
        alias_value(driver, mention_group(mention))
        driver.locate("//pre[@aria-label='Texte original du document']//mark[@title='Personne'"
                      + " and normalize-space(.)=" + literal(mention) + "]")
    driver.click(toggle)
    check("the map add panel did not close", not driver.optional(panel))


def mention_row(mention):
    return ("//button[contains(@class,'identity-map-mention')][.//span[normalize-space(.)="
            + literal(mention) + "]]")


def mention_group(mention):
    return mention_row(mention) + "/ancestor::*[contains(@class,'identity-map-group')][1]"


def alias_value(driver, group, not_alias=None):
    alias = (group + "[@data-export-state='active']//button[contains(@class,'identity-map-alias')]"
             + "//*[starts-with(@id,'identity-replacement-')]")
    if not_alias:
        alias += "[normalize-space(.)!=" + literal(not_alias) + "]"
    return driver.text(alias)


def emitted_alias(driver, row):
    # The canonical identity label is not a literal replacement. The map
    # publishes the actual Rust-prepared spelling in the occurrence tooltip;
    # e.g. a one-word lowercase source can emit a hyphenated lowercase name.
    element = {W3C_ELEMENT_FIELD: driver.locate(row)}
    emitted = driver.script("""
        const title = arguments[0].title;
        const split = title.lastIndexOf(' → ');
        return split >= 0 ? title.slice(split + 3) : null;
    """, element)
    check("no exact prepared replacement on synthetic mention", emitted)
    return emitted



NEUTRAL_MARKER = re.compile(r"\[IDENTITE_A_VERIFIER_[0-9a-f]{16}\]", re.I)

# Return only synthetic data to the test process, never to the job log.
MAP_OCCURRENCE_STATE = """
    const map = document.querySelector('.identity-map');
    const result = map ? {
        pending: [...map.querySelectorAll('button[data-decision-key]')].map(button => button.dataset.decisionKey),
        rows: [...map.querySelectorAll('[data-mention-key]')].map(row => row.dataset.mentionKey),
        active: Object.fromEntries([...map.querySelectorAll('[data-export-state=active] [data-mention-key]')]
            .map(row => [row.dataset.mentionKey, row.title.split(' → ').at(-1)])),
    } : null;
"""


def neutral_marker(value):
    markers = NEUTRAL_MARKER.findall(value)
    check("missing or multiple neutral markers for a prepared occurrence", len(markers) == 1)
    return markers[0]


def neutral_markers_by_occurrence(active):
    return {key: neutral_marker(value) for key, value in active.items() if NEUTRAL_MARKER.search(value)}


def expand_map_occurrences(driver):
    # Use real controls, never increase the display limit through the bridge.
    # The frozen input has fewer than 60 rows, but groups can be folded.
    map_graph = "//*[contains(@class,'identity-map-graph')]"
    more = "//section[contains(@class,'identity-map')]//button[starts-with(normalize-space(.),'Voir davantage')]"
    folded = map_graph + "//button[@aria-expanded='false' and contains(@aria-label,'occurrences')]"
    for _ in range(60):
        if driver.optional(more):
            driver.click(more)
        elif driver.optional(folded):
            driver.click(folded)
        else:
            return
    raise Failure("could not expand the synthetic occurrence map")

def clear_map_selection(driver):
    clear = "//button[normalize-space(.)='Désélectionner']"
    if driver.optional(clear):
        driver.click(clear)


def assert_selection_count(driver, count):
    driver.locate(f"//*[@aria-label='Actions sur les mentions sélectionnées']/strong[starts-with(normalize-space(.),'{count} ')]")


def expand_pair_for_selection(driver, group, second_occurrence):
    # A click in the original temporarily reveals its occurrence in the map.
    # Selecting the first map row clears that source focus and folds it again.
    # After selecting the first row, use the actual ×2 control if still folded.
    if not driver.optional(second_occurrence):
        driver.click(group + "//button[contains(@aria-label,'2 occurrences') and @aria-expanded='false']")
    driver.locate(second_occurrence)
    assert_selection_count(driver, 1)


def wait_alias(driver, group, expected):
    driver.locate(group + f"//*[@id[starts-with(.,'identity-replacement-')] and normalize-space(.)={literal(expected)}]")


def wait_shared_prepared_alias(driver, left, right, expected):
    # The canonical label alone cannot prove that two occurrences share an
    # identity. Compare the owner keys but never print either key or alias.
    query = """
        const row = value => document.evaluate(value, document, null,
            XPathResult.FIRST_ORDERED_NODE_TYPE, null).singleNodeValue;
        const [left, right] = [arguments[0], arguments[1]].map(row);
        const first = left?.closest('.identity-map-group');
        const second = right?.closest('.identity-map-group');
        const owner = first?.dataset.identityOwner;
        const label = group => group?.querySelector(
          '.identity-map-alias [id^="identity-replacement-"]')?.textContent.trim();
        return {
            left: !!left, right: !!right,
            sameOwner: !!owner && owner === second?.dataset.identityOwner,
            leftPrepared: first?.dataset.exportState === 'active' && label(first) === arguments[2],
            rightPrepared: second?.dataset.exportState === 'active' && label(second) === arguments[2],
        };
    """
    for _ in range(120):
        observed = driver.script(query, left, right, expected)
        if all(observed.values()):
            return
        time.sleep(.2)
    raise Failure("shared prepared alias not observed: " + json.dumps(observed, sort_keys=True))


def wait_folded_alias(driver, group, expected):
    driver.locate(group + "//button[contains(@aria-label,'2 occurrences')]")
    wait_alias(driver, group, expected)


def set_alias(driver, group, alias):
    driver.click(group + "//button[starts-with(@aria-label,'Modifier le pseudonyme')]")
    editor = group + "//input[@aria-label='Nouveau pseudonyme']"

    def exact_input(expected):
        return driver.script(
            "return arguments[0].value === arguments[1];",
            {W3C_ELEMENT_FIELD: driver.locate(editor)}, expected,
        )

    # Diagnose the legacy WebDriver clear/type sequence without submitting
    # a concatenated or stale value to Rust. The fallback uses real input
    # events in the React-controlled field, not a script-set DOM value.
    driver.clear(editor)
    cleared = exact_input("")
    driver.type(editor, alias)
    exact = exact_input(alias)
    print("WebView2 alias input: " + json.dumps(
        {"legacy_clear_empty": cleared, "legacy_typed_exact": exact}, sort_keys=True,
    ), flush=True)
    if not exact:
        driver.click(editor)
        driver.type(editor, "\ue009a\ue000" + alias)
        check("native Select All/type did not replace the alias input", exact_input(alias))
        print("WebView2 alias input: native Select All/type readback exact", flush=True)

    driver.click(group + "//button[normalize-space(.)='Valider']")
    # A local label can echo the proposal before Rust prepares it. Require
    # an active group for the exact proposed alias, or an explicit rejection.
    active = (group + "[@data-export-state='active']//button[contains(@class,'identity-map-alias')]"
              + "//*[starts-with(@id,'identity-replacement-') and normalize-space(.)=" + literal(alias) + "]")
    outcome = driver.wait_for("""
        const active = document.evaluate(arguments[0], document, null,
            XPathResult.FIRST_ORDERED_NODE_TYPE, null).singleNodeValue;
        if (active?.getClientRects().length) return 'prepared';
        const alert = document.querySelector('.review-action-bar [role=alert]');
        if (!alert?.getClientRects().length) return null;
        const text = alert.textContent;
        const reasons = [
            ['invalid_review', 'Sélectionnez des passages complets'],
            ['integrity', 'La vérification du résultat a échoué'],
            ['identity_conflict', 'Une substitution contredit une identité'],
            ['pseudonym_collision', 'Le texte contient déjà un pseudonyme'],
            ['unmasked_critical', 'Un identifiant sensible resterait en clair'],
            ['unmasked_sensitive', 'Un passage sensible resterait en clair'],
            ['identifier_review_required', 'Choisissez une action pour chaque passage'],
            ['busy', 'Une opération est déjà en cours'],
        ];
        return reasons.find(([, prefix]) => text.includes(prefix))?.[0] ?? 'unclassified';
    """, "Rust preparation of the edited alias", active)
    check("Rust rejected the edited alias after exact native input (" + outcome + ")", outcome == "prepared")


def save(driver, exe, destination):
    driver.button("Aperçu avant export")
    driver.locate("//pre[@aria-label='Texte pseudonymisé']")
    projection = driver.script(
        '''return document.querySelector('pre[aria-label="Texte pseudonymisé"]').textContent;'''
    )
    check("approved text projection is unavailable", projection and "gabarit" not in projection)
    choose_option(driver, "//form[@id='review-export']//select/option[@value='md']")
    check("duplicate synthetic destination", not destination.exists())
    driver.dialog(exe, "//button[normalize-space(.)='Exporter en Markdown']",
                  "Enregistrer le document pseudonymisé / Save pseudonymized document", destination, save=True)
    driver.wait_for("""
        const success = [...document.querySelectorAll('[role=status]')].some(
            n => n.textContent.includes('Fichier Markdown exporté.')
        );
        const expected = [...document.querySelectorAll('.case-history .export-path')].some(
            n => n.textContent.trim().split(/[\\\\/]/).at(-1) === arguments[0]
        );
        return success && expected && !!document.querySelector('.case-history .history-status.published');
    """, "successful publication at the requested Markdown destination", destination.name)
    driver.locate("//button[normalize-space(.)='Nouveau document']")
    check("native Markdown export not created", destination.is_file())
    return destination.read_bytes(), projection


def verify_export(source, emitted):
    content = source.decode("utf-8-sig")
    check("prepared occurrence spelling not emitted exactly twice", content.count(emitted) == 2)
    check("export retains originals or loses business anchors", "gabarit" not in content.lower()
          and "Lila Verne" not in content and "321" in content and "repère" in content)


def process_ids(exe):
    env = dict(os.environ, PSEUDOCRAFT_TEST_EXACT_EXE=str(exe))
    # No matching process is a successful empty enumeration. An inspection
    # error must still fail; it is not evidence that the old process closed.
    out = subprocess.check_output(
        ["powershell.exe", "-NoProfile", "-Command", r"""
$ErrorActionPreference = 'Stop'
$target = $env:PSEUDOCRAFT_TEST_EXACT_EXE
if ([string]::IsNullOrWhiteSpace($target) -or ![IO.Path]::IsPathRooted($target) -or
    ![IO.File]::Exists($target)) { throw 'Exact executable is unavailable for inspection' }
$name = [IO.Path]::GetFileNameWithoutExtension($target)
foreach ($p in [Diagnostics.Process]::GetProcessesByName($name)) {
    try {
        try {
            $actual = $p.MainModule.FileName
        } catch {
            if ($p.HasExited) { continue }
            throw
        }
        if ([string]::IsNullOrWhiteSpace($actual)) {
            if ($p.HasExited) { continue }
            throw 'Live process executable path cannot be inspected'
        }
        if ($actual -ieq $target) { $p.Id }
    } finally { $p.Dispose() }
}
"""],
        env=env, stderr=subprocess.DEVNULL, timeout=10,
    )
    return {int(line) for line in out.decode("ascii").splitlines() if line.strip()}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("application", "driver", "work", "fixture"):
        parser.add_argument("--" + name, type=Path, required=True)
    parser.add_argument("--identity-study", choices=["measure", "direct"])
    parser.add_argument("--local-screenshots", action="store_true", help="save the synthetic direct-study map before and after the drag to the local work directory")
    args = parser.parse_args()
    if args.local_screenshots and args.identity_study != "direct":
        parser.error("--local-screenshots requires --identity-study direct")
    if os.name != "nt":
        parser.error("requires a real Windows interactive desktop")
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    controller = Driver(f"http://127.0.0.1:{port}")
    with subprocess.Popen([str(args.driver.resolve()), f"--port={port}", "--allowed-ips=127.0.0.1"],
                          stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL) as gateway:
        try:
            for _ in range(80):
                if gateway.poll() is not None:
                    raise Failure("EdgeDriver exited before startup")
                try:
                    if controller.cmd("/status", timeout=1)["ready"]:
                        break
                except (Failure, OSError, KeyError, ValueError):
                    pass
                time.sleep(.2)
            else:
                raise Failure("WebDriver status unavailable")
            run(args, controller)
        except (Failure, OSError, KeyError, ValueError, subprocess.SubprocessError) as err:
            # Do not publish documents, host paths, or raw driver responses.
            detail = str(err) if isinstance(err, Failure) else type(err).__name__
            parser.exit(1, f"Real Windows WebView2 qualification failed during {controller.stage}: {detail}\n")
        finally:
            if controller.session:
                try:
                    controller.cmd(controller.session, method="DELETE", timeout=8)
                except (Failure, OSError, KeyError, ValueError):
                    pass
            if gateway.poll() is None:
                gateway.terminate()


if __name__ == "__main__":
    main()
