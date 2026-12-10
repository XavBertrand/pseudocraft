"""Drive the Windows WebView2 application; inference runs only in native Rust."""
from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import socket
import subprocess
import sys
import time

sys.dont_write_bytecode = True
SCRIPTS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(SCRIPTS / "windows-webview-e2e"))
from run import Driver, Failure, check, process_ids  # noqa: E402


def eventually(seconds, operation, label):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        value = operation()
        if value:
            return value
        time.sleep(0.35)
    raise Failure(label)


def model_ready(driver, scenario):
    status = driver.script("return window.__TAURI_INTERNALS__.invoke('get_model_status');")
    check("model status missing", status and status["contextual"])
    preferences = status["contextual"]
    expected = "m8" if scenario == "m8" else "nemo"
    check("unexpected persisted engine", preferences.get("detection_engine", "m8") == expected)
    if scenario != "m8":
        check("unexpected NeMo profile", preferences.get("nemo_profile") == scenario)
        check("automatic network provision must be off during offline probe", preferences["automatic_downloads"] is False)
        packs = {"gliner2": status["nemo"]["state"], "qwen": preferences["cache"]["state"]}
        check("required local models failed validation", "failed" not in packs.values())
        return status if all(state == "ready" for state in packs.values()) else None
    check("default model startup failed", status["state"] != "failed")
    check("published Qwen unexpectedly enabled for default M8", not preferences["contextual_enabled"])
    check("published Qwen unexpectedly provisioned for default M8",
          preferences["cache"]["state"] not in ("downloading", "ready"))
    check("GLiNER2 unexpectedly provisioned for default M8",
          status.get("nemo", {}).get("state") not in ("downloading", "ready"))
    return status if status["state"] in ("ready", "idle") and status["ocr"]["state"] == "ready" else None


CREATE_CASE = "//button[normalize-space(.)='Créer un dossier']"
TAURI_ORIGINS = {("http:", "", "tauri.localhost"), ("https:", "", "tauri.localhost"),
                 ("tauri:", "", "localhost")}


def startup_state(driver):
    state = {}
    try:
        # Startup only: no document has been opened. Trim URL query/fragment.
        url = driver.cmd(driver.session + "/url", timeout=5)
        state["url"] = url.split("?", 1)[0].split("#", 1)[0]
    except (Failure, OSError) as exc:
        state["url_error"] = type(exc).__name__
    try:
        snapshot = driver.cmd(driver.session + "/execute/sync", {"script": """
            return {
              ready_state: document.readyState,
              invoke: typeof window.__TAURI_INTERNALS__?.invoke === 'function',
              transform_callback: typeof window.__TAURI_INTERNALS__?.transformCallback === 'function',
            };
        """, "args": []}, timeout=5)
        if isinstance(snapshot, dict):
            state.update(snapshot)
        else:
            state["state_error"] = "missing_document_state"
    except (Failure, OSError) as exc:
        state["state_error"] = type(exc).__name__
    return state


def wait_for_tauri(driver):
    initial = startup_state(driver)
    try:
        # Same visible, enabled readiness control as the qualified M8 harness.
        driver.locate(CREATE_CASE)
        ready = startup_state(driver)
        check("unexpected non-Tauri origin",
              tuple(ready.get("url", "").split("/", 3)[:3]) in TAURI_ORIGINS)
        check("native Tauri IPC not ready", ready.get("invoke") and ready.get("transform_callback"))
        return {"initial": initial, "ready": ready}
    except (Failure, OSError):
        print("WebView2 startup: " + json.dumps(
            {"initial": initial, "failure": startup_state(driver)}, sort_keys=True), flush=True)
        raise


# Signed EdgeDriver loads the real executable. Python is just the hosted
# WebDriver controller. All model calls, policy and preparation are native Rust.
def exercise(args, driver):
    fixture = "Mme Alice Martin signe. Contact : temoin@example.invalid. Montant : 36,40 euros.\n"
    source = args.work / f"synthetic-nemo-{args.scenario}.txt"
    with source.open("x", encoding="utf-8", newline="") as stream:
        stream.write(fixture)
    driver.step("opening the staged application")
    driver.start(args.application)
    startup = wait_for_tauri(driver)
    status = eventually(360, lambda: model_ready(driver, args.scenario), "model cache did not become ready")
    case_name = f"Windows synthétique N78 {args.scenario}"
    driver.click(CREATE_CASE)
    driver.type("//label[normalize-space(text())='Nom du dossier']/input", case_name)
    driver.button("Créer le dossier")
    driver.locate(f"//h1[normalize-space(.)='{case_name}']")
    driver.script("""
        return window.__TAURI_INTERNALS__.invoke('plugin:event|listen', {
          event: 'document-import-progress',
          target: { kind: 'Any' },
          handler: window.__TAURI_INTERNALS__.transformCallback(({payload}) => {
            (window.__nemoQualificationStages ??= []).push(payload.stage);
          }),
        });
    """)
    driver.step("opening a synthetic source through the native picker")
    driver.dialog(args.application, "//button[contains(@class,'drop-zone')]",
                  "Choisir un document", source)
    review = eventually(720, lambda: driver.script("""
        const review = document.querySelector('.identity-map');
        if (!review) return null;
        return [...new Set(window.__nemoQualificationStages ?? [])];
    """), "local document analysis did not open an actual review")
    if args.scenario == "m8":
        check("unexpected NeMo fallback or invocation in M8", not any(s.startswith("nemo") for s in review))
    else:
        check("no proof that all embedded NeMo stages ran",
              {"nemo_detect", "nemo_validate", "nemo_augment"}.issubset(review))
        profile_label = {"reference": "Profil de référence", "legal_fr": "Profil juridique français"}[args.scenario]
        driver.locate("//p[contains(@class,'review-path') and contains(.,'Moteur NeMo-compatible') "
                      f"and contains(.,'{profile_label}')]")
    driver.locate("//section[contains(@class,'identity-map')]//button[contains(@class,'identity-map-mention')]")
    check("no expected critical email mention reached review", driver.script("""
        return [...document.querySelectorAll('.identity-map-mention')]
          .some(row => row.textContent.includes(arguments[0]));
    """, "temoin@example.invalid"))
    driver.button("Annuler la revue")
    return {
        "scenario": args.scenario,
        "offline_outbound_app_rule": args.scenario != "m8",
        "model_preference": status["contextual"].get("detection_engine", "m8"),
        "stages": review,
        "critical_email_reaches_review": True,
        "native_webview2_review": True,
        "startup": startup,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--application", type=Path, required=True)
    parser.add_argument("--driver", type=Path, required=True)
    parser.add_argument("--work", type=Path, required=True)
    parser.add_argument("--evidence", type=Path, required=True)
    parser.add_argument("--scenario", choices=("m8", "reference", "legal_fr"), required=True)
    args = parser.parse_args()
    check("requires an ephemeral hosted Windows runner",
          os.name == "nt" and os.environ.get("GITHUB_ACTIONS") == "true"
          and os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted")
    args.application = args.application.resolve(strict=True)
    check("the staged application was already running", not process_ids(args.application))
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    controller = Driver(f"http://127.0.0.1:{port}")

    def ready():
        try:
            return controller.cmd("/status", timeout=1)["ready"]
        except (Failure, OSError):
            return False

    with subprocess.Popen([str(args.driver), f"--port={port}", "--allowed-ips=127.0.0.1"],
                          stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL) as gateway:
        try:
            eventually(20, ready, "native WebDriver did not start")
            proof = exercise(args, controller)
            pids = process_ids(args.application)
            check("native process not detected", pids)
            controller.stop()
            eventually(20, lambda: not (pids & process_ids(args.application)),
                       "native executable did not close")
            proof["candidate"] = os.environ["GITHUB_SHA"]
            with args.application.open("rb") as binary:
                proof["application_sha256"] = hashlib.file_digest(binary, "sha256").hexdigest()
            (args.evidence / f"webview-{args.scenario}.json").write_text(
                json.dumps(proof, indent=2, sort_keys=True) + "\n", encoding="utf-8")
        finally:
            if controller.session:
                controller.stop()
            gateway.terminate()


if __name__ == "__main__":
    main()
