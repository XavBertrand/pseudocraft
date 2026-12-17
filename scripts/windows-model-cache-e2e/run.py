"""Hosted Windows qualification of automatic first-start and offline restart."""
from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import socket
import subprocess
import sys
import time

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "windows-webview-e2e"))
from run import Driver, Failure, check, process_ids  # noqa: E402

from native_token import verify_medium_process  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]


def diagnostic_event(operation, outcome, error=None, caller=None):
    """Fixed vocabulary only: never emit arguments, exception text or paths."""
    operations = {"button", "type", "locate", "click", "dialog", "script", "start", "stop",
                  "legal_exercise", "probe"}
    if operation not in operations or outcome not in {"begin", "ok", "error"}:
        return
    error_type = "none"
    detail = "none"
    if error is not None:
        error_type = type(error).__name__
        if error_type not in {"Failure", "RuntimeError", "TimeoutError", "OSError",
                              "ValueError", "KeyError", "TypeError", "ProductFailure"}:
            error_type = "other"
        if isinstance(error, Failure):
            match = re.fullmatch(r"WebDriver HTTP (\d{3}): (no such element|stale element reference|element click intercepted|invalid argument|invalid session id|unknown error|element not interactable|timeout)", str(error))
            if match:
                detail = "http_" + match.group(1) + "_" + match.group(2).replace(" ", "_")
    location = "none_0"
    frames = []
    if caller is not None:
        frames.append((caller, caller.f_lineno))
    trace = error.__traceback__ if error is not None else None
    while trace is not None:
        frames.append((trace.tb_frame, trace.tb_lineno))
        trace = trace.tb_next
    for frame, line in frames:
        filename = Path(frame.f_code.co_filename).as_posix()
        for marker, tag in (("/windows-model-cache-e2e/run.py", "cache"),
                            ("/windows-legal-acceptance/run.py", "legal"),
                            ("/windows-webview-e2e/run.py", "driver")):
            if filename.endswith(marker):
                location = f"{tag}_{line}"
                break
    try:
        print(f"PC_DIAG {operation} {outcome} {error_type} {detail} {location}", flush=True)
    except (OSError, ValueError):
        pass


def instrument_driver(driver):
    """Observe method boundaries without changing arguments, return values or failures."""
    for name in ("button", "type", "locate", "click", "dialog", "script", "start", "stop"):
        original = getattr(driver, name)

        def observed(*args, _name=name, _original=original, **kwargs):
            caller = sys._getframe(1)
            diagnostic_event(_name, "begin", caller=caller)
            try:
                result = _original(*args, **kwargs)
            except Exception as error:
                diagnostic_event(_name, "error", error, caller)
                raise
            diagnostic_event(_name, "ok", caller=caller)
            return result

        setattr(driver, name, observed)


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
    source = args.evidence.parent / f"m8-synthetic-{args.phase}.txt"
    # Contradictory salutations for the same name must remain a human decision.
    fixture = "M. Alex Bredon confirme. Mme Alex Bredon signe. 36,40 €.\n"
    if not args.all_models:
        fixture = "Contact fictif : test@exemple.invalid. Montant : 36,40 euros.\n"
    with source.open("x", encoding="utf-8", newline="") as file:
        file.write(fixture)
    driver.step("importing only the synthetic TXT")
    driver.button("Créer un dossier")
    case = "Test M8 hors ligne" if args.phase == "offline" else "Test M8 démarrage réseau"
    driver.type("//label[normalize-space(text())='Nom du dossier']/input", case)
    driver.button("Créer le dossier")
    driver.locate(f"//h1[normalize-space(.)='{case}']")
    driver.dialog(args.application, "//button[contains(@class,'drop-zone')]",
                  "Choisir un document", source)
    driver.locate("//section[contains(@class,'identity-map')]//button[contains(@class,'identity-map-mention')]")
    print("PASS: native analysis reaches the review on synthetic input", flush=True)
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
    if args.nemo_eval:
        return_to_case_home(driver)


def return_to_case_home(driver):
    driver.button("Fermer le dossier")
    driver.locate("//button[normalize-space(.)='Créer un dossier']")


def nemo_eval_cache(args, driver):
    """Cold M8 -> 1.5B -> 4B, then same selection exercise offline."""
    from importlib.util import module_from_spec, spec_from_file_location

    spec = spec_from_file_location(
        "windows_nemo_readiness", ROOT / "scripts/windows-nemo-e2e/run.py"
    )
    readiness = module_from_spec(spec)
    spec.loader.exec_module(readiness)
    readiness.wait_for_tauri(driver)

    def verify(path, pin):
        check("model size differs", path.stat().st_size == pin["bytes"])
        with path.open("rb") as model:
            check("model SHA-256 differs", hashlib.file_digest(model, "sha256").hexdigest() == pin["sha256"])
        return path.stat().st_mtime_ns

    def load(path):
        return json.loads((ROOT / path).read_text(encoding="utf-8"))

    gliner = load("tools/nemo-compatible/gliner2-native-pack.json")
    small = load("tools/m8/contextual-model.json")
    large = load("tools/nemo-compatible/qwen3-4b-2507.json")
    def status():
        return driver.script("return window.__TAURI_INTERNALS__.invoke('get_model_status');")

    def select(preferences):
        driver.script(
            "return window.__TAURI_INTERNALS__.invoke('set_model_preferences', {preferences: "
            + json.dumps(preferences)
            + "});"
        )

    def native_review(with_qwen, s2_profile=None):
        # Same already-qualified synthetic witness and native dialog as N7/N8.
        # No direct review-command shortcut, no approval of the pending review.
        mode = "qwen" if with_qwen else "no-qwen"
        case = f"Test NeMo {mode} {args.phase}"
        if s2_profile is not None:
            case += " " + s2_profile
        source = args.evidence.parent / (case + ".txt")
        with source.open("xb") as out:
            out.write((ROOT / "scripts/windows-nemo-e2e/short-source.txt").read_bytes())
        driver.button("Créer un dossier")
        driver.type("//label[normalize-space(text())='Nom du dossier']/input", case)
        driver.button("Créer le dossier")
        driver.locate(f"//h1[normalize-space(.)='{case}']")
        driver.script("""
            window.__nemoEvalStages = [];
            return window.__TAURI_INTERNALS__.invoke('plugin:event|listen', {
              event: 'document-import-progress',
              target: {kind: 'Any'},
              handler: window.__TAURI_INTERNALS__.transformCallback(({payload}) => {
                window.__nemoEvalStages.push(payload.stage);
              }),
            });
        """)
        driver.dialog(args.application, "//button[contains(@class,'drop-zone')]",
                      "Choisir un document", source)
        stages = set(readiness.eventually(720, lambda: driver.script("""
            return document.querySelector('.identity-map')
              ? [...new Set(window.__nemoEvalStages)] : null;
        """), "native NeMo did not expose its review for " + mode))
        llm = {"nemo_validate", "nemo_augment"}
        check("GLiNER2 was not executed", "nemo_detect" in stages)
        check("Native NeMo LLM stage mismatch", (stages & llm) == (llm if with_qwen else set()))
        driver.locate("//p[contains(@class,'review-path') and contains(.,'Moteur NeMo-compatible')]")
        if s2_profile is not None:
            marker = "//p[contains(@class,'review-path') and contains(.,'S2 n°2 expérimental')]"
            if s2_profile == "s2":
                driver.locate(marker)
            else:
                check("S0 fallback was displayed as S2", not driver.optional(marker))
        check("critical synthetic email did not reach review", driver.script("""
            return [...document.querySelectorAll('.identity-map-mention')]
              .some(row => row.textContent.includes('temoin@example.invalid'));
        """))
        print(f"PASS: native NeMo review ({mode}, {args.phase}), stages={sorted(stages)}", flush=True)
        driver.button("Annuler la revue")
        return_to_case_home(driver)

    if args.s2:
        current = status()
        pref = current["contextual"]
        check("wrong S2 portable distribution", pref["s2_portable"] is True
              and current["cuda_compiled"] is False
              and pref["detection_engine"] == "nemo"
              and pref["inference_device"] == "cpu"
              and pref["runtime_available"] is False
              and pref["nemo_profile"] == "experimental_s2"
              and pref["nemo_llm_enabled"] is False)
        if args.phase == "cold":
            check("S2 downloaded before consent", pref["automatic_downloads"] is False
                  and not list(args.models.rglob("*.onnx")))
            select({"automatic_downloads": True, "nemo_profile": "experimental_s2",
                    "nemo_llm_enabled": False, "detection_engine": "nemo",
                    "inference_device": "cpu", "contextual_enabled": False,
                    "augmentation_enabled": False})
        else:
            check("S2 preferences were not retained", pref["automatic_downloads"] is True)

        def s2_ready():
            current = status()
            pref = current["contextual"]
            check("S2 started a Qwen task", pref["nemo_llm_enabled"] is False
                  and all(pref[slot]["state"] == "idle" for slot in ("cache", "qwen3_cache")))
            check("S2 cache provisioning failed", current["nemo"]["state"] != "failed")
            return current["nemo"]["state"] == "ready"

        readiness.eventually(1200, s2_ready, "S2 GLiNER2 did not become ready")
        wait_ready(driver, False)
        paths = verify_cache(args.models, False)
        for file in gliner["files"]:
            path = args.models / "gliner2" / gliner["version"] / file["name"]
            paths[path.relative_to(args.models).as_posix()] = verify(path, file)
        check("S2 downloaded an inactive Qwen model", not list(args.models.rglob("*.gguf")))
        native_review(False, "s2")
        device = status()["nemo_inference_device"]
        check("S2 did not execute GLiNER2 on CPU",
              device["requested"] == device["used"] == "cpu" and device["fallback"] is None)
        print(f"PASS: S2 portable model selection and CPU execution ({args.phase})", flush=True)
        if args.phase == "offline":
            select({"automatic_downloads": True, "nemo_profile": "legal_fr",
                    "nemo_llm_enabled": False, "detection_engine": "nemo",
                    "inference_device": "cpu", "contextual_enabled": False,
                    "augmentation_enabled": False})
            check("explicit LegalFr fallback did not persist",
                  status()["contextual"]["nemo_profile"] == "legal_fr")
            readiness.eventually(1200, s2_ready, "S0 fallback lost the cached model")
            native_review(False, "s0")
        if args.legal_acceptance:
            check("legal acceptance requires the offline standard-account scenario",
                  args.phase == "offline" and args.medium_token is not None)
            select({"automatic_downloads": True, "nemo_profile": "experimental_s2",
                    "nemo_llm_enabled": False, "detection_engine": "nemo",
                    "inference_device": "cpu", "contextual_enabled": False,
                    "augmentation_enabled": False})
            check("S2 acceptance preferences were not retained",
                  status()["contextual"]["nemo_profile"] == "experimental_s2")
            legal_spec = spec_from_file_location(
                "windows_legal_acceptance", ROOT / "scripts/windows-legal-acceptance/run.py")
            legal = module_from_spec(legal_spec)
            legal_spec.loader.exec_module(legal)
            diagnostic_event("legal_exercise", "begin", caller=sys._getframe())
            try:
                legal.exercise(args, driver, ROOT / "acceptance/ACC-01.txt",
                               ROOT / "acceptance/ACC-01.json")
            except legal.ProductFailure as error:
                diagnostic_event("legal_exercise", "error", error, sys._getframe())
                # A positively observed functional refusal has a valid report.
                # Still require cache verification and native cleanup below.
                legal.terminal(args, "product_failure", str(error))
            except Exception as error:
                diagnostic_event("legal_exercise", "error", error, sys._getframe())
                # Locator/timeouts, Windows/driver errors and unclassified
                # observations cannot establish a product verdict.
                legal.terminal(args, "infrastructure_failure", "unclassified_probe_failure")
                raise Failure("native Windows legal acceptance ACC-01 infrastructure failed") from None
            else:
                diagnostic_event("legal_exercise", "ok", caller=sys._getframe())
        return paths

    paths = {}
    if args.phase == "cold":
        original = wait_ready(driver, False)
        check("M8 was not the default engine", original["contextual"]["detection_engine"] == "m8")
        check("a NeMo file appeared before model selection", not list(args.models.rglob("encoder.onnx")))
    paths.update(verify_cache(args.models, False))

    if args.phase == "cold":
        # Test the requested build capability separately from the backend
        # actually serving the real GLiNER request on a GPU-less runner.
        cuda = args.backend == "cuda"
        check("incorrect compiled GPU capability", original["cuda_compiled"] is cuda)
        expected_probe = "unavailable" if cuda else "forced_cpu"
        check("incorrect hosted runner probe status",
              original["accelerator_probe"]["state"] == expected_probe)
        qualify_offline_ui(args, driver)
        device = status()["inference_devices"][0]
        check("native GLiNER did not report the expected CPU route",
              device["used"] == "cpu"
              and device["requested"] == ("auto" if cuda else "cpu")
              and (device["fallback"] in ("unsupported", "driver_unavailable")
                   if cuda else device["fallback"] is None))

    else:
        # The previous cold run ends in NeMo 4B. Select M8 for one real
        # post-restart review while only this application is offline.
        driver.script("""
            return window.__TAURI_INTERNALS__.invoke('set_model_preferences', {
              preferences: {detection_engine: 'm8', inference_device: 'cpu',
                contextual_enabled: false, augmentation_enabled: false, automatic_downloads: true},
            });
        """)
        wait_ready(driver, False)
        qualify_offline_ui(args, driver)

    if args.backend == "cpu":
        select({
            "automatic_downloads": True,
            "contextual_enabled": False,
            "augmentation_enabled": False,
            "detection_engine": "nemo",
            "nemo_profile": "legal_fr",
            "nemo_llm_enabled": False,
            # Deliberately use an older CUDA choice and verify the effective CPU.
            "inference_device": "cuda",
        })

        def no_qwen_ready():
            current = status()
            check("Qwen opt-out was not retained", current["contextual"]["nemo_llm_enabled"] is False)
            check("CPU-only build reported a CUDA probe capability", current["cuda_compiled"] is False)
            for cache in ("cache", "qwen3_cache"):
                check("Qwen cache touched while disabled", current["contextual"][cache]["state"] == "idle")
            if current["nemo"]["state"] == "failed":
                raise Failure("GLiNER2 provisioning failed with Qwen disabled")
            return current["nemo"]["state"] == "ready"

        readiness.eventually(1200, no_qwen_ready, "GLiNER2 did not become ready while Qwen was disabled")
        native_review(False)
        device = status()["nemo_inference_device"]
        check("an old CUDA preference was not ignored in CPU-only",
              device["requested"] == device["used"] == "cpu" and device["fallback"] is None)
        if args.phase == "cold":
            check("disabled Qwen was downloaded before opt-in", not list(args.models.rglob("*.gguf")))

    for selection, cache_name, pin in (
        ("qwen_2_5_1_5b", "cache", small),
        ("qwen_3_4b_instruct_2507", "qwen3_cache", large),
    ):
        preferences = {
            "automatic_downloads": True,
            "contextual_enabled": False,
            "augmentation_enabled": False,
            "detection_engine": "nemo",
            "nemo_profile": "legal_fr",
            "nemo_llm": selection,
            "nemo_llm_enabled": True,
            "nemo_prompt_profile": "qwen_compact",
            "inference_device": "cpu",
        }
        select(preferences)
        deadline = time.monotonic() + 1200
        while time.monotonic() < deadline:
            current = status()
            # This field is kept independent of both contextual Qwen caches.
            states = [current["nemo"]["state"], current["contextual"][cache_name]["state"]]
            if "failed" in states:
                raise Failure("native NeMo model provisioning failed: " + selection)
            if states == ["ready", "ready"]:
                break
            time.sleep(1.0)
        else:
            raise Failure("native NeMo models did not become ready: " + selection)
        check("native settings did not select NeMo", current["contextual"]["detection_engine"] == "nemo")
        check("native settings did not select the intended Qwen", current["contextual"]["nemo_llm"] == selection)
        model = args.models / pin["version"] / pin["file"]
        paths[model.relative_to(args.models).as_posix()] = verify(model, pin)
        if args.phase == "cold" and pin is small:
            check("unselected Qwen3 was downloaded", not (args.models / large["version"] / large["file"]).exists())
        if args.backend == "cpu" and args.phase == "offline" and pin is small:
            native_review(True)
    for file in gliner["files"]:
        path = args.models / "gliner2" / gliner["version"] / file["name"]
        paths[path.relative_to(args.models).as_posix()] = verify(path, file)
    return paths


def qualify(args, driver):
    check("the staged application was already running", not process_ids(args.application))
    try:
        driver.start(args.application)
    except Failure:
        # Count only the exact staged app; never log machine paths or raw errors.
        try:
            visible_processes = len(process_ids(args.application))
        except (Failure, OSError, subprocess.SubprocessError):
            visible_processes = "unavailable"
        print(f"Native cache {args.phase}: staged app processes after startup failure: {visible_processes}", flush=True)
        raise
    if args.medium_token is not None:
        identities = process_ids(args.application)
        check("expected one live staged application", len(identities) == 1)
        verify_medium_process("pseudocraft", next(iter(identities)), args.medium_token)
    if args.nemo_eval:
        files = nemo_eval_cache(args, driver)
        existing = process_ids(args.application)
        check("native process not detected", existing)
        driver.stop()
        for _ in range(80):
            if not (existing & process_ids(args.application)):
                return files
            time.sleep(0.25)
        raise Failure("native model probe process did not close")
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
    parser.add_argument("--nemo-eval", action="store_true")
    parser.add_argument("--s2", action="store_true")
    parser.add_argument("--legal-acceptance", action="store_true")
    parser.add_argument("--backend", choices=("cpu", "cuda"), default="cuda")
    parser.add_argument("--phase", choices=("cold", "offline"), required=True)
    parser.add_argument("--evidence", type=Path, required=True)
    args = parser.parse_args()
    if args.s2 and (not args.nemo_eval or args.backend != "cpu"):
        parser.error("--s2 requires the isolated CPU NeMo scenario")
    if args.legal_acceptance and (not args.s2 or args.phase != "offline"):
        parser.error("--legal-acceptance requires the offline S2 scenario")
    check("requires an ephemeral hosted Windows runner",
          os.name == "nt" and os.environ.get("GITHUB_ACTIONS") == "true"
          and os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted")
    args.medium_token = (verify_medium_process("python", os.getpid())
                         if os.environ.get("PSEUDOCRAFT_CACHE_REQUIRE_MEDIUM") == "1" else None)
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
    controller = Driver(f"http://127.0.0.1:{port}", diagnose_session_start=True)
    if args.s2:
        instrument_driver(controller)
    with subprocess.Popen([str(args.driver), f"--port={port}", "--allowed-ips=127.0.0.1"],
                          stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL) as gateway:
        try:
            if args.medium_token is not None:
                verify_medium_process("edgedriver", gateway.pid, args.medium_token)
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
    try:
        main()
    except Exception as error:
        frame = None
        trace = error.__traceback__
        while trace is not None:
            frame = trace.tb_frame
            trace = trace.tb_next
        diagnostic_event("probe", "error", error, frame)
        raise
