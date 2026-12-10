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


def wait_ready(driver):
    deadline = time.monotonic() + 360
    previous = None
    while time.monotonic() < deadline:
        status = driver.script(
            "return window.__TAURI_INTERNALS__.invoke('get_model_status');"
        )
        pair = (status["state"], status["ocr"]["state"])
        if pair != previous:
            print(f"Native model states: GLiNER={pair[0]}, OCR={pair[1]}", flush=True)
            previous = pair
        if "failed" in pair:
            raise Failure("required model provisioning failed")
        if pair[0] in ("idle", "ready") and pair[1] == "ready":
            return status
        time.sleep(0.35)
    raise Failure("required models did not become available")


def verify_cache(models):
    pins = {}
    for line in (ROOT / "tools/m2/local-model.sha256").read_text(encoding="utf-8").splitlines():
        digest, name = line.split(maxsplit=1)
        if name in {"model.onnx", "tokenizer.json"}:
            pins[models / "gliner" / name] = (digest, None)
    for asset in json.loads(
        (ROOT / "tools/m3b/ocr-model-release.json").read_text(encoding="utf-8")
    )["assets"]:
        if asset["pack"] == "ocr":
            pins[models / "ocr" / asset["file"]] = (asset["sha256"], asset["bytes"])
    check("required pin inventory is incomplete", len(pins) == 4)
    for path, (digest, size) in pins.items():
        check("required model size differs", size is None or path.stat().st_size == size)
        with path.open("rb") as model:
            check("required model SHA-256 differs", hashlib.file_digest(model, "sha256").hexdigest() == digest)
    return {path.name: path.stat().st_mtime_ns for path in pins}


def qualify(args, driver):
    driver.start(args.application)
    url = driver.cmd(driver.session + "/url")
    check("not the native Tauri bridge", url.split("/", 3)[:3] in
          (["http:", "", "tauri.localhost"], ["https:", "", "tauri.localhost"], ["tauri:", "", "localhost"]))
    status = wait_ready(driver)
    check("optional contextual features unexpectedly enabled",
          not status["contextual"]["contextual_enabled"] and not status["contextual"]["augmentation_enabled"])
    check("optional model downloads started without opt-in",
          all(status[item]["state"] != "downloading" for item in ("orientation", "slanet"))
          and status["contextual"]["cache"]["state"] != "downloading")
    files = verify_cache(args.models)
    check("disabled optional model files appeared",
          not list(args.models.rglob("*.gguf"))
          and not (args.models / "ocr" / "slanet-plus.onnx").exists()
          and not (args.models / "ocr" / "PP-LCNet_x1_0_doc_ori.onnx").exists())
    if args.phase == "offline":
        source = args.evidence.parent / "m8-synthetic-offline.txt"
        with source.open("x", encoding="utf-8") as file:
            file.write("Contact fictif : test@exemple.invalid. Montant : 36,40 euros.\n")
        driver.button("Créer un dossier")
        driver.type("//label[normalize-space(text())='Nom du dossier']/input", "Test M8 hors ligne")
        driver.button("Créer le dossier")
        driver.locate("//h1[normalize-space(.)='Test M8 hors ligne']")
        driver.dialog(args.application, "//button[contains(@class,'drop-zone')]",
                      "Choisir un document", source)
        driver.locate("//section[contains(@class,'identity-map')]//button[contains(@class,'identity-map-mention')]")
        print("PASS: native analysis reaches the review with app networking blocked", flush=True)
        driver.button("Annuler la revue")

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
    parser.add_argument("--phase", choices=("cold", "offline"), required=True)
    parser.add_argument("--evidence", type=Path, required=True)
    args = parser.parse_args()
    check("requires an ephemeral hosted Windows runner",
          os.name == "nt" and os.environ.get("GITHUB_ACTIONS") == "true"
          and os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted")
    args.application = args.application.resolve(strict=True)
    if args.phase == "cold":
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
            print(f"PASS: native Windows cache {args.phase}; required model hashes verified", flush=True)
        finally:
            if controller.session:
                controller.stop()
            gateway.terminate()


if __name__ == "__main__":
    main()
