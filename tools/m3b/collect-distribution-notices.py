#!/usr/bin/env python3
"""Stage third-party license records for the Windows package, not runtime code."""

import argparse
from concurrent.futures import ThreadPoolExecutor
from functools import lru_cache
import hashlib
import io
import json
from pathlib import Path
import re
import shutil
import subprocess
import tomllib
import urllib.request
from zipfile import ZipFile

ROOT = Path(__file__).resolve().parents[2]
DESKTOP = ROOT / "apps/desktop"
WINDOWS = "x86_64-pc-windows-msvc"
WINDOWS_GRAPHS = [
    (["--features", "anonymapp/experimental"], ["-p", "anonymapp", "--features", "experimental"]),
    (
        ["--manifest-path", "crates/pdfium-worker/Cargo.toml", "--features", "windows-confined"],
        ["--manifest-path", "crates/pdfium-worker/Cargo.toml", "--features", "windows-confined"],
    ),
]
NPM_SHIPPED = {
    "@fontsource-variable/inter", "@tauri-apps/api", "lucide-react", "react", "react-dom", "scheduler", "tailwindcss"
}
NOTICE = re.compile(r"^(?:licen[cs]e|copying|notice|copyright|unlicense|legal|authors)(?:$|[_. -])", re.I)


def cargo(*args):
    return subprocess.check_output(["cargo", *args], cwd=ROOT, encoding="utf-8")


def linked_packages(cuda_worker=False, audio_worker=False):
    packages = {}
    graphs = list(WINDOWS_GRAPHS)
    if audio_worker:
        graphs[0] = (["--features", "anonymapp/experimental,anonymapp/audio"],
                     ["-p", "anonymapp", "--features", "experimental,audio"])
        worker = ["--manifest-path", "crates/audio-worker/Cargo.toml"]
        graphs.append((worker, worker))
    if cuda_worker:
        graphs[0] = (["--features", "anonymapp/experimental,anonymapp/cuda"],
                     ["-p", "anonymapp", "--features", "experimental,cuda"])
        worker = ["--manifest-path", "tools/qwen-cuda-worker/Cargo.toml"]
        graphs.append((worker, worker))
    for meta_args, tree_args in graphs:
        meta = json.loads(cargo("metadata", "--locked", "--format-version", "1",
                                "--filter-platform", WINDOWS, *meta_args))
        tree = cargo("tree", "--locked", "--target", WINDOWS, "-e", "normal,no-proc-macro",
                     "--prefix", "none", "--format", "{p}", *tree_args)
        selected = set()
        for line in tree.splitlines():
            match = re.match(r"^(\S+) v(\S+)", line)
            if not match:
                raise RuntimeError(f"Unrecognized cargo tree row: {line!r}")
            selected.add(match.groups())
        for name, version in sorted(selected):
            matches = [p for p in meta["packages"] if (p["name"], p["version"]) == (name, version)]
            if len(matches) != 1:
                raise RuntimeError(f"Cannot unambiguously resolve licenses for {name} {version}")
            package = matches[0]
            if package["source"]:  # No license assumed for first-party code.
                packages[package["id"]] = package
    return sorted(packages.values(), key=lambda p: (p["name"], p["version"], p["source"]))


def top_notices(root):
    for path in sorted(root.iterdir()):
        if path.is_file() and NOTICE.match(path.name):
            yield path
        elif path.is_dir() and path.name.casefold() in {"licenses", "licences"}:
            yield from sorted(p for p in path.rglob("*") if p.is_file())


def copy_paths(base, paths, dest):
    copied = []
    for path in sorted(set(paths)):
        relative = path.relative_to(base)
        target = dest / relative
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(path, target)
        copied.append(relative.as_posix())
    return copied


@lru_cache(maxsize=None)
def pinned_bytes(url, expected, limit):
    with urllib.request.urlopen(url, timeout=30) as f:
        data = f.read(limit + 1)
    if len(data) > limit or hashlib.sha256(data).hexdigest() != expected:
        raise RuntimeError(f"Pinned license asset does not match: {url}")
    return data


def pinned_notices(package, dest, pins):
    found = []
    for pin in pins.get(package, []):
        target = dest / "upstream" / pin["file"]
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(pinned_bytes(pin["url"], pin["sha256"], 256 * 1024))
        found.append("upstream/" + pin["file"])
    return found


def rust_notices(package, dest):
    root = Path(package["manifest_path"]).parent
    paths = list(top_notices(root))
    if package.get("license_file"):
        path = (root / package["license_file"]).resolve()
        if path.is_relative_to(root) and path.is_file():
            paths.append(path)
    copied = copy_paths(root, paths, dest)
    # Cargo workspace licenses may be inherited outside the package directory.
    if package["source"].startswith("git+"):
        parent = root
        while parent != parent.parent and not (parent / ".git").exists():
            parent = parent.parent
        if not (parent / ".git").exists():
            raise RuntimeError(f"Cannot identify pinned Git checkout for {package['id']}")
        inherited = [p for p in sorted(parent.iterdir()) if p.is_file() and NOTICE.match(p.name)]
        copied += ["workspace/" + n for n in copy_paths(parent, inherited, dest / "workspace")]
    name = package["name"]
    # Independently licensed resources/code not covered by the crate SPDX field.
    extra = {
        "hayro-interpret": ["assets/LICENSE_FOXIT", "assets/CGATS_LICENSE.txt", "assets/README.md"],
        "hayro-cmap": ["assets/LICENSE.txt"],
        "onig_sys": ["oniguruma/COPYING"],
        "llama-cpp-sys-2": ["llama.cpp/LICENSE"],
        # What the transcription engine builds into its executable.
        "transcribe-cpp-sys": ["THIRD-PARTY-LICENSES.md", "ggml/LICENSE",
                               "src/third_party/miniz/LICENSE", "src/third_party/silero_vad/LICENSE"],
    }.get(name, [])
    for rel in extra:
        if not (root / rel).is_file():
            raise RuntimeError(f"Required source notice missing: {name}/{rel}")
    copied += copy_paths(root, [root / n for n in extra], dest)
    return copied


def install_mpl_source(out, audio=False):
    locked = tomllib.loads((ROOT / "Cargo.lock").read_text(encoding="utf-8"))["package"]
    pins = [p for p in locked if (p["name"], p["version"]) == ("option-ext", "0.2.0")
            or (audio and p["name"].startswith("symphonia"))]
    out.mkdir(parents=True, exist_ok=True)
    text = "Sources under the Mozilla Public License 2.0, provided at no charge.\n"
    for pin in pins:
        name, version = pin["name"], pin["version"]
        url = f"https://static.crates.io/crates/{name}/{name}-{version}.crate"
        data = pinned_bytes(url, pin["checksum"], 1 << 20)
        (out / f"{name}-{version}.crate").write_bytes(data)
        text += (
            f"\n{name} {version}\n"
            f"The accompanying .crate is the exact Rust source package (a gzip tar archive).\n"
            f"Extract it with tar -xzf {name}-{version}.crate.\n"
            f"Original published source: {url}\n"
            f"SHA-256: {pin['checksum']}\n"
            f"See ../rust/{name}-{version}/ for its license and notices.\n"
        )
    (out / "SOURCES.txt").write_text(text, encoding="utf-8")


def model_pins(audio):
    """The notice and licence files of the models, from the pins the application
    itself installs them with: a changed pack cannot keep an old notice."""
    service = ROOT / "crates/anonym-service/src"
    base = json.loads((service / "base_pack.json").read_text(encoding="utf-8"))
    url = f"https://huggingface.co/{base['repository']}/resolve/{base['revision']}"
    pins = [("gliner25", f["name"], f"{url}/{f['name']}", f["sha256"])
            for f in base["files"] if f["name"] in ("LICENSE", "LICENSE.mDeBERTa", "NOTICE")]
    expected = 3
    if audio:
        source = (service / "audio_pack.rs").read_text(encoding="utf-8")
        urls = {macro: address + revision for macro, address, revision in re.findall(
            r'macro_rules! (\w+) \{.*?"(https://[^"]+)",\s*"([0-9a-f]{40})/"', source, re.S)}
        for folder, kind, sha, macro, file in re.findall(
                r'name: "(parakeet-ultra|nemotron-diarization)\.(LICENSE|NOTICE)",\s*bytes: [0-9_]+,\s*'
                r'sha256: "([0-9a-f]{64})",\s*url: (\w+)!\("(\w+)"\)', source):
            pins.append((folder, kind, f"{urls[macro]}/{file}", sha))
        expected += 4
    if len(pins) != expected:
        raise RuntimeError("A model notice is no longer pinned where it was")
    return pins


def install_model_notices(out, audio):
    for folder, name, url, sha in model_pins(audio):
        (out / "models" / folder).mkdir(parents=True, exist_ok=True)
        (out / "models" / folder / name).write_bytes(pinned_bytes(url, sha, 64 * 1024))
    (out / "models/ocr").mkdir(parents=True)
    for name in ("OCR-MODEL-NOTICE.md", "ocr-model-release.json"):
        source = ROOT / "tools/m3b" / ("licenses" if name.endswith(".md") else "") / name
        shutil.copyfile(source, out / "models/ocr" / name)
    shutil.copyfile(ROOT / "tools/m3b/licenses/MODELS.md", out / "MODELS.md")


def install_webview_loader_notices(out):
    # The Microsoft SDK loader is linked into the app by webview2-com-sys.
    # Only the two original SDK notices, never the runtime or a DLL, are staged.
    url = ("https://api.nuget.org/v3-flatcontainer/microsoft.web.webview2/1.0.3650.58/"
           "microsoft.web.webview2.1.0.3650.58.nupkg")
    expected = "911a472128c82ac8baa0c486c23342cc9dd6e7dc50d754e676726642ca065c60"
    out.mkdir(parents=True)
    with ZipFile(io.BytesIO(pinned_bytes(url, expected, 32 * 1024 * 1024))) as sdk:
        for name in ("LICENSE.txt", "NOTICE.txt"):
            (out / name).write_bytes(sdk.read(name))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("destination", type=Path)
    parser.add_argument("--cuda-worker", action="store_true")
    parser.add_argument("--audio-worker", action="store_true")
    parser.add_argument("--models", action="store_true")
    args = parser.parse_args()
    out = args.destination
    out.mkdir(parents=True)
    groups = json.loads((ROOT / "tools/m3b/licenses/windows-upstream-notice-pins.json").read_text(encoding="utf-8"))
    pins = {name: group["notices"] for group in groups for name in group["packages"]}
    shutil.copyfile(ROOT / "tools/m3b/licenses/windows-upstream-notice-pins.json",
                    out / "windows-upstream-notice-pins.json")
    packages = linked_packages(args.cuda_worker, args.audio_worker)
    package_names = {f"{p['name']}-{p['version']}" for p in packages}
    native_notices = {"nsis-3.10", "nsis-tauri-utils-0.6.1"}
    downloads = {(pin["url"], pin["sha256"], 256 * 1024)
                 for name in package_names | native_notices for pin in pins.get(name, [])}
    with ThreadPoolExecutor(max_workers=8) as pool:
        list(pool.map(lambda spec: pinned_bytes(*spec), sorted(downloads)))
    rows = []
    missing = []
    # The qualified NeMo port is now linked into the native application.
    # Its first-party path dependency is not returned by linked_packages().
    if "pcre2-sys-0.2.10" in package_names:
        nemo_notice_root = ROOT / "tools/nemo-compatible/licenses"
        for folder, filename, project, license_name, source in (
            ("nemo-anonymizer", "NeMo-Anonymizer-Apache-2.0.txt", "NeMo Anonymizer port",
             "Apache-2.0",
             "https://github.com/NVIDIA-NeMo/Anonymizer/tree/9fbf71351c4a5b9c94334eb655e6c8f6f7579bc9"),
            ("pcre2-10.46", "PCRE2-10.46-LICENCE.md", "PCRE2 10.46 (vendored by pcre2-sys)",
             "BSD-3-Clause WITH PCRE2-exception",
             "https://github.com/PCRE2Project/pcre2/blob/b2bd4254b379b9d7dc9a3dda060a7e27009ccdff/LICENCE.md"),
        ):
            dest = out / "native" / folder
            names = copy_paths(nemo_notice_root, [nemo_notice_root / filename], dest)
            rows.append({"package": project, "ecosystem": "native", "license": license_name,
                         "source": source, "notices": [f"native/{folder}/{n}" for n in names]})
    for p in packages:
        name = f"{p['name']}-{p['version']}"
        dest = out / "rust" / name
        notices = rust_notices(p, dest) + pinned_notices(name, dest, pins)
        rows.append({"package": name, "ecosystem": "Rust", "license": p["license"],
                     "source": p["source"] if p["source"].startswith("git+") else
                               f"https://crates.io/crates/{p['name']}/{p['version']}",
                     "notices": [f"rust/{name}/{n}" for n in notices]})
        if not notices:
            missing.append(f"Rust {name}")
    lock = json.loads((DESKTOP / "package-lock.json").read_text(encoding="utf-8"))["packages"]
    prod = {p.removeprefix("node_modules/") for p, spec in lock.items() if p and not spec.get("dev")}
    if not prod <= NPM_SHIPPED:
        raise RuntimeError("Review and identify the new JavaScript production dependencies")
    for name in sorted(NPM_SHIPPED):
        spec = lock[f"node_modules/{name}"]
        folder = name.removeprefix("@").replace("/", "-") + "-" + spec["version"]
        root = DESKTOP / "node_modules" / name
        notices = copy_paths(root, list(top_notices(root)), out / "npm" / folder)
        rows.append({"package": name + "@" + spec["version"], "ecosystem": "npm",
                     "license": spec["license"], "source": spec["resolved"],
                     "notices": [f"npm/{folder}/{n}" for n in notices]})
        if not notices:
            missing.append(f"npm {name}")
    for name in sorted(native_notices):
        if not pinned_notices(name, out / "native" / name, pins):
            raise RuntimeError(f"No installer notice pinned for {name}")
    install_mpl_source(out / "sources", args.audio_worker)
    install_webview_loader_notices(out / "native" / "webview2-sdk-1.0.3650.58")
    if args.models:
        install_model_notices(out, args.audio_worker)
    for name in ("WINDOWS-REDISTRIBUTION.md", "windows-redistribution.json", "HAYRO-ASSET-ATTRIBUTION.txt",
                 "WINDOWS-NATIVE-SOURCES.md", "NSIS-System-x86-MIT.txt"):
        shutil.copyfile(ROOT / "tools/m3b/licenses" / name, out / name)
    # Open-data name lists embedded by the name dictionary feature.
    shutil.copyfile(ROOT / "crates/anonym-core/data/names/LICENSES.md", out / "NAME-LISTS-LICENSES.md")
    shutil.copyfile(ROOT / "crates/anonym-core/data/places/LICENSES.md", out / "PLACE-LISTS-LICENSES.md")
    (out / "index.json").write_text(json.dumps({"packages": rows, "without_notice_file": missing},
                                              indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    print(f"Collected {len(rows)} dependency records; {len(missing)} require separate review")
    for item in missing:
        print(f"No license file collected: {item}")


if __name__ == "__main__":
    main()
