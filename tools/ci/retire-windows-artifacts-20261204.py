"""One-off approved withdrawal. Never targets runs, releases, branches or files."""
import io
import json
from pathlib import Path
import subprocess
import sys
import zipfile

ROOT = 'repos/XavBertrand/pseudocraft/actions/artifacts/'
INVENTORY = Path('docs/audits/windows-artifact-retirement-20261204.json')
OUT = Path('retirement-evidence')
REPORTS = {'ci-synthetic.json', 'sha256sums.txt', 'isolation-non-qualifiee.txt',
           'runtime-assets.json', 'measured-graph.json', 'network-boundary.md',
           'qualification.md'}


def api(entry, method='GET', archive=False):
    route = ROOT + str(entry['id']) + ('/zip' if archive else '')
    return subprocess.run(['gh', 'api', '--method', method, route],
                          check=True, stdout=subprocess.PIPE).stdout


def verify(entry):
    meta = json.loads(api(entry))
    run = meta.get('workflow_run', {})
    if not (meta['id'] == entry['id'] and meta['name'] == entry['name']
            and meta['digest'] == entry['digest'] and run.get('id') == entry['run']
            and run.get('head_sha') == entry['sha']):
        raise RuntimeError(f"Metadata mismatch: {entry['id']}")


def preserve(entries):
    OUT.mkdir(exist_ok=True)
    (OUT / 'inventory.json').write_bytes(INVENTORY.read_bytes())
    for entry in entries:
        verify(entry)
        if not (entry['name'].startswith('PseudoCraft-PDFium-')
                or entry['name'] == 'PseudoCraft-M2-GLiNER-Windows-x64'):
            continue
        with zipfile.ZipFile(io.BytesIO(api(entry, archive=True))) as z:
            reports = {}
            for member in z.infolist():
                key = Path(member.filename).name.lower()
                if key not in REPORTS or member.is_dir():
                    continue
                if key in reports or member.file_size > 262144:
                    raise RuntimeError(f"Unexpected report archive member: {entry['id']}")
                reports[key] = z.read(member).decode('utf-8-sig')
            if not reports:
                raise RuntimeError(f"No report or digest recovered: {entry['id']}")
        (OUT / f"report-{entry['id']}.json").write_text(json.dumps(reports, ensure_ascii=False))
    print(f"Verified {len(entries)} targets; preserved report text and digest metadata.")


def retire(entries):
    failures = []
    for entry in entries:
        try:
            verify(entry)
            api(entry, method='DELETE')
            print(f"Deleted artifact {entry['id']} (run {entry['run']}); run and logs retained.")
        except (RuntimeError, subprocess.CalledProcessError) as error:
            failures.append(entry['id'])
            print(error, file=sys.stderr)
    print(f"Removed {len(entries) - len(failures)}/{len(entries)}; failures: {failures}")
    if failures:
        sys.exit(1)


if __name__ == '__main__':
    entries = json.loads(INVENTORY.read_text())
    {'preserve': preserve, 'retire': retire}[sys.argv[1]](entries)
