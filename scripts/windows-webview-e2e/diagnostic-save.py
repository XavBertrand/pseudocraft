#!/usr/bin/env python3
"""Focused native WebView2 diagnostic export check. Synthetic data only."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import ctypes
from ctypes import wintypes
import json
import os
from pathlib import Path
import socket
import subprocess
import tempfile
import time

from run import Driver, Failure, W3C_ELEMENT_FIELD, check, choose_option, literal, process_ids

SAVE_TITLE = "Enregistrer le diagnostic local / Save local diagnostic"
SYNTHETIC = "Correspondance fictive. Courriel : preuve@domaine.invalid.\r\n" * 24
LABELS = {
    "summary": ("Exporter le diagnostic JSON", "pseudocraft-diagnostic-revue.json"),
    "detailed": ("Exporter la trace détaillée locale", "pseudocraft-trace-revue-locale.json"),
}


def button(label):
    return "//button[normalize-space(.)=" + literal(label) + "]"


def keys(driver, value):
    driver.cmd(driver.session + "/actions", {"actions": [
        {"id": "diagnostic-keyboard", "type": "key", "actions": [
            {"type": "keyDown", "value": value}, {"type": "keyUp", "value": value},
        ]},
    ]}, timeout=25)


def activate(driver, xpath, method):
    element = {W3C_ELEMENT_FIELD: driver.locate(xpath)}
    driver.scroll_to(element[W3C_ELEMENT_FIELD])
    check("dialog control is not visible or is occluded", driver.script("""
        const el = arguments[0], r = el.getBoundingClientRect();
        const x = r.left + r.width / 2, y = r.top + r.height / 2;
        return r.width > 0 && r.height > 0 && el.contains(document.elementFromPoint(x,y));
    """, element))
    if method == "click":
        driver.click(xpath)
        return
    for _ in range(160):
        if driver.script("return document.activeElement === arguments[0];", element):
            keys(driver, "\ue007")  # W3C Enter; focus must have been reached via native Tab.
            return
        keys(driver, "\ue004")
    raise Failure("diagnostic control unreachable with keyboard Tab")


def win32():
    # Keep imports portable so --help and fixture logic can run on Linux.
    lib = ctypes.WinDLL("user32", use_last_error=True)
    hwnd = wintypes.HWND
    visitor = ctypes.WINFUNCTYPE(wintypes.BOOL, hwnd, wintypes.LPARAM)
    specs = {
        "EnumWindows": ([visitor, wintypes.LPARAM], wintypes.BOOL),
        "EnumChildWindows": ([hwnd, visitor, wintypes.LPARAM], wintypes.BOOL),
        "GetWindowThreadProcessId": ([hwnd, ctypes.POINTER(wintypes.DWORD)], wintypes.DWORD),
        "GetWindowTextW": ([hwnd, wintypes.LPWSTR, ctypes.c_int], ctypes.c_int),
        "GetClassNameW": ([hwnd, wintypes.LPWSTR, ctypes.c_int], ctypes.c_int),
        "GetWindow": ([hwnd, wintypes.UINT], hwnd),
        "GetParent": ([hwnd], hwnd),
        "GetDlgCtrlID": ([hwnd], ctypes.c_int),
        "GetDlgItem": ([hwnd, ctypes.c_int], hwnd),
        "IsWindow": ([hwnd], wintypes.BOOL),
        "IsWindowVisible": ([hwnd], wintypes.BOOL),
        "IsWindowEnabled": ([hwnd], wintypes.BOOL),
        "PostMessageW": ([hwnd, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM], wintypes.BOOL),
        "SendMessageTimeoutW": ([hwnd, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM,
                                wintypes.UINT, wintypes.UINT, ctypes.POINTER(ctypes.c_size_t)], hwnd),
    }
    for name, (args, returns) in specs.items():
        fn = getattr(lib, name)
        fn.argtypes, fn.restype = args, returns
    return lib, visitor


def require_full_hd():
    lib = ctypes.WinDLL("user32", use_last_error=True)
    lib.GetSystemMetrics.argtypes, lib.GetSystemMetrics.restype = ([ctypes.c_int], ctypes.c_int)
    lib.SetThreadDpiAwarenessContext.argtypes, lib.SetThreadDpiAwarenessContext.restype = (
        [wintypes.HANDLE], wintypes.HANDLE)
    previous = lib.SetThreadDpiAwarenessContext(ctypes.c_void_p(-4))
    check("per-monitor Windows DPI context unavailable", previous)
    try:
        if lib.GetSystemMetrics(0) >= 1920 and lib.GetSystemMetrics(1) >= 1080:
            return
        check("primary display below 1920x1080; configure the isolated Windows desktop",
              os.environ.get("GITHUB_ACTIONS") == "true"
              and os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted")
        # Only a disposable hosted desktop may be changed automatically.
        # DEVMODEW display branch, 220 bytes under the Windows ABI.
        class DisplayMode(ctypes.Structure):
            _fields_ = [
                ("dev", wintypes.WCHAR * 32), ("spec", wintypes.WORD),
                ("driver", wintypes.WORD), ("size", wintypes.WORD), ("extra", wintypes.WORD),
                ("fields", wintypes.DWORD), ("position", wintypes.POINT),
                ("orientation", wintypes.DWORD), ("fixed", wintypes.DWORD),
                ("printFields", wintypes.SHORT * 5), ("form", wintypes.WCHAR * 32),
                ("logPixels", wintypes.WORD), ("bits", wintypes.DWORD),
                ("width", wintypes.DWORD), ("height", wintypes.DWORD),
                ("flags", wintypes.DWORD), ("frequency", wintypes.DWORD),
                ("icmMethod", wintypes.DWORD), ("icmIntent", wintypes.DWORD),
                ("mediaType", wintypes.DWORD), ("ditherType", wintypes.DWORD),
                ("reserved1", wintypes.DWORD), ("reserved2", wintypes.DWORD),
                ("panningWidth", wintypes.DWORD), ("panningHeight", wintypes.DWORD),
            ]
        mode = DisplayMode()
        check("unexpected Windows DEVMODEW ABI", ctypes.sizeof(mode) == 220)
        mode.size = ctypes.sizeof(mode)
        lib.EnumDisplaySettingsW.argtypes = [wintypes.LPCWSTR, wintypes.DWORD, ctypes.POINTER(DisplayMode)]
        lib.EnumDisplaySettingsW.restype = wintypes.BOOL
        lib.ChangeDisplaySettingsW.argtypes = [ctypes.POINTER(DisplayMode), wintypes.DWORD]
        lib.ChangeDisplaySettingsW.restype = wintypes.LONG
        check("host display mode unavailable", lib.EnumDisplaySettingsW(None, 0xFFFFFFFF, ctypes.byref(mode)))
        mode.fields, mode.width, mode.height = 0x180000, 1920, 1080
        check("host display does not support 1920x1080",
              lib.ChangeDisplaySettingsW(ctypes.byref(mode), 2) == 0)  # CDS_TEST
        check("host could not switch to 1920x1080",
              lib.ChangeDisplaySettingsW(ctypes.byref(mode), 0) == 0)
        check("host primary screen remains below 1920x1080",
              lib.GetSystemMetrics(0) >= 1920 and lib.GetSystemMetrics(1) >= 1080)
    finally:
        lib.SetThreadDpiAwarenessContext(previous)


def resize_native(pid, width, height):
    # EdgeDriver WebView2 builds need not support Set Window Rect. Resize the
    # actual owner window by PID instead, and verify physical Win32 dimensions.
    lib, visitor = win32()
    lib.SetThreadDpiAwarenessContext.argtypes, lib.SetThreadDpiAwarenessContext.restype = (
        [wintypes.HANDLE], wintypes.HANDLE)
    lib.GetWindowRect.argtypes, lib.GetWindowRect.restype = (
        [wintypes.HWND, ctypes.POINTER(wintypes.RECT)], wintypes.BOOL)
    lib.SetWindowPos.argtypes, lib.SetWindowPos.restype = (
        [wintypes.HWND, wintypes.HWND, ctypes.c_int, ctypes.c_int, ctypes.c_int,
         ctypes.c_int, wintypes.UINT], wintypes.BOOL)
    lib.ShowWindow.argtypes, lib.ShowWindow.restype = (
        [wintypes.HWND, ctypes.c_int], wintypes.BOOL)
    hwnds = []

    @visitor
    def select(window, _):
        seen = wintypes.DWORD()
        lib.GetWindowThreadProcessId(window, ctypes.byref(seen))
        if seen.value == pid and lib.IsWindowVisible(window) and not lib.GetWindow(window, 4):
            caption = ctypes.create_unicode_buffer(256)
            lib.GetWindowTextW(window, caption, len(caption))
            if caption.value == "PseudoCraft":
                hwnds.append(window)
        return True

    previous = lib.SetThreadDpiAwarenessContext(ctypes.c_void_p(-4))  # Per Monitor v2
    check("per-monitor Windows DPI context unavailable", previous)
    try:
        lib.EnumWindows(select, 0)
        check("unique native PseudoCraft main window unavailable", len(hwnds) == 1)
        window = hwnds[0]
        lib.ShowWindow(window, 9)  # SW_RESTORE
        check("could not resize the native app", lib.SetWindowPos(
            window, None, 0, 0, width, height, 0x0014))  # NOZORDER | NOACTIVATE
        rect = wintypes.RECT()
        check("cannot read the native window dimensions", lib.GetWindowRect(window, ctypes.byref(rect)))
        check("requested native window dimensions not applied",
              (rect.right - rect.left, rect.bottom - rect.top) == (width, height))
    finally:
        lib.SetThreadDpiAwarenessContext(previous)


def native_save(pid, destination, expected_filename, title):
    lib, visitor = win32()

    def attr(fn, window):
        buffer = ctypes.create_unicode_buffer(256)
        fn(window, buffer, len(buffer))
        return buffer.value

    def owns(window):
        seen = wintypes.DWORD()
        return lib.GetWindowThreadProcessId(window, ctypes.byref(seen)) != 0 and seen.value == pid

    def scan(fn, *parents):
        found = []
        @visitor
        def append(window, _):
            found.append(window)
            return True
        fn(*parents, append, 0)
        return found

    def is_dialog(window):
        owner = lib.GetWindow(window, 4)  # GW_OWNER
        return (owns(window) and owner and owns(owner) and lib.IsWindowVisible(window)
                and attr(lib.GetClassNameW, window) == "#32770"
                and attr(lib.GetWindowTextW, window) == title)

    def send(window, message, first=0, second=0):
        result = ctypes.c_size_t()
        check("native filename message timed out", lib.SendMessageTimeoutW(
            window, message, first, second, 2, 2000, ctypes.byref(result)))
        return result.value

    def value(window):
        buffer = ctypes.create_unicode_buffer(32768)
        send(window, 0x000D, len(buffer), ctypes.addressof(buffer))  # WM_GETTEXT
        return buffer.value

    check("destination is not fresh and synthetic",
          destination.is_absolute() and not destination.exists()
          and destination.name in {filename for _, filename in LABELS.values()})
    deadline = time.monotonic() + 22
    while time.monotonic() < deadline:
        matching = [window for window in scan(lib.EnumWindows) if is_dialog(window)]
        check("multiple owned diagnostic Save dialogs", len(matching) <= 1)
        if matching:
            break
        time.sleep(0.1)
    else:
        raise Failure("process-owned native diagnostic Save dialog did not open")
    dialog = matching[0]
    try:
        # Validate by exact pinned default filename and its Win32 control,
        # not a screen position, clipboard, or focus in an unrelated window.
        edits = [child for child in scan(lib.EnumChildWindows, dialog)
                 if owns(child) and lib.IsWindowVisible(child) and lib.IsWindowEnabled(child)
                 and attr(lib.GetClassNameW, child) == "Edit"
                 and value(child) in {expected_filename, Path(expected_filename).stem}]
        check("native Save did not expose its exact expected filename", len(edits) == 1)
        edit = edits[0]
        ok = lib.GetDlgItem(dialog, 1)
        check("native Save submit control unavailable", ok and owns(ok)
              and lib.IsWindowVisible(ok) and lib.IsWindowEnabled(ok)
              and attr(lib.GetClassNameW, ok) == "Button")
        name = ctypes.create_unicode_buffer(str(destination))
        check("native Save path rejected", send(edit, 0x000C, 0, ctypes.addressof(name)))  # WM_SETTEXT
        check("native Save path did not round-trip", value(edit) == str(destination))
        check("native Save dialog ownership changed", is_dialog(dialog))
        check("native Save could not submit", lib.PostMessageW(ok, 0x00F5, 0, 0))  # BM_CLICK
        while time.monotonic() < deadline:
            if destination.is_file() and not lib.IsWindow(dialog):
                return
            time.sleep(0.1)
        raise Failure("native Save did not write the synthetic target and close")
    finally:
        if lib.IsWindow(dialog) and is_dialog(dialog):
            lib.PostMessageW(dialog, 0x0010, 0, 0)  # WM_CLOSE, exact owned dialog only


def save_case(driver, args, folder, pname, mode, method):
    label, filename = LABELS[mode]
    destination = folder / filename
    folder.mkdir()
    pid = process_ids(args.application)
    check("one exact staged executable required", len(pid) == 1)
    first, confirmation = button(label), button(args.detailed_confirm)
    if mode == "detailed" and args.detailed_confirm:
        activate(driver, first, method)
        driver.locate("//dialog[@open]" + confirmation)
        check("detailed warning does not initially focus cancel", driver.script("""
            const element = document.activeElement;
            return element?.closest('dialog[open]') && element.textContent.trim() === 'Annuler l’export';
        """))
        first = "//dialog[@open]" + confirmation
    with ThreadPoolExecutor(max_workers=1) as pool:
        native = pool.submit(native_save, next(iter(pid)), destination, filename, args.save_title)
        activate(driver, first, method)
        native.result(timeout=26)
    check("synthetic trace output implausibly large", destination.stat().st_size <= 16_000_000)
    try:
        raw = destination.read_text(encoding="utf-8-sig")
        data = json.loads(raw)
    except (UnicodeError, ValueError):
        raise Failure("native diagnostic output is not valid UTF-8 JSON") from None
    check("native diagnostic export returned the wrong JSON schema",
          isinstance(data, dict) and data.get("schema") == (2 if mode == "detailed" else 1))
    check("native diagnostic unexpectedly contains synthetic source text",
          "preuve@domaine.invalid" not in raw and "Correspondance fictive" not in raw)
    print(f"PASS {pname} {mode} {method}: native JSON saved and parsed", flush=True)


def qualify(args, driver, folder):
    fixture = folder / "synthetic-diagnostic.txt"
    fixture.write_bytes(SYNTHETIC.encode("utf-8"))
    case_name = "Diagnostic UI synthétique " + folder.name[-7:]
    driver.start(args.application)
    url = driver.cmd(driver.session + "/url")
    check("unexpected non-Tauri origin", url.split("/", 3)[:3] in (
        ["http:", "", "tauri.localhost"], ["https:", "", "tauri.localhost"], ["tauri:", "", "localhost"],
    ))
    driver.button("Créer un dossier")
    driver.type("//label[normalize-space(text())='Nom du dossier']/input", case_name)
    driver.button("Créer le dossier")
    driver.locate("//h1[normalize-space(.)=" + literal(case_name) + "]")
    driver.click("//summary[normalize-space(.)='Options']")
    choose_option(driver, "//select[option[@value='experimental_s2']]/option[@value='experimental_s2']")
    choose_option(driver, "//select[option[@value='c11']]/option[@value=" + literal(args.detector) + "]")
    driver.click("//summary[normalize-space(.)='Options']")
    driver.dialog(args.application, "//button[contains(@class,'drop-zone')]", "Choisir un document", fixture)
    driver.locate(button(LABELS["summary"][0]))
    for width, height in ((1366, 768), (1920, 1080)):
        driver.step(f"{width}x{height} native window")
        pids = process_ids(args.application)
        check("one exact staged executable required", len(pids) == 1)
        resize_native(next(iter(pids)), width, height)
        viewport = driver.script("return [innerWidth, innerHeight, devicePixelRatio];")
        check("native WebView viewport unavailable", min(viewport) > 0)
        print(f"Native viewport {viewport[0]}×{viewport[1]} DPR={viewport[2]}", flush=True)
        for stage in ("review", "preview"):
            if stage == "preview":
                driver.button("Aperçu avant export")
                driver.locate("//pre[@aria-label='Texte pseudonymisé']")
            for mode in LABELS:
                for method in ("click", "keyboard"):
                    name = f"{width}x{height}-{stage}-{mode}-{method}"
                    driver.step(name)
                    save_case(driver, args, folder / name, name, mode, method)
            if stage == "preview":
                driver.locate("//pre[@aria-label='Texte pseudonymisé']")
                driver.click(button("Modifier les décisions"))
                driver.locate(button("Aperçu avant export"))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("application", "driver", "work"):
        parser.add_argument("--" + name, type=Path, required=True)
    parser.add_argument("--detector", choices=("n0", "c11"), default="n0")
    parser.add_argument("--save-title", default=SAVE_TITLE)
    parser.add_argument("--detailed-confirm", default="Continuer vers l’enregistrement", help="Exact detailed confirmation button label")
    parser.add_argument("--confirm-isolated-account", required=True, action="store_true")
    args = parser.parse_args()
    if os.name != "nt":
        parser.error("requires a real Windows interactive desktop")
    require_full_hd()
    args.application, args.driver, args.work = (path.resolve(strict=True) for path in
                                                 (args.application, args.driver, args.work))
    check("work directory must be empty and dedicated to synthetic tests",
          args.work.is_dir() and not any(args.work.iterdir()))
    check("staged application must not already be running", not process_ids(args.application))
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    controller = Driver(f"http://127.0.0.1:{port}")
    with tempfile.TemporaryDirectory(prefix="pcdiag-", dir=args.work) as temporary:
        with subprocess.Popen([str(args.driver), f"--port={port}", "--allowed-ips=127.0.0.1"],
                              stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL) as gateway:
            try:
                for _ in range(80):
                    check("EdgeDriver exited before startup", gateway.poll() is None)
                    try:
                        if controller.cmd("/status", timeout=1)["ready"]:
                            break
                    except (Failure, OSError, KeyError, ValueError):
                        pass
                    time.sleep(.2)
                else:
                    raise Failure("WebDriver status unavailable")
                qualify(args, controller, Path(temporary))
            except (Failure, OSError, KeyError, ValueError, subprocess.SubprocessError) as err:
                detail = str(err) if isinstance(err, Failure) else type(err).__name__
                parser.exit(1, f"Native qualification failed at {controller.stage}: {detail}\n")
            finally:
                try:
                    controller.stop()
                finally:
                    if gateway.poll() is None:
                        gateway.terminate()


if __name__ == "__main__":
    main()
