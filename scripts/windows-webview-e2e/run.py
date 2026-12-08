#!/usr/bin/env python3
"""Real staged Tauri/WebView2 smoke, with native Windows dialogs and no mock IPC."""
from __future__ import annotations

import argparse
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

KEY = "element-6066-11e4-a52e-4f735466cecf"
PIN = "c22ae01cab3a79737a8b9c87f15d6166badb2ac2ae697dfe9dddeaaaa858df33"


class Failure(Exception):
    pass


class Driver:
    def __init__(self, base: str):
        self.base, self.session = base, ""
        self.actions = 0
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
                return node[KEY]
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
              visible_alert: [...document.querySelectorAll('[role=alert]')].some(n => n.getClientRects().length),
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
        element = {KEY: self.locate(xpath)}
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

    def click(self, xpath):
        self.cmd(f"{self.session}/element/{self.locate(xpath)}/click", {})
        self.actions += 1

    def button(self, text):
        self.click(f"//button[normalize-space(.)='{text}']")

    def type(self, xpath, text):
        self.cmd(f"{self.session}/element/{self.locate(xpath)}/value", {"text": text})
        self.actions += 1

    def dialog(self, exe, button_xpath, title, path):
        # Native Win32 dialog driver runs outside the WebView, armed before click in case
        # the WebDriver's click waits for the application's modal dialog.
        with subprocess.Popen([
            "powershell.exe", "-NoProfile", "-STA", "-File",
            str(Path(__file__).with_name("native-dialog.ps1").resolve()),
            "-Application", str(exe), "-Title", title, "-Path", str(path),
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
    check("fixture SHA-256 mismatch", hashlib.sha256(fixture.read_bytes()).hexdigest() == PIN)
    doc = work / "synthetic-webview.pdf"
    doc.write_bytes(fixture.read_bytes())
    export = work / "synthetic-new.anon.md"
    case_name = "Windows identité synthétique" if args.identity_study else "Windows WebView2 synthetic"
    check("synthetic output path exists", not export.exists())

    print("WebView2: opening staged production release executable", flush=True)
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

    print("WebView2: opening synthetic PDF through native file picker", flush=True)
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
    driver.type(editor, "\ue009\ue010\ue000\n\n" + fixture_text)
    driver.button("Pseudonymiser le document")
    driver.locate("//section[contains(@class,'identity-map')]")

    if args.identity_study:
        observed = driver.script(MEASURE, study["lines"][0]["text"])
        check("synthetic identity fixture was altered before review", observed and observed["text"] == fixture_text)
        print("Native identity study, before manual edits: " + json.dumps(totals(study, observed), sort_keys=True))
        if args.identity_study == "measure":
            return
        study_direct(driver, study, fixture_text, exe, export)
        return

    email_mention = "service@exemple.invalid"
    email_group = mention_group(email_mention)
    field = driver.text(email_group + "[@data-export-state='active']//strong[starts-with(@id,'identity-replacement-')]")
    check("automatic email is missing a verified replacement", field and field != email_mention)
    driver.locate(email_group + "[@data-export-state='active']//*[contains(@class,'identity-map-connector')]/*[local-name()='svg']")

    print("WebView2: opening manual review and selecting end-of-document occurrences", flush=True)
    total = "return document.querySelector('.identity-map-totals')?.textContent"
    before = int(driver.script(total).strip().split()[0])
    source_mention(driver, "gabarit")
    print("WebView2: manual source-selection form displayed", flush=True)
    click_add(driver)
    print("WebView2: manual source-selection form submitted", flush=True)
    group = mention_group("gabarit")
    alias = alias_value(driver, group)
    check("Personne must have a concrete alias immediately", alias and not alias.startswith("Nouvelle identité"))
    print("WebView2: generated concrete alias displayed", flush=True)
    check("manual mention count did not increment", int(driver.script(total).strip().split()[0]) == before + 1)
    source_mention(driver, "gabarit")
    choose_option(driver, "(" + FORM + "//select)[2]/option[contains(normalize-space(.)," + literal(alias) + ")]")
    click_add(driver)
    driver.locate(group + "//button[contains(@aria-label,'2 occurrences')]")
    print("WebView2: second occurrence linked", flush=True)
    check("second occurrence was not registered", int(driver.script(total).strip().split()[0]) == before + 2)

    # An explicitly added harmless word can be excluded without losing the
    # already-associated manual mentions or ordinary business text.
    source_mention(driver, "repère")
    click_add(driver)
    disposable = mention_group("repère")
    driver.locate(disposable)
    check("independent addition missing", int(driver.script(total).strip().split()[0]) == before + 3)
    driver.click(disposable + "//button[starts-with(@aria-label,'Supprimer l’ajout')]")
    check("manual removal did not clear the added mention", int(driver.script(total).strip().split()[0]) == before + 2)
    # Regeneration, reassignment, then a different final concrete alias. The
    # association counters prove both ranges remain linked after these edits.
    driver.click(group + "//button[starts-with(@aria-label,'Générer un autre pseudonyme')]")
    generated = alias_value(driver, group, not_alias=alias)
    check("regenerated alias did not change", generated and generated != alias)
    set_alias(driver, group, "Alice Montrival")
    set_alias(driver, group, "Luc Valdepin")
    check("both occurrences should retain the edited alias", alias_value(driver, group) == "Luc Valdepin")
    driver.locate(group + "//button[contains(@aria-label,'2 occurrences')]")

    accepted = driver.script(
        '''return document.querySelector('pre[aria-label="Texte original du document"]').textContent;'''
    )
    old_bytes, old_projection = save(driver, exe, export)
    old_export_alias = verify_export(old_bytes, "Luc Valdepin")
    check("confirmed map value differs from preview or Markdown",
          field in old_projection and field in old_bytes.decode("utf-8-sig")
          and email_mention not in old_projection)
    check("source changed", hashlib.sha256(doc.read_bytes()).hexdigest() == PIN)
    original_pids = process_ids(exe)
    check("staged executable process was not observed", original_pids)
    driver.stop()
    for _ in range(80):
        if not (original_pids & process_ids(exe)):
            break
        time.sleep(.25)
    else:
        raise Failure("old native PseudoCraft process did not close")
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
    driver.locate(group + "//button[contains(@aria-label,'2 occurrences')]")
    check("history reopen reintroduced the removed manual mention", not driver.script(
        "return [...document.querySelectorAll('.identity-map-mention')].some(item => item.title === 'repère')"
    ))

    set_alias(driver, group, "Emma Brumeflor")
    export_v2 = work / "synthetic-v2.anon.md"
    new_bytes, new_projection = save(driver, exe, export_v2)
    new_export_alias = verify_export(new_bytes, "Emma Brumeflor")
    check("old Markdown export changed", export.read_bytes() == old_bytes)
    driver.button("Restaurer une réponse")
    text_field = "//textarea[@id='llm-response']"
    restored = "//div[@role='region' and @aria-label='Texte restauré']"
    for name, known_alias, projection in (
        (export.name, old_export_alias, old_projection),
        (export_v2.name, new_export_alias, new_projection),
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
        driver.clear(text_field)
        driver.type(text_field, projection)
        for _ in range(80):
            if driver.script('''
                const element = document.querySelector('[aria-label="Texte restauré"]');
                return element?.getAttribute('aria-busy') !== 'true' && element?.textContent === arguments[0];
            ''', accepted):
                break
            time.sleep(.2)
        else:
            raise Failure("historical projection did not restore exactly")
    print("PASS: native Tauri OCR, manual edits, Markdown, full process restart, history reopening and exact alias restoration", flush=True)


def study_direct(driver, study, fixture_text, exe, export):
    from identity_study import MEASURE, totals

    before = driver.actions
    source_mention(driver, "gabarit")
    click_add(driver)
    group = mention_group("gabarit")
    first = alias_value(driver, group)
    check("direct study initial manual identity missing", first and not first.startswith("Nouvelle identité"))
    source_mention(driver, "gabarit")
    choose_option(driver, "(" + FORM + "//select)[2]/option[contains(normalize-space(.)," + literal(first) + ")]")
    click_add(driver)
    driver.locate(group + "//button[contains(@aria-label,'2 occurrences')]")

    # A separate annotation allows both a real group-selection gesture and a
    # stable reversion without depending on which names GLiNER found initially.
    source_mention(driver, "repère")
    click_add(driver)
    second = mention_group("repère")
    driver.locate(second)
    driver.click(group + "//button[starts-with(@aria-label,'Sélectionner le groupe')]")
    check("select group missed occurrences", driver.text(
        "//*[@aria-label='Actions sur les mentions sélectionnées']/strong"
    ).startswith("2 "))
    # The unmodified click selects only the target row; Regrouper must use
    # its actual original-label search rather than a generated alias lookup.
    driver.click(second + "//button[contains(@class,'identity-map-mention')]")
    driver.button("Regrouper")
    driver.type("//div[contains(@class,'identity-target-picker')]//input[@type='search']", "gabarit")
    driver.click("//div[contains(@class,'identity-target-picker')]//button[.//strong[normalize-space(.)='gabarit']]")
    check("direct grouping emitted a different underlying alias", alias_value(driver, second) == first)

    driver.click(group + "//button[starts-with(@aria-label,'Renommer l’identité réelle')]")
    rename = "//input[@aria-label='Nom réel de l’identité']"
    driver.clear(rename)
    driver.type(rename, "Référent Alpha")
    driver.button("Valider")
    driver.locate(group + "//button[contains(@class,'identity-map-alias')]//strong[normalize-space(.)='Référent Alpha']")
    check("renaming the real identity changed its pseudonym", alias_value(driver, group) == first)

    driver.click(second + "//button[contains(@class,'identity-map-mention')]")
    driver.button("Dissocier")
    check("detaching one mention changed the other group's pseudonym", alias_value(driver, group) == first)
    driver.click(second + "//button[contains(@class,'identity-map-mention')]")
    choose_option(driver, "//div[contains(@class,'identity-selection-actions')]//select/option[@value='location']")
    driver.button("Appliquer la catégorie")
    driver.locate("//pre[@aria-label='Texte original du document']//mark[@title='Lieu' and normalize-space(.)='repère']")
    driver.click(second + "//button[starts-with(@aria-label,'Supprimer l’ajout')]")
    check("manual noise still in map", not driver.optional(second + "//button[contains(@class,'identity-map-mention')]"))

    for fragment in ("motif", "central"):
        source_mention(driver, fragment)
        click_add(driver)
        driver.locate(mention_group(fragment))
    fragment_row = "//button[contains(@class,'identity-map-mention')][.//span[normalize-space(.)="
    driver.click(fragment_row + literal("motif") + "]]")
    driver.control_click(fragment_row + literal("central") + "]]")
    driver.button("Fusionner les fragments")
    fused = mention_group("motif central")
    fused_alias = alias_value(driver, fused)
    check("merged span has no exact replacement", fused_alias and fused_alias != "motif central")

    observed = driver.script(MEASURE, study["lines"][0]["text"])
    check("direct actions corrupted the original", observed and observed["text"] == fixture_text)
    print("Native identity study, after direct actions: " + json.dumps(
        {**totals(study, observed), "webdriver_actions": driver.actions - before}, sort_keys=True))
    accepted = driver.script(
        '''return document.querySelector('pre[aria-label="Texte original du document"]').textContent;'''
    )
    output, projection = save(driver, exe, export)
    output_text = output.decode("utf-8-sig")
    check("merged replacement is inconsistent between the map and export",
          fused_alias in projection and fused_alias in output_text and "motif central" not in projection)
    check("reference wording has been altered", "son père" in projection and "DEMO-2031" in output_text)
    driver.button("Restaurer une réponse")
    text_field = "//textarea[@id='llm-response']"
    driver.type(text_field, projection)
    for _ in range(80):
        if driver.script('''
            const element = document.querySelector('[aria-label="Texte restauré"]');
            return element?.getAttribute('aria-busy') !== 'true' && element?.textContent === arguments[0];
        ''', accepted):
            break
        time.sleep(.2)
    else:
        raise Failure("reviewed batch projection did not restore exactly")
    print("PASS: native direct identity actions, merged occurrence, Markdown and exact restoration", flush=True)


FORM = "//form[contains(@class,'review-selection-action')]"


def literal(value):
    # XPath 1.0 supports quotes but no backslash escapes.
    if "'" not in value:
        return "'" + value + "'"
    if '"' not in value:
        return '"' + value + '"'
    return "concat(" + ", \"'\", ".join("'" + part + "'" for part in value.split("'")) + ")"


def choose_option(driver, xpath):
    option = driver.cmd(driver.session + "/element", {"using": "xpath", "value": xpath})[KEY]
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


def click_add(driver):
    driver.click(FORM + "//button[normalize-space(.)='Ajouter cette mention']")


def mention_group(mention):
    return ("//button[contains(@class,'identity-map-mention')][.//span[normalize-space(.)="
            + literal(mention) + "]]/ancestor::*[contains(@class,'identity-map-group')][1]")


def alias_value(driver, group, not_alias=None):
    alias = (group + "[@data-export-state='active']//button[contains(@class,'identity-map-alias')]"
             + "//*[starts-with(@id,'identity-replacement-')]")
    if not_alias:
        alias += "[normalize-space(.)!=" + literal(not_alias) + "]"
    return driver.text(alias)


def set_alias(driver, group, alias):
    driver.click(group + "//button[starts-with(@aria-label,'Modifier le pseudonyme')]")
    editor = group + "//input[@aria-label='Nouveau pseudonyme']"
    driver.clear(editor)
    driver.type(editor, alias)
    driver.click(group + "//button[normalize-space(.)='Valider']")
    driver.locate(group + "//button[contains(@class,'identity-map-alias')]//*[starts-with(@id,'identity-replacement-') and normalize-space(.)=" + literal(alias) + "]")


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
                  "Enregistrer le document pseudonymisé / Save pseudonymized document", destination)
    driver.locate("//button[normalize-space(.)='Nouveau document']")
    check("native Markdown export not created", destination.is_file())
    return destination.read_bytes(), projection


def verify_export(source, alias):
    content = source.decode("utf-8-sig")
    hits = re.findall(re.escape(alias), content, flags=re.IGNORECASE)
    check("manual alias not emitted exactly twice", len(hits) == 2 and hits[0] == hits[1])
    check("export retains originals or loses business anchors", "gabarit" not in content.lower()
          and "Lila Verne" not in content and "321" in content and "repère" in content)
    return hits[0]


def process_ids(exe):
    env = dict(os.environ, PSEUDOCRAFT_TEST_EXACT_EXE=str(exe))
    out = subprocess.check_output(
        ["powershell.exe", "-NoProfile", "-Command",
         "Get-Process -Name ([IO.Path]::GetFileNameWithoutExtension($env:PSEUDOCRAFT_TEST_EXACT_EXE)) -ErrorAction SilentlyContinue | Where-Object Path -eq $env:PSEUDOCRAFT_TEST_EXACT_EXE | Select-Object -ExpandProperty Id"],
        env=env, stderr=subprocess.DEVNULL, timeout=10,
    )
    return {int(line) for line in out.decode("ascii").splitlines() if line.strip()}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("application", "driver", "work", "fixture"):
        parser.add_argument("--" + name, type=Path, required=True)
    parser.add_argument("--identity-study", choices=["measure", "direct"])
    args = parser.parse_args()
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
            parser.exit(1, f"Real Windows WebView2 qualification failed: {detail}\n")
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
