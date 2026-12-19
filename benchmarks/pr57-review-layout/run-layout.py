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
    a = p.parse_args()
    if os.name != 'nt' or os.environ.get('RUNNER_ENVIRONMENT') != 'github-hosted':
        p.error('requires ephemeral interactive Windows')
    fixture = Path(os.environ["RUNNER_TEMP"]) / "pc57-grouped-fixture"
    if not all((fixture / rel).is_file() for rel in ('capture.json','texts/UI-1.txt','texts/UI-2.txt')):
        p.error('synthetic app fixture missing prior to starting the executable')
    script_root = a.root/'scripts/windows-webview-e2e'
    sys.path.insert(0, str(script_root.resolve()))
    sys.path.insert(0, str((a.root/'benchmarks/pr57-identity-ux').resolve()))
    w = load_module('run', script_root/'run.py')
    from native_measure import NativeEvidence
    from native_review_actions import goto_review, group_click
    from walk import walk_open_group
    results = {}
    for mode, value in (("U1", "A"),):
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
                goto_review(browser,w,a.application.resolve(),fixture,trace,'UI-2')
                gid=browser.wait_for("""
                    const groups=[...document.querySelectorAll('[data-identity-group]')]
                      .filter(card=>card.querySelector('[data-group-toggle]')?.textContent.includes('45 occurrences'));
                    return groups.length===1 ? groups[0].dataset.identityGroup : null;
                ""","one actionable 45-occurrence A card")
                group_click(browser,trace,gid,'data-group-toggle','open_group')
                browser.wait_for("""
                    const card=[...document.querySelectorAll('[data-identity-group]')].find(x=>x.dataset.identityGroup===arguments[0]);
                    return card?.querySelectorAll('[data-group-context]').length===45;
                ""","45 independent candidate context containers",gid)
                for case in ('runner_default','wxga','full_hd'):
                    # Normalize only UI scrolling outside the measured interval.
                    browser.script("""
                      const card=[...document.querySelectorAll('[data-identity-group]')].find(x=>x.dataset.identityGroup===arguments[0]);
                      card.querySelector('[data-group-context-scroll]').scrollTop=0;
                    """,gid)
                    browser.step("read-only layout traversal " + case)
                    r=walk_open_group(browser,w,a.application.resolve(),gid,case,a.evidence/case)
                    results[case]={'status':r.get('status','measured'), 'frames':r['frames']}
            finally:
                try:
                    if browser.session:
                        browser.stop()
                finally:
                    if gateway.poll() is None:
                        gateway.terminate()
    (a.evidence/'layout-run.json').write_text(json.dumps({
        'status':'native_layout_only','native_runtime':'webview2','model_preferences_disabled':True,
        'decisions_made':0,'fixture':'UI-2','mode':'A','cases':results})+'\n',encoding='utf-8')

if __name__ == '__main__':
    main()
