"""Single native WebView2 regression: two sealed historical exports."""
import argparse
import json
import os
from pathlib import Path
import socket
import subprocess
import time

from run import (Driver, Failure, check, literal,
                 qualify_restoration, process_ids, set_alias, mention_group,
                 mention_row, save, replace_synthetic_restoration)


def scenario(driver, app, work, mode, input_method):
    witness = json.loads((work / "witness.json").read_text(encoding="utf-8"))
    check("fixture scenario binding mismatch", witness["scenario"] == ("minimal" if mode in ("projection", "restart", "reopen") else mode))
    driver.step("opening a real WebView2 and DPAPI-backed case")
    driver.start(app)
    require_native_tauri(driver)
    driver.click("//button[@aria-label=" + literal("PC57 témoin restauration") + "]")
    if mode == "extended":
        exports = extend_through_native_review(driver, app, work, witness)
    else:
        exports = witness["exports"]
        check("minimal witness must use exactly two TXT exports",
              len(exports) == 2 and all(e["name"].endswith(".txt") for e in exports))
        if mode in ("restart", "reopen"):
            restart_native(driver, app)
        if mode == "reopen":
            inspect_reopened_txt_review(driver, work, witness)
        driver.button("Retrouver les vrais noms")
    field = "//textarea[@id='llm-response']"
    observed = []
    legacy_failures = []
    for index, export in enumerate(exports, start=1):
        driver.step(f"restoring revision {index}")
        read = "return document.getElementById('llm-response').value"
        if input_method == "legacy":
            before_nonempty = bool(driver.script(read))
            driver.clear(field)
            clear_empty = driver.script(read) == ""
            driver.type(field, export["alias"])
            typed_exact = driver.script(read) == export["alias"]
        settled = """
            const input = document.getElementById('llm-response');
            const output = document.querySelector('[aria-label="Texte restauré"]');
            if (!output || output.getAttribute('aria-busy') !== 'false') return null;
            if (input.value && output.querySelector('.placeholder')) return null;
            return { input_exact: input.value === arguments[0],
                output_exact: output.textContent === 'gabarit',
                title_exact: [...output.querySelectorAll('mark')].every(m => m.title === arguments[0]),
                literal_nonempty: [...output.querySelectorAll('span')].some(s => s.textContent !== ''),
                busy: false, error: !!output.querySelector('[role=alert]'),
                restored_segments: output.querySelectorAll('mark').length };
        """
        exact = lambda result: (result["input_exact"] and result["output_exact"] and result["title_exact"]
                                and not result["error"] and not result["literal_nonempty"]
                                and result["restored_segments"] == 1)
        if input_method == "legacy":
            facts = driver.wait_for(settled, "settled legacy restoration", export["alias"])
            facts.update(before_nonempty=before_nonempty, clear_empty=clear_empty, typed_exact=typed_exact)
            facts.update({key: export[key] for key in ("backend_alias_exact", "backend_file_exact") if key in export})
            print("legacy revision evidence: " + json.dumps(facts, sort_keys=True), flush=True)
            if not (clear_empty and typed_exact and exact(facts)):
                legacy_failures.append(index)
        replace_synthetic_restoration(driver, field, export["alias"])
        control = driver.wait_for(settled, "settled native-paste restoration", export["alias"])
        print("native-paste revision evidence: " + json.dumps(control, sort_keys=True), flush=True)
        check("native paste must restore the exact alias and not a previous response", exact(control))
        for key in ("backend_alias_exact", "backend_file_exact"):
            if key in export:
                check(key, export[key] is True)
        if mode in ("projection", "restart", "reopen", "extended"):
            qualify_restoration(driver, field, export["name"], export["projection"], witness["source"])
            artifact = (work / export["name"]).read_bytes().decode("utf-8")
            qualify_restoration(driver, field, export["name"], artifact, witness["source"])
        observed.append(export["id"])
    check("expected two distinct historical operations", len(observed) == len(set(observed)) == 2)
    check("historical/current alias does not restore exactly with legacy input", not legacy_failures)


def replacement_state(driver):
    return driver.script("""
        const matches = [...document.querySelectorAll('.identity-map-mention')]
            .filter(row => row.firstElementChild?.textContent?.trim() === 'gabarit');
        const rows = matches.filter(row => row.getClientRects().length);
        const replacements = rows.map(row => {
            const title = row.title;
            const split = title.lastIndexOf(' → ');
            return split < 0 ? null : title.slice(split + 3);
        });
        return { visible: rows.length, active: rows.filter(row =>
            row.closest('[data-export-state=active]')).length,
            replacements, alert: !!document.querySelector('.review-action-bar [role=alert]') };
    """)


def prepared_replacement(driver):
    # The folded group is visible before a Rust preparation necessarily
    # returns. Wait for the active row and actual prepared text on that row.
    # An absent replacement still fails and reports only structural evidence.
    deadline = time.monotonic() + 15
    while True:
        state = replacement_state(driver)
        values = state["replacements"]
        if state["visible"] and state["active"] == state["visible"] and values and all(values):
            check("prepared replacements disagree across the two mentions", len(set(values)) == 1)
            return values[0]
        if state["alert"] or time.monotonic() >= deadline:
            print("prepared replacement evidence: " + json.dumps(
                {k: state[k] for k in ("visible", "active", "alert")}
                | {"nonempty_replacements": sum(bool(v) for v in values)}, sort_keys=True), flush=True)
            raise Failure("no exact prepared replacement on synthetic mention")
        time.sleep(.2)


def require_native_tauri(driver):
    # A new WebDriver session can be returned before WebView2 has navigated.
    # Require both the production Tauri origin and native IPC, never a placeholder.
    driver.wait_for("""
        const nativeOrigin = ['http://tauri.localhost', 'https://tauri.localhost',
            'tauri://localhost'].includes(location.protocol + '//' + location.host);
        return nativeOrigin && typeof window.__TAURI_INTERNALS__?.invoke === 'function'
            && !!document.querySelector('main');
    """, "real Tauri page and native bridge")


def restart_native(driver, app):
    driver.step("restarting the staged application")
    old_pids = process_ids(app)
    check("first native application was not observed", old_pids)
    driver.stop()
    for _ in range(40):
        if not (old_pids & process_ids(app)):
            break
        time.sleep(.25)
    else:
        raise Failure("first native application did not close")
    driver.start(app)
    pids = process_ids(app)
    check("new native application was not observed", pids and not (old_pids & pids))
    require_native_tauri(driver)
    driver.click("//button[@aria-label=" + literal("PC57 témoin restauration") + "]")


def inspect_reopened_txt_review(driver, work, witness):
    prior = witness["exports"][-1]
    sealed_bytes = [(e["name"], (work / e["name"]).read_bytes()) for e in witness["exports"]]
    driver.step("reopening the historical review without editing or exporting")
    history = "//li[contains(@class,'result-card')][.//p[contains(.,'probe-2.txt')]]"
    driver.click(history + "//button[normalize-space(.)='Modifier les mappings']")
    group = mention_group("gabarit")
    driver.locate(group + "//button[contains(@aria-label,'2 occurrences')]")
    check("reopened historical alias differs", prepared_replacement(driver) == prior["alias"])
    check("history changed the accepted source", driver.script(
        'return document.querySelector(\'pre[aria-label="Texte original du document"]\').textContent;'
    ) == witness["source"])
    driver.click("(//div[contains(@class,'review-footer-actions')]/div[contains(@class,'review-controls')])[1]/button[1]")
    driver.wait_for("""
        return ![...document.querySelectorAll('.identity-map')].some(n => n.getClientRects().length);
    """, "closed historical review")
    for filename, original in sealed_bytes:
        check("reopening modified a historical export", (work / filename).read_bytes() == original)


def extend_through_native_review(driver, app, work, witness):
    prior = witness["exports"][-1]
    prior_bytes = (work / prior["name"]).read_bytes()
    restart_native(driver, app)
    history = "//li[contains(@class,'result-card')][.//p[contains(.,'probe-2.md')]]"
    driver.click(history + "//button[normalize-space(.)='Modifier les mappings']")
    group = mention_group("gabarit")
    driver.locate(group + "//button[contains(@aria-label,'2 occurrences')]")
    driver.step("awaiting the prepared replacement for the reopened alias")
    check("reopened historical alias differs", prepared_replacement(driver) == prior["alias"])
    set_alias(driver, group, "Clara Rochelin")
    alias = prepared_replacement(driver)
    check("changing the alias must change the emitted form", alias != prior["alias"])
    driver.step("publishing the new Markdown revision")
    new_file = work / "synthetic-v2.anon.md"
    written, projection = save(driver, app, new_file)
    check("exact new alias absent from the exported Markdown",
          written.decode("utf-8").count(alias) == 2 and projection.count(alias) == 2
          and "gabarit" not in written.decode("utf-8").casefold()
          and "service@exemple.invalid" not in written.decode("utf-8")
          and "reste à relire" in written.decode("utf-8"))
    check("historical Markdown bytes changed", (work / prior["name"]).read_bytes() == prior_bytes)
    # The screen shows no operation identifier: the new export is its own
    # published card next to the unchanged one of the prior revision.
    cards = driver.wait_for("""
        const cards = [...document.querySelectorAll('.case-history .result-card')];
        const of = name => cards.filter(card => card.querySelector('.history-status.published')
            && card.querySelector('.export-path')?.textContent.trim().split(/[\\\\/]/).at(-1) === name);
        const added = of('synthetic-v2.anon.md'), kept = of('probe-2.md');
        return added.length ? [added.length, kept.length, added[0] === kept[0]] : null;
    """, "newly published Markdown operation")
    check("new revision operation missing or reused", cards == [1, 1, False])
    driver.button("Retrouver les vrais noms")
    current = {"name": new_file.name, "id": new_file.name, "alias": alias, "projection": projection}
    return (prior, current)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("application", "driver", "work"):
        parser.add_argument("--" + name, type=Path, required=True)
    parser.add_argument("--scenario", choices=("minimal", "projection", "restart", "reopen", "extended"), default="minimal")
    parser.add_argument("--input-method", choices=("fixed", "legacy"), default="fixed")
    args = parser.parse_args()
    if os.name != "nt" or os.environ.get("RUNNER_ENVIRONMENT") != "github-hosted":
        parser.error("requires a disposable hosted Windows runner")
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    controller = Driver(f"http://127.0.0.1:{port}", diagnose_session_start=True)
    started = time.monotonic()
    with subprocess.Popen([str(args.driver.resolve()), f"--port={port}", "--allowed-ips=127.0.0.1"],
                          stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL) as gateway:
        try:
            for _ in range(50):
                check("EdgeDriver exited before startup", gateway.poll() is None)
                try:
                    if controller.cmd("/status", timeout=1)["ready"]:
                        break
                except (Failure, OSError, ValueError, KeyError):
                    pass
                time.sleep(.2)
            else:
                raise Failure("EdgeDriver unavailable")
            scenario(controller, args.application.resolve(), args.work.resolve(), args.scenario, args.input_method)
            elapsed = time.monotonic() - started
            check("native regression exceeded 120 seconds", elapsed < 120)
            print(f"PASS: exact historical restoration in {elapsed:.2f} seconds", flush=True)
        except (Failure, OSError, ValueError, KeyError, subprocess.SubprocessError) as err:
            parser.exit(1, f"Native restoration probe failed during {controller.stage}: "
                           f"{str(err) if isinstance(err, Failure) else type(err).__name__}\n")
        finally:
            try:
                controller.stop()
            except (Failure, OSError, ValueError, KeyError):
                pass
            if gateway.poll() is None:
                gateway.terminate()


if __name__ == "__main__":
    main()