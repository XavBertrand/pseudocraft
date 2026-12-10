param(
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$Title,
    [Parameter(Mandatory)][string]$Path,
    [ValidateSet('Open', 'Save')][string]$Mode = 'Open',
    [switch]$ValidateOnly,
    [int]$ExpectedPid
)
$ErrorActionPreference = 'Stop'
$saveDialog = $Mode -eq 'Save'
$stage = 'initialization'
trap {
    # Never print the exception message or invocation: either can contain paths.
    $kind = $_.Exception.GetType().Name
    $command = 'not-applicable'
    if ($_.Exception -is [System.Management.Automation.CommandNotFoundException]) {
        $command = 'unlisted'
        $name = $_.Exception.CommandName
        if ($name -cin @('Join-Path', 'Test-Path', 'Get-FileHash')) {
            $command = $name
        }
    }
    [Console]::WriteLine("Native picker: unexpected error stage=$stage type=$kind command=$command")
    exit 5
}
if ($saveDialog) {
    # Validate the target before using its parent or accessing any fixture.
    # Never submit an existing file or another document with this synthetic harness.
    $stage = 'save_destination'
    if (![IO.Path]::IsPathRooted($Path) -or [IO.Path]::GetFullPath($Path) -cne $Path -or
        [IO.Path]::GetFileName($Path) -cnotin @('synthetic-new.anon.md', 'synthetic-v2.anon.md') -or
        (Test-Path -LiteralPath $Path)) {
        Write-Output 'Native picker: rejected non-synthetic or existing Save destination'
        exit 4
    }
    $stage = 'save_fixture_join'
    $fixture = Join-Path ([IO.Path]::GetDirectoryName($Path)) 'synthetic-webview.pdf'
    $fixtureSha = 'c22ae01cab3a79737a8b9c87f15d6166badb2ac2ae697dfe9dddeaaaa858df33'
    $stage = 'save_fixture_exists'
    $fixtureExists = Test-Path -LiteralPath $fixture -PathType Leaf
    $actualSha = $null
    if ($fixtureExists) {
        # The Windows PowerShell child need not have the Get-FileHash cmdlet.
        $stage = 'save_fixture_hash'
        $sha256 = [System.Security.Cryptography.SHA256]::Create()
        try {
            $inputStream = [IO.File]::OpenRead($fixture)
            try {
                $actualSha = [BitConverter]::ToString($sha256.ComputeHash($inputStream)).Replace('-', '')
            } finally {
                $inputStream.Dispose()
            }
        } finally {
            $sha256.Dispose()
        }
    }
    if ($actualSha -ine $fixtureSha) {
        Write-Output 'Native picker: rejected missing or unverified synthetic PDF'
        exit 4
    }
    Write-Output 'Native picker: synthetic Save target and source verified'
}
if ($ValidateOnly) {
    if (!$saveDialog) { exit 4 }
    exit 0
}
if (!$saveDialog -or $ExpectedPid -le 0 -or
    $Title -cne 'Enregistrer le document pseudonymisé / Save pseudonymized document') { exit 4 }

$stage = 'keyboard_helper'
Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;
public static class PcSaveKeyboard {
    private delegate bool Visitor(IntPtr hwnd, IntPtr param);
    [StructLayout(LayoutKind.Sequential)] private struct Rect { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)] private struct GuiInfo {
        public uint Size, Flags;
        public IntPtr Active, Focus, Capture, MenuOwner, MoveSize, Caret;
        public Rect CaretRect;
    }
    [StructLayout(LayoutKind.Sequential)] private struct Keyboard {
        public ushort Key, Scan; public uint Flags, Time; public UIntPtr Extra;
    }
    [StructLayout(LayoutKind.Sequential)] private struct Mouse {
        public int Dx, Dy; public uint Data, Flags, Time; public UIntPtr Extra;
    }
    [StructLayout(LayoutKind.Explicit)] private struct InputUnion {
        [FieldOffset(0)] public Keyboard Key;
        [FieldOffset(0)] public Mouse MouseStorage;
    }
    [StructLayout(LayoutKind.Sequential)] private struct Input {
        public uint Type; public InputUnion Data;
    }
    [DllImport("user32.dll")] private static extern bool EnumWindows(Visitor callback, IntPtr data);
    [DllImport("user32.dll")] private static extern bool EnumChildWindows(IntPtr hwnd, Visitor callback, IntPtr data);
    [DllImport("user32.dll")] private static extern uint GetWindowThreadProcessId(IntPtr hwnd, out int pid);
    [DllImport("user32.dll")] private static extern bool IsWindow(IntPtr hwnd);
    [DllImport("user32.dll")] private static extern bool IsWindowEnabled(IntPtr hwnd);
    [DllImport("user32.dll")] private static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll")] private static extern bool IsChild(IntPtr root, IntPtr child);
    [DllImport("user32.dll")] private static extern IntPtr GetWindow(IntPtr hwnd, uint command);
    [DllImport("user32.dll")] private static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] private static extern bool GetGUIThreadInfo(uint thread, ref GuiInfo info);
    [DllImport("user32.dll")] private static extern short GetAsyncKeyState(int key);
    [DllImport("user32.dll")] private static extern uint SendInput(uint count, Input[] events, int size);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] private static extern int GetWindowText(IntPtr hwnd, StringBuilder text, int len);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] private static extern int GetClassName(IntPtr hwnd, StringBuilder text, int len);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] private static extern IntPtr SendMessageTimeout(IntPtr hwnd, uint msg,
        IntPtr wp, StringBuilder text, uint flags, uint ms, out IntPtr result);

    private static string Class(IntPtr hwnd) {
        var s = new StringBuilder(128); GetClassName(hwnd, s, s.Capacity); return s.ToString();
    }
    private static string Caption(IntPtr hwnd) {
        var s = new StringBuilder(256); GetWindowText(hwnd, s, s.Capacity); return s.ToString();
    }
    private static string Read(IntPtr hwnd) {
        var s = new StringBuilder(32768); IntPtr result;
        return SendMessageTimeout(hwnd, 13, (IntPtr)s.Capacity, s, 2, 600, out result) == IntPtr.Zero
            ? null : s.ToString();
    }
    private static bool FixtureDefault(string value) {
        return String.Equals(value, "synthetic-webview.anon.md", StringComparison.OrdinalIgnoreCase)
            || String.Equals(value, "synthetic-webview.anon", StringComparison.OrdinalIgnoreCase);
    }
    private static bool Ownership(IntPtr dialog, int expectedPid, string title, out uint thread) {
        int dialogPid, ownerPid;
        thread = GetWindowThreadProcessId(dialog, out dialogPid);
        if (thread == 0 || dialogPid != expectedPid || !IsWindowVisible(dialog) ||
            Class(dialog) != "#32770" || Caption(dialog) != title) return false;
        IntPtr owner = GetWindow(dialog, 4); // GW_OWNER, not merely a window in the same process.
        return owner != IntPtr.Zero && GetWindowThreadProcessId(owner, out ownerPid) != 0 &&
            ownerPid == expectedPid && Caption(owner) == "PseudoCraft synthetic Save fixture";
    }
    public static IntPtr Find(int pid, string title) {
        var found = new List<IntPtr>();
        EnumWindows((hwnd, data) => {
            uint thread;
            if (Ownership(hwnd, pid, title, out thread)) found.Add(hwnd);
            return true;
        }, IntPtr.Zero);
        return found.Count == 1 ? found[0] : IntPtr.Zero;
    }
    public static IntPtr FixtureEdit(IntPtr dialog, int expectedPid) {
        var hits = new List<IntPtr>();
        EnumChildWindows(dialog, (child, data) => {
            int pid; GetWindowThreadProcessId(child, out pid);
            string type = Class(child);
            if (pid == expectedPid && IsWindowVisible(child) && IsWindowEnabled(child) &&
                (type == "Edit" || type.StartsWith("RichEdit", StringComparison.OrdinalIgnoreCase)) &&
                FixtureDefault(Read(child))) hits.Add(child);
            return true;
        }, IntPtr.Zero);
        return hits.Count == 1 ? hits[0] : IntPtr.Zero;
    }
    public static bool Focus(IntPtr dialog, IntPtr edit, int pid, string title) {
        uint thread; int editPid;
        if (!Ownership(dialog, pid, title, out thread) || GetForegroundWindow() != dialog ||
            !IsChild(dialog, edit) || !IsWindowEnabled(edit) || !IsWindowVisible(edit) ||
            GetWindowThreadProcessId(edit, out editPid) != thread || editPid != pid) return false;
        var gui = new GuiInfo { Size = (uint)Marshal.SizeOf(typeof(GuiInfo)) };
        return GetGUIThreadInfo(thread, ref gui) && gui.Active == dialog && gui.Focus == edit &&
            (gui.Flags & 0x1e) == 0 && gui.Capture == IntPtr.Zero && GetForegroundWindow() == dialog;
    }
    private static bool NoHeldModifiers() {
        foreach (int key in new[] { 0x10, 0x11, 0x12, 0x5b, 0x5c })
            if ((GetAsyncKeyState(key) & 0x8000) != 0) return false;
        return true;
    }
    private static Input Key(ushort vk, ushort scan, uint flags) {
        return new Input { Type = 1, Data = new InputUnion {
            Key = new Keyboard { Key = vk, Scan = scan, Flags = flags }
        } };
    }
    private static bool Send(List<Input> keys) {
        return SendInput((uint)keys.Count, keys.ToArray(), Marshal.SizeOf(typeof(Input))) == (uint)keys.Count;
    }
    public static string Type(IntPtr dialog, IntPtr edit, int pid, string title, string path) {
        var keys = new List<Input>();
        // Real keystrokes: select the single filename line using Home, Shift+End.
        keys.Add(Key(0x24, 0, 1)); keys.Add(Key(0x24, 0, 3));
        keys.Add(Key(0x10, 0, 0)); keys.Add(Key(0x23, 0, 1));
        keys.Add(Key(0x23, 0, 3)); keys.Add(Key(0x10, 0, 2));
        foreach (char ch in path) { keys.Add(Key(0, ch, 4)); keys.Add(Key(0, ch, 6)); }
        if (!FixtureDefault(Read(edit)) || !NoHeldModifiers() || !Focus(dialog, edit, pid, title))
            return "input-precondition-lost";
        return Send(keys) ? "typed" : "input-not-fully-queued";
    }
    public static bool Exact(IntPtr edit, string path) {
        return String.Equals(Read(edit), path, StringComparison.Ordinal);
    }
    public static string Submit(IntPtr dialog, IntPtr edit, int pid, string title, string path) {
        var keys = new List<Input> { Key(0x0d, 0, 0), Key(0x0d, 0, 2) };
        if (System.IO.File.Exists(path) || !Exact(edit, path) || !NoHeldModifiers() || !Focus(dialog, edit, pid, title))
            return "submit-precondition-lost";
        return Send(keys) ? "enter-queued" : "enter-not-fully-queued";
    }
    public static bool Alive(IntPtr dialog) { return IsWindow(dialog); }
}
'@
$stage = 'find_owned_and_focused_dialog'
$p = Get-Process -Id $ExpectedPid -ErrorAction SilentlyContinue
if ($null -eq $p -or $p.Path -ine $Application) { exit 4 }
$deadline = [DateTime]::UtcNow.AddSeconds(12)
$dialog = [IntPtr]::Zero
$edit = [IntPtr]::Zero
$reason = 'owned-window-unavailable'
do {
    $dialog = [PcSaveKeyboard]::Find($ExpectedPid, $Title)
    if ($dialog -ne [IntPtr]::Zero) {
        $reason = 'unique-synthetic-field-unavailable'
        $edit = [PcSaveKeyboard]::FixtureEdit($dialog, $ExpectedPid)
        if ($edit -ne [IntPtr]::Zero) {
            $reason = 'verified-field-not-focused'
            if ([PcSaveKeyboard]::Focus($dialog, $edit, $ExpectedPid, $Title)) { break }
        }
    }
    Start-Sleep -Milliseconds 100
} while ([DateTime]::UtcNow -lt $deadline)
if ($edit -eq [IntPtr]::Zero -or ![PcSaveKeyboard]::Focus($dialog, $edit, $ExpectedPid, $Title)) {
    Write-Output "SAVE-PROBE no input: $reason"; exit 3
}
if (Test-Path -LiteralPath $Path) { Write-Output 'SAVE-PROBE no input: target exists'; exit 4 }
Write-Output 'SAVE-PROBE owner, unique synthetic filename and focus verified'
$stage = 'type_destination'
$typed = [PcSaveKeyboard]::Type($dialog, $edit, $ExpectedPid, $Title, $Path)
if ($typed -ne 'typed') { Write-Output "SAVE-PROBE $typed"; exit 5 }
$deadline = [DateTime]::UtcNow.AddSeconds(4)
do {
    if (![PcSaveKeyboard]::Focus($dialog, $edit, $ExpectedPid, $Title)) {
        Write-Output 'SAVE-PROBE focus lost during readback; not submitted'; exit 5
    }
    if ([PcSaveKeyboard]::Exact($edit, $Path)) { break }
    Start-Sleep -Milliseconds 40
} while ([DateTime]::UtcNow -lt $deadline)
if (![PcSaveKeyboard]::Exact($edit, $Path)) {
    Write-Output 'SAVE-PROBE filename readback mismatch; not submitted'; exit 5
}
Write-Output 'SAVE-PROBE exact typed destination verified'
$stage = 'submit_destination'
$submitted = [PcSaveKeyboard]::Submit($dialog, $edit, $ExpectedPid, $Title, $Path)
if ($submitted -ne 'enter-queued') { Write-Output "SAVE-PROBE $submitted"; exit 5 }
$deadline = [DateTime]::UtcNow.AddSeconds(6)
do {
    if (![PcSaveKeyboard]::Alive($dialog)) {
        if ([PcSaveKeyboard]::Find($ExpectedPid, $Title) -ne [IntPtr]::Zero) {
            Write-Output 'SAVE-PROBE replacement dialog still visible'; exit 5
        }
        Write-Output 'SAVE-PROBE original dialog closed'; exit 0
    }
    Start-Sleep -Milliseconds 80
} while ([DateTime]::UtcNow -lt $deadline)
Write-Output 'SAVE-PROBE dialog did not close after Enter'; exit 5
