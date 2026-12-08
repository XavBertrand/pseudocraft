#!/usr/bin/env python3
"""Real staged Tauri/WebView2 smoke, with native Windows dialogs and no mock IPC."""
from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import socket
import subprocess
import time
import urllib.request

KEY = "element-6066-11e4-a52e-4f735466cecf"
PIN = "c22ae01cab3a79737a8b9c87f15d6166badb2ac2ae697dfe9dddeaaaa858df33"


class Failure(Exception):
    pass


class Driver:
    def __init__(self, base: str):
        self.base, self.session = base, ""
        self.opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))

    def cmd(self, endpoint: str, data=None, method=None, timeout=100):
        body = json.dumps(data).encode() if data is not None else None
        req = urllib.request.Request(
            self.base + endpoint, data=body, method=method,
            headers={"Content-Type": "application/json"},
        )
        with self.opener.open(req, timeout=timeout) as response:
            return json.load(response)["value"]

    def start(self, exe: Path):
        created = self.cmd("/session", {"capabilities": {"alwaysMatch": {
            "browserName": "webview2", "ms:edgeOptions": {"binary": str(exe)},
        }}})
        self.session = "/session/" + created["sessionId"]
        self.cmd(self.session + "/timeouts", {"script": 10000, "implicit": 0})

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
        raise Failure("visible enabled control unavailable")

    def click(self, xpath):
        self.cmd(f"{self.session}/element/{self.locate(xpath)}/click", {})

    def button(self, text):
        self.click(f"//button[normalize-space(.)='{text}']")

    def type(self, xpath, text):
        self.cmd(f"{self.session}/element/{self.locate(xpath)}/value", {"text": text})

    def dialog(self, exe, button_xpath, title, path):
        # UI Automation runs outside the WebView, armed before click in case
        # the WebDriver's click waits for the application's modal dialog.
        with subprocess.Popen([
            "powershell.exe", "-NoProfile", "-STA", "-File",
            str(Path(__file__).with_name("native-dialog.ps1").resolve()),
            "-Application", str(exe), "-Title", title, "-Path", str(path),
        ], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL) as native:
            try:
                self.click(button_xpath)
                if native.wait(timeout=30):
                    raise Failure("native Windows dialog failed")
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
    driver.type("//label[normalize-space(text())='Nom du dossier']/input", "Windows WebView2 synthetic")
    driver.button("Créer le dossier")
    driver.locate("//h1[normalize-space(.)='Windows WebView2 synthetic']")

    print("WebView2: opening synthetic PDF through native file picker", flush=True)
    driver.dialog(exe, "//button[contains(@class,'drop-zone')]", "Choisir un document", doc)
    driver.button("Pseudonymiser le document")
    driver.locate("//section[contains(@class,'identity-map')]")

    # Recreate the browser's selection range exactly, then dispatch mouseup
    # once in the actual app WebView. The popover, category, submit, regenerate,
    # export, and restoration use real WebDriver clicks/input against Tauri.
    # This proves selection lifetime, not physical drag hit-testing.
    print("WebView2: selecting a manual mention in the original document", flush=True)
    total = """return document.querySelector('.identity-map-totals')?.textContent"""
    count_before = int(driver.script(total).strip().split()[0])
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
                const selection = window.getSelection();
                selection.removeAllRanges();
                selection.addRange(range);
                source.dispatchEvent(new MouseEvent('mouseup', {bubbles:true}));
                return selection.toString();
            }
        }
        return null;
    """, "FIC-0427")
    check("manual anchor is not available in the original source", selected == "FIC-0427")
    form = "//form[contains(@class,'review-selection-action')]"
    selected_text = form + "//strong[normalize-space(.)='FIC-0427']"
    driver.locate(selected_text)
    # Options in a closed native select have no DOM client rectangle.
    # Let WebDriver perform its standard OPTION selection algorithm.
    option = driver.cmd(driver.session + "/element", {
        "using": "xpath", "value": form + "//select[1]/option[@value='organization']",
    })[KEY]
    driver.cmd(f"{driver.session}/element/{option}/click", {})
    check("manual category did not change", driver.script(
        "return document.querySelector('.review-selection-action select').value;"
    ) == "organization")
    driver.locate(selected_text)
    driver.click(form + "//button[normalize-space(.)='Ajouter cette mention']")
    mention = "//button[contains(@class,'identity-map-mention')][.//span[normalize-space(.)='FIC-0427']]"
    driver.locate(mention)
    check("manual mention count did not increment", int(driver.script(total).strip().split()[0]) == count_before + 1)
    group = mention + "/ancestor::*[contains(@class,'identity-map-group')][1]"
    alias = group + "//button[contains(@class,'identity-map-alias')]/strong"
    old = driver.cmd(f"{driver.session}/element/{driver.locate(alias)}/text")
    check("Rust alias was not immediately displayed", old and not old.startswith("Nouvelle identité"))
    driver.click(group + "//button[starts-with(@aria-label,'Générer un autre pseudonyme')]")
    changed = alias + f"[normalize-space(.) != {json.dumps(old, ensure_ascii=False)}]"
    new = driver.cmd(f"{driver.session}/element/{driver.locate(changed)}/text")
    check("regenerated alias did not change", new and new != old)


    # The currently approved fixture has one major OCR-visible amount, an
    # unmodified reference to manually pseudonymize, and an identified name.
    print("WebView2: exporting approved Markdown through native file picker", flush=True)
    driver.dialog(exe, "//button[normalize-space(.)='Exporter en Markdown']",
                  "Enregistrer le document pseudonymisé / Save pseudonymized document", export)
    end = time.monotonic() + 40
    while not export.is_file() and time.monotonic() < end:
        time.sleep(.2)
    if not export.is_file():
        raise Failure("native Markdown export not created")
    content = export.read_text(encoding="utf-8-sig")
    check("export retains manual original or loses business anchor", "FIC-0427" not in content and "321" in content and new in content and "Lila Verne" not in content)
    check("source changed", hashlib.sha256(doc.read_bytes()).hexdigest() == PIN)
    print("WebView2: restoring the exact alias from the durable case dictionary", flush=True)
    driver.button("Restaurer une réponse")
    driver.type("//textarea[@id='llm-response']", new)
    restored = "//div[@role='region' and @aria-label='Texte restauré']"
    driver.locate(restored + "[not(@aria-busy='true')]/mark[normalize-space(.)='FIC-0427']")
    actual = driver.script(
        'return document.querySelector("[aria-label=\"Texte restauré\"]").textContent;'
    )
    check("alias does not restore exactly from durable dictionary", actual == "FIC-0427")
    print("PASS: staged Tauri EXE -> WebView2 -> native dialog -> LPAC OCR -> manual mention and regenerated alias -> Markdown export and exact alias restoration", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("application", "driver", "work", "fixture"):
        parser.add_argument("--" + name, type=Path, required=True)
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
                except (OSError, KeyError, ValueError):
                    pass
                time.sleep(.2)
            else:
                raise Failure("WebDriver status unavailable")
            run(args, controller)
        except (Failure, OSError, KeyError, ValueError) as err:
            # Do not publish documents, host paths, or raw driver responses.
            detail = str(err) if isinstance(err, Failure) else type(err).__name__
            parser.exit(1, f"Real Windows WebView2 qualification failed: {detail}\n")
        finally:
            if controller.session:
                try:
                    controller.cmd(controller.session, method="DELETE", timeout=8)
                except (OSError, KeyError, ValueError):
                    pass
            if gateway.poll() is None:
                gateway.terminate()


if __name__ == "__main__":
    main()
