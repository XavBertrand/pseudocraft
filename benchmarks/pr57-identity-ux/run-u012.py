"""Native WebView2 orchestration. Measurement requires a real app scenario."""
import argparse
import importlib.util
import json
import os
from pathlib import Path
import socket
import subprocess
import sys
import time

from native_measure import NativeEvidence

def load_module(name, path):
    spec = importlib.util.spec_from_file_location(name, path)
    if not spec or not spec.loader:
        raise RuntimeError("Missing WebView2 module")
    m = importlib.util.module_from_spec(spec)
    sys.modules[name] = m
    spec.loader.exec_module(m)
    return m

def main():
    p = argparse.ArgumentParser(description=__doc__)
    for name in ('application','driver','work','evidence','root'):
        p.add_argument('--'+name, type=Path, required=True)
    modes=p.add_mutually_exclusive_group()
    modes.add_argument('--smoke', action='store_true')
    modes.add_argument('--initial-decision', action='store_true')
    a = p.parse_args()
    if os.name != 'nt' or os.environ.get('RUNNER_ENVIRONMENT') != 'github-hosted':
        p.error('requires ephemeral interactive Windows')
    fixture = Path(os.environ["RUNNER_TEMP"]) / "pc57-grouped-fixture"
    if not all((fixture / rel).is_file() for rel in ('capture.json','texts/UI-1.txt','texts/UI-2.txt')):
        p.error('synthetic app fixture missing prior to starting the executable')
    script_root = a.root/'scripts/windows-webview-e2e'
    sys.path.insert(0, str(script_root.resolve()))
    w = load_module('run', script_root/'run.py')
    if a.smoke or a.initial_decision:
        from native_startup_smoke import check_startup
        smoke = {}
    else:
        hooks = load_module('identity_ui_scenario', Path(__file__).with_name('identity_ui_scenario.py'))
        score = load_module('score', Path(__file__).with_name('score.py'))
    for mode, value in (("U0", None), ("U1", "A"), ("U2", "A5")):
        work = a.work/mode
        work.mkdir()
        (work/'profile').mkdir()
        (work/'roaming').mkdir()
        (work/'local').mkdir()
        # The app recognizes only these fixed per-arm paths in the guarded
        # fixture build; LOCALAPPDATA alone is not authoritative on Windows.
        (fixture/('store-'+mode)).mkdir()
        env = os.environ.copy()
        env.update(PC57_GROUPED_FIXTURE="1",PC57_GROUPED_STORE=mode,
                   APPDATA=str((work/'roaming').resolve()),
                   LOCALAPPDATA=str((work/'local').resolve()),
                   WEBVIEW2_USER_DATA_FOLDER=str((work/'profile').resolve()))
        if value is None:
            env.pop("PSEUDOCRAFT_RESEARCH_GROUPS", None)
        else:
            env["PSEUDOCRAFT_RESEARCH_GROUPS"] = value
        trace = NativeEvidence(mode, "native-"+mode)
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            port = sock.getsockname()[1]
        browser = w.Driver(f"http://127.0.0.1:{port}")
        with subprocess.Popen([str(a.driver.resolve()),f"--port={port}","--allowed-ips=127.0.0.1"],
                              env=env,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL) as gateway:
            try:
                for _ in range(80):
                    if gateway.poll() is not None:
                        raise RuntimeError('EdgeDriver exited before startup')
                    try:
                        if browser.cmd('/status',timeout=1)['ready']:
                            break
                    except (w.Failure,OSError,KeyError,TypeError):
                        pass
                    time.sleep(.2)
                else:
                    raise RuntimeError('EdgeDriver readiness timeout')
                browser.start(a.application.resolve())
                browser.step("waiting for native app, " + mode)
                browser.wait_for("""
                    const nativeOrigin = ['http://tauri.localhost', 'https://tauri.localhost',
                        'tauri://localhost'].includes(location.protocol + '//' + location.host);
                    return nativeOrigin && typeof window.__TAURI_INTERNALS__?.invoke === 'function'
                        && !!document.querySelector('main');
                """, "real Tauri page and native bridge")
                browser.step("native app and bridge ready, " + mode)
                if a.smoke or a.initial_decision:
                    smoke[mode]=check_startup(browser,w,a.application.resolve(),fixture,trace,work,a.evidence,
                                               open_group=not a.initial_decision)
                    browser.screenshot(a.evidence/(mode + '-startup-UI1.png'))
                    if a.initial_decision:
                        from native_partial_review import lucie_first_decision
                        start=len(trace.events)
                        smoke[mode]['first_decision']=lucie_first_decision(browser,w,fixture,trace,a.evidence)
                        smoke[mode]['first_decision']['recorded_physical_stimuli']=sum(
                            e['kind']=='physical' and e.get('target_kind')!='verification_only_fold'
                            for e in trace.events[start:])
                        (a.evidence/(mode + '-first-decision.json')).write_text(json.dumps(smoke[mode]['first_decision'])+'\n',encoding='utf-8')
                        browser.screenshot(a.evidence/(mode + '-first-decision-UI1.png'))
                else:
                    manifest=hooks.drive(browser,w,a.application.resolve(),work,fixture,trace)
                    trace.write(a.evidence/mode, **manifest)
            finally:
                try:
                    if browser.session:
                        browser.stop()
                finally:
                    if gateway.poll() is None:
                        gateway.terminate()
    if a.smoke or a.initial_decision:
        (a.evidence/('first-decision.json' if a.initial_decision else 'startup-smoke.json')).write_text(json.dumps({
            'status':('first_native_decision_only' if a.initial_decision else 'native_startup_only'),
            'native_runtime':'webview2',
            'model_preferences_disabled':True,'modes':smoke})+'\n',encoding='utf-8')
        return
    reports=score.compare([score.load(a.evidence/mode) for mode in ('U0','U1','U2')])
    (a.evidence/'comparison.json').write_text(json.dumps(reports,ensure_ascii=False)+'\n',encoding='utf-8')
    (a.evidence/'qualification.json').write_text(json.dumps({
        'status':'pass','native_runtime':'webview2',
        'model_calls':0,'modes':['U0','U1','U2']})+'\n',encoding='utf-8')

if __name__ == '__main__':
    main()
