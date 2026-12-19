"""Single native WebView2 regression: two sealed historical Markdown exports."""
import argparse
import json
import os
from pathlib import Path
import socket
import subprocess
import time

from run import (Driver, Failure, check, choose_option, literal,
                 qualify_restoration, process_ids, set_alias, mention_group,
                 mention_row, emitted_alias, save, paste_synthetic_restoration)


def scenario(driver, app, work):
    witness = json.loads((work / "witness.json").read_text(encoding="utf-8"))
    driver.step("opening a real WebView2 and DPAPI-backed case")
    driver.start(app)
    url = driver.cmd(driver.session + "/url")
    check("not native Tauri", url.split("/", 3)[:3] in (
        ["http:", "", "tauri.localhost"], ["https:", "", "tauri.localhost"],
        ["tauri:", "", "localhost"],
    ))
    driver.click("//button[@aria-label=" + literal("PC57 témoin restauration") + "]")
    prior = witness["exports"][-1]
    prior_bytes = (work / prior["name"]).read_bytes()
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
    driver.click("//button[@aria-label=" + literal("PC57 témoin restauration") + "]")
    driver.button("Documents")
    history = "//li[contains(@class,'result-card')][.//p[contains(.,'probe-2.md')]]"
    driver.click(history + "//button[normalize-space(.)='Modifier les mappings']")
    group = mention_group("gabarit")
    driver.locate(group + "//button[contains(@aria-label,'2 occurrences')]")
    check("reopened historical alias differs", emitted_alias(driver, mention_row("gabarit")) == prior["alias"])
    set_alias(driver, group, "Clara Rochelin")
    alias = emitted_alias(driver, mention_row("gabarit"))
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
    driver.button("Restaurer une réponse")
    current_id = driver.wait_for("""
        return [...(document.getElementById('restoration-export')?.options ?? [])]
            .find(option => option.textContent.includes('synthetic-v2.anon.md'))?.value;
    """, "newly published Markdown operation")
    check("new revision operation missing or reused", current_id and current_id != prior["id"])
    current = {"name": new_file.name, "id": current_id, "alias": alias, "projection": projection}
    field = "//textarea[@id='llm-response']"
    observed = []
    legacy_failures = []
    for index, export in enumerate((prior, current), start=1):
        driver.step(f"restoring revision {index}")
        choose_option(driver, "//select[@id='restoration-export']/option[@value=" + literal(export["id"]) + "]")
        # Observe the legacy gesture before the independent visible-control
        # comparison; a failing legacy sequence still makes this run red.
        read = "return document.getElementById('llm-response').value"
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
                scope_exact: document.getElementById('restoration-export').value === arguments[1],
                literal_nonempty: [...output.querySelectorAll('span')].some(s => s.textContent !== ''),
                busy: false, error: !!output.querySelector('[role=alert]'),
                restored_segments: output.querySelectorAll('mark').length };
        """
        facts = driver.wait_for(settled, "settled legacy restoration", export["alias"], export["id"])
        facts.update(before_nonempty=before_nonempty, clear_empty=clear_empty, typed_exact=typed_exact)
        facts.update({key: export[key] for key in ("backend_alias_exact", "backend_file_exact") if key in export})
        print("legacy revision evidence: " + json.dumps(facts, sort_keys=True), flush=True)
        exact = lambda result: (result["input_exact"] and result["output_exact"] and result["scope_exact"]
                                and not result["error"] and not result["literal_nonempty"]
                                and result["restored_segments"] == 1)
        if not (clear_empty and typed_exact and exact(facts)):
            legacy_failures.append(index)
        # Compare an actual React-wired button and native clipboard gesture.
        erase = "//section[contains(@class,'restore-panel')]//button[normalize-space(.)='Effacer']"
        if driver.script(read):
            driver.click(erase)
        check("visible clear did not empty the field", driver.script(read) == "")
        driver.wait_for("""
            const result = document.querySelector('[aria-label="Texte restauré"]');
            return result?.getAttribute('aria-busy') === 'false' && !!result.querySelector('.placeholder');
        """, "React acknowledged empty restoration input")
        paste_synthetic_restoration(driver, field, export["alias"])
        control = driver.wait_for(settled, "settled native-paste restoration", export["alias"], export["id"])
        print("native-paste revision evidence: " + json.dumps(control, sort_keys=True), flush=True)
        check("native paste must restore the exact alias and not a previous response", exact(control))
        for key in ("backend_alias_exact", "backend_file_exact"):
            if key in facts:
                check(key, facts[key] is True)
        projection_scope = qualify_restoration(driver, field, export["name"], export["projection"], witness["source"])
        artifact = (work / export["name"]).read_bytes().decode("utf-8")
        artifact_scope = qualify_restoration(driver, field, export["name"], artifact, witness["source"])
        check("both forms must use the exact producing export", projection_scope == artifact_scope == export["id"])
        observed.append(artifact_scope)
    check("expected two distinct historical operations", len(observed) == len(set(observed)) == 2)
    check("historical/current alias does not restore exactly with legacy input", not legacy_failures)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("application", "driver", "work"):
        parser.add_argument("--" + name, type=Path, required=True)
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
            scenario(controller, args.application.resolve(), args.work.resolve())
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