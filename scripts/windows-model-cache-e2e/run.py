"""Hosted Windows qualification of automatic first-start and offline restart."""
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
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "windows-webview-e2e"))
from run import Driver, Failure, check, process_ids  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]


def wait_ready(driver, all_models):
    deadline = time.monotonic() + 360
    previous = None
    while time.monotonic() < deadline:
        status = driver.script(
            "return window.__TAURI_INTERNALS__.invoke('get_model_status');"
        )
        cache = {"GLiNER": status["state"], "OCR": status["ocr"]["state"]}
        if all_models:
            preferences = status["contextual"]
            if preferences["runtime_available"] is False:
                raise Failure("native build or CPU does not support the contextual runtime")
            cache.update(orientation=status["orientation"]["state"],
                         SLANet=status["slanet"]["state"],
                         Qwen=preferences["cache"]["state"])
        else:
            assert_optional_not_provisioned(status)
        if cache != previous:
            print("Native model states: " + ", ".join(f"{key}={value}" for key, value in cache.items()), flush=True)
            previous = cache
        failed = sorted(name for name, state in cache.items() if state == "failed")
        if failed:
            raise Failure("model provisioning failed: " + ", ".join(failed))
        if cache["GLiNER"] in ("idle", "ready") and all(
            state == "ready" for name, state in cache.items() if name != "GLiNER"
        ):
            return status
        time.sleep(0.35)
    raise Failure("expected models did not become available")


def assert_optional_not_provisioned(status):
    for name in ("orientation", "slanet"):
        check(f"disabled optional pack appeared in UI state: {name}",
              status[name]["state"] not in ("downloading", "ready"))
    check("Qwen cache started without opt-in",
          status["contextual"]["cache"]["state"] not in ("downloading", "ready"))


def verify_cache(models, all_models):
    pins = {}
    for line in (ROOT / "tools/m2/local-model.sha256").read_text(encoding="utf-8").splitlines():
        digest, name = line.split(maxsplit=1)
        if name in {"model.onnx", "tokenizer.json"}:
            pins[models / "gliner" / name] = (digest, None)
    for asset in json.loads(
        (ROOT / "tools/m3b/ocr-model-release.json").read_text(encoding="utf-8")
    )["assets"]:
        if asset["pack"] == "ocr" or (all_models and asset["pack"] == "orientation"):
            pins[models / "ocr" / asset["file"]] = (asset["sha256"], asset["bytes"])
    if all_models:
        registry = json.loads((ROOT / "tools/m8/model-registry.json").read_text(encoding="utf-8"))
        slanet = next(pack for pack in registry["packs"] if pack["kind"] == "slanet")
        qwen = json.loads((ROOT / "tools/m8/contextual-model.json").read_text(encoding="utf-8"))
        pins[models / "ocr" / slanet["required_files"][0]] = (slanet["sha256"], slanet["bytes"])
        pins[models / qwen["version"] / qwen["file"]] = (qwen["sha256"], qwen["bytes"])
    check("pin inventory is incomplete", len(pins) == (7 if all_models else 4))
    for path, (digest, size) in pins.items():
        check("model size differs", size is None or path.stat().st_size == size)
        with path.open("rb") as model:
            check("model SHA-256 differs", hashlib.file_digest(model, "sha256").hexdigest() == digest)
    return {path.relative_to(models).as_posix(): path.stat().st_mtime_ns for path in pins}


def qualify_offline_ui(args, driver):
    source = args.evidence.parent / "m8-synthetic-offline.txt"
    # Contradictory salutations for the same name must remain a human decision.
    fixture = "M. Alex Bredon confirme. Mme Alex Bredon signe. 36,40 €.\n"
    if not args.all_models:
        fixture = "Contact fictif : test@exemple.invalid. Montant : 36,40 euros.\n"
    with source.open("x", encoding="utf-8", newline="") as file:
        file.write(fixture)
    driver.step("importing only the synthetic TXT with outbound app traffic blocked")
    driver.button("Créer un dossier")
    driver.type("//label[normalize-space(text())='Nom du dossier']/input", "Test M8 hors ligne")
    driver.button("Créer le dossier")
    driver.locate("//h1[normalize-space(.)='Test M8 hors ligne']")
    driver.dialog(args.application, "//button[contains(@class,'drop-zone')]",
                  "Choisir un document", source)
    driver.locate("//section[contains(@class,'identity-map')]//button[contains(@class,'identity-map-mention')]")
    print("PASS: native analysis reaches the review with app networking blocked", flush=True)
    panel = "//details[contains(concat(' ',normalize-space(@class),' '),' review-augmentation ')]"
    if args.all_models:
        driver.step("waiting for real offline augmentation to complete")
        # The scan starts with the review, not when this native disclosure
        # opens. Use its keyboard interaction rather than an intercepted
        # WebDriver pointer click; require the disclosure to actually open.
        driver.type(panel + "/summary", "\ue007")
        driver.locate(panel + "[@open]")
        driver.locate(panel + "[@open and (@data-state='complete' or @data-state='failed' or @data-state='cancelled')]")
        progress = driver.script("""
            const panel = document.querySelector('.review-augmentation');
            const fields = ['sourceBytes', 'coveredBytes', 'totalWindows',
                            'examinedWindows', 'failedWindows', 'unexaminedWindows'];
            return Object.fromEntries([['state', panel.dataset.state], ...fields.map(key =>
              [key, panel.dataset[key] ?? null])]);
        """)
        print("Native offline augmentation: " + json.dumps(progress, sort_keys=True), flush=True)
        check("offline augmentation fell back or ended without success", progress["state"] == "complete")
        counters = ("sourceBytes", "coveredBytes", "totalWindows", "examinedWindows", "failedWindows", "unexaminedWindows")
        check("offline augmentation coverage evidence is missing or invalid",
              all(isinstance(progress[key], str) and progress[key].isascii() and progress[key].isdigit()
                  for key in counters))
        values = {key: int(progress[key]) for key in counters}
        check("offline augmentation did not cover the full synthetic TXT",
              values["sourceBytes"] == source.stat().st_size == values["coveredBytes"]
              and values["totalWindows"] == values["examinedWindows"] > 0
              and values["failedWindows"] == values["unexaminedWindows"] == 0)
        print("PASS: local augmentation completed on all synthetic text windows", flush=True)
        driver.step("requesting real offline contextual advice without approving any decision")
        pending = "//button[@data-decision-key and normalize-space(.)='À décider']"
        pending_keys = """
            return JSON.stringify([...document.querySelectorAll('button[data-decision-key]')]
              .map(element => element.dataset.decisionKey).sort())
        """
        driver.click(pending)
        driver.locate("//button[normalize-space(.)='Solliciter l’avis local']")
        before = driver.script(pending_keys)
        check("synthetic ambiguity did not reach mandatory review", len(json.loads(before)) > 0)
        driver.button("Solliciter l’avis local")
        selector = "//small[@role='status' and starts-with(normalize-space(.),'Avis local, à vérifier :')]"
        driver.locate(selector)
        check("local contextual advice returned no substantive recommendation",
              driver.optional(selector + "[contains(.,'masquer') or contains(.,'conserver')]"))
        check("advisory changed the pending review", driver.script(pending_keys) == before)
        print("PASS: real contextual advice returned without approving any decision", flush=True)
    else:
        check("default review unexpectedly exposed local augmentation", not driver.optional(panel))
    driver.button("Annuler la revue")


def qualify(args, driver):
    check("the staged application was already running", not process_ids(args.application))
    driver.start(args.application)
    url = driver.cmd(driver.session + "/url")
    check("not the native Tauri bridge", url.split("/", 3)[:3] in
          (["http:", "", "tauri.localhost"], ["https:", "", "tauri.localhost"], ["tauri:", "", "localhost"]))
    status = wait_ready(driver, args.all_models)
    preferences = status["contextual"]
    check("automatic provisioning is unexpectedly disabled", preferences["automatic_downloads"])
    expected = args.all_models
    for setting in ("contextual_enabled", "augmentation_enabled", "provision_orientation", "provision_tables"):
        check(f"unexpected preference: {setting}", preferences[setting] == expected)
    files = verify_cache(args.models, args.all_models)
    if not args.all_models:
        assert_optional_not_provisioned(status)
        check("disabled optional model files appeared",
              not list(args.models.rglob("*.gguf"))
              and not (args.models / "ocr" / "slanet-plus.onnx").exists()
              and not (args.models / "ocr" / "PP-LCNet_x1_0_doc_ori.onnx").exists())
    if args.phase == "offline":
        qualify_offline_ui(args, driver)

    existing = process_ids(args.application)
    check("native process not detected", existing)
    driver.stop()
    for _ in range(80):
        if not (existing & process_ids(args.application)):
            return files
        time.sleep(0.25)
    raise Failure("native model probe process did not close")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--application", type=Path, required=True)
    parser.add_argument("--driver", type=Path, required=True)
    parser.add_argument("--models", type=Path, required=True)
    parser.add_argument("--all-models", action="store_true")
    parser.add_argument("--phase", choices=("cold", "offline"), required=True)
    parser.add_argument("--evidence", type=Path, required=True)
    args = parser.parse_args()
    check("requires an ephemeral hosted Windows runner",
          os.name == "nt" and os.environ.get("GITHUB_ACTIONS") == "true"
          and os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted")
    args.application = args.application.resolve(strict=True)
    if args.phase == "cold":
        if args.all_models:
            check("cold cache contains more than the preference fixture",
                  {p.relative_to(args.models).as_posix() for p in args.models.rglob("*")}
                  == {"settings", "settings/models.json"})
        else:
            check("cold model cache is not initially absent", not args.models.exists())
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    controller = Driver(f"http://127.0.0.1:{port}")
    with subprocess.Popen([str(args.driver), f"--port={port}", "--allowed-ips=127.0.0.1"],
                          stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL) as gateway:
        try:
            for _ in range(80):
                try:
                    if controller.cmd("/status", timeout=1)["ready"]:
                        break
                except (Failure, OSError):
                    pass
                time.sleep(0.2)
            else:
                raise Failure("native WebDriver did not start")
            files = qualify(args, controller)
            if args.phase == "cold":
                args.evidence.write_text(json.dumps(files, sort_keys=True), encoding="utf-8")
            else:
                check("offline restart replaced a cached model",
                      json.loads(args.evidence.read_text(encoding="utf-8")) == files)
            print(f"PASS: native Windows cache {args.phase}; expected model hashes verified", flush=True)
        finally:
            if controller.session:
                controller.stop()
            gateway.terminate()


if __name__ == "__main__":
    main()
