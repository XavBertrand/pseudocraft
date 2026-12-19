"""Single native WebView2 regression: two sealed historical Markdown exports."""
import argparse
import json
import os
from pathlib import Path
import socket
import subprocess
import time

from run import (Driver, Failure, check, choose_option, literal,
                 qualify_restoration)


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
    driver.button("Restaurer une réponse")
    field = "//textarea[@id='llm-response']"
    observed = []
    for index, export in enumerate(witness["exports"], start=1):
        driver.step(f"restoring revision {index}")
        choose_option(driver, "//select[@id='restoration-export']/option[@value=" + literal(export["id"]) + "]")
        # Intentionally preserve the original failing gesture sequence.
        driver.clear(field)
        driver.type(field, export["alias"])
        driver.locate("//div[@role='region' and @aria-label='Texte restauré' "
                      "and not(@aria-busy='true')]/mark[normalize-space(.)='gabarit']")
        facts = driver.script("""
            const input = document.getElementById('llm-response');
            const output = document.querySelector('[aria-label="Texte restauré"]');
            return { input_exact: input.value === arguments[0],
                output_exact: output.textContent === 'gabarit',
                scope_exact: document.getElementById('restoration-export').value === arguments[1],
                literal_nonempty: [...output.querySelectorAll('span')].some(s => s.textContent !== ''),
                restored_segments: output.querySelectorAll('mark').length };
        """, export["alias"], export["id"])
        facts.update({key: export[key] for key in ("backend_alias_exact", "backend_file_exact")})
        print("revision evidence: " + json.dumps(facts, sort_keys=True), flush=True)
        for key in ("input_exact", "output_exact", "scope_exact", "backend_alias_exact", "backend_file_exact"):
            check(key, facts[key] is True)
        projection_scope = qualify_restoration(driver, field, export["name"], export["projection"], witness["source"])
        artifact = (work / export["name"]).read_bytes().decode("utf-8")
        artifact_scope = qualify_restoration(driver, field, export["name"], artifact, witness["source"])
        check("both forms must use the exact producing export", projection_scope == artifact_scope == export["id"])
        observed.append(artifact_scope)
    check("expected two distinct historical operations", len(observed) == len(set(observed)) == 2)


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
