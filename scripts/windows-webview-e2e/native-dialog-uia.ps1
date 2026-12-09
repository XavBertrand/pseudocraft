param(
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$Title,
    [Parameter(Mandatory)][string]$Path,
    [ValidateSet('Open', 'Save')][string]$Mode = 'Open',
    [switch]$ValidateOnly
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
$stage = 'win32_helper'
# Win32 common dialog controls driven under the same Windows account. Avoid
# synchronous UIAutomation Invoke on a hosted desktop: it can block even after
# displaying the native modal, defeating the original script's polling bound.
Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;
public static class PcSyntheticFileDialog {
    private delegate bool Visitor(IntPtr hwnd, IntPtr param);
    [DllImport("user32.dll")] private static extern bool EnumWindows(Visitor callback, IntPtr ctx);
    [DllImport("user32.dll")] private static extern bool EnumChildWindows(IntPtr hwnd, Visitor callback, IntPtr ctx);
    [DllImport("user32.dll")] private static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll")] private static extern bool IsWindowEnabled(IntPtr hwnd);
    [DllImport("user32.dll")] private static extern int GetDlgCtrlID(IntPtr hwnd);
    [DllImport("user32.dll")] private static extern IntPtr GetParent(IntPtr hwnd);
    [DllImport("user32.dll")] private static extern IntPtr GetDlgItem(IntPtr hwnd, int id);
    [DllImport("user32.dll")] private static extern int GetWindowThreadProcessId(IntPtr hwnd, out int pid);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] private static extern int GetWindowText(IntPtr hwnd, StringBuilder text, int len);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] private static extern int GetClassName(IntPtr hwnd, StringBuilder text, int len);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] private static extern IntPtr SendMessageTimeout(IntPtr hwnd, uint msg,
        IntPtr wp, string text, uint flags, uint ms, out IntPtr result);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] private static extern IntPtr SendMessageTimeout(IntPtr hwnd, uint msg,
        IntPtr wp, StringBuilder text, uint flags, uint ms, out IntPtr result);
    [DllImport("user32.dll")] private static extern bool PostMessage(IntPtr hwnd, uint msg, IntPtr wp, IntPtr lp);

    public static IntPtr Find(int processId, string caption) {
        IntPtr found = IntPtr.Zero;
        EnumWindows((hwnd, ctx) => {
            int pid; GetWindowThreadProcessId(hwnd, out pid);
            if (pid != processId || !IsWindowVisible(hwnd) || Class(hwnd) != "#32770") return true;
            StringBuilder title = new StringBuilder(240);
            GetWindowText(hwnd, title, title.Capacity);
            if (!String.Equals(title.ToString(), caption, StringComparison.Ordinal)) return true;
            found = hwnd;
            return false;
        }, IntPtr.Zero);
        return found;
    }

    private static string Class(IntPtr hwnd) {
        StringBuilder text = new StringBuilder(80);
        GetClassName(hwnd, text, text.Capacity);
        return text.ToString();
    }

    public static IntPtr FilenameEdit(IntPtr dialog) {
        List<IntPtr> choices = new List<IntPtr>();
        EnumChildWindows(dialog, (child, data) => {
            if (Class(child) != "Edit" || !IsWindowVisible(child) || !IsWindowEnabled(child)) return true;
            IntPtr cursor = child;
            while (cursor != IntPtr.Zero && cursor != dialog) {
                if (GetDlgCtrlID(cursor) == 1148) { choices.Add(child); return true; }
                cursor = GetParent(cursor);
            }
            return true;
        }, IntPtr.Zero);
        if (choices.Count == 1) return choices[0];
        if (choices.Count != 0) return IntPtr.Zero;
        IntPtr legacy = GetDlgItem(dialog, 1152);
        return legacy != IntPtr.Zero && Class(legacy) == "Edit" && IsWindowEnabled(legacy)
            ? legacy : IntPtr.Zero;
    }

    private static string ReadEdit(IntPtr edit, int capacity) {
        IntPtr result;
        StringBuilder text = new StringBuilder(capacity);
        if (SendMessageTimeout(edit, 0x000D, (IntPtr)capacity, text, 0x0002, 2000, out result) == IntPtr.Zero)
            return null;
        return text.ToString();
    }

    public static IntPtr SaveEditBySyntheticDefault(IntPtr dialog, out int visibleEdits) {
        // Some themed shell Save dialogs do not put their actual Edit
        // inside the usual 1148 HWND. Never choose an arbitrary first Edit:
        // fingerprint the known pre-filled fixture basename as well.
        List<IntPtr> choices = new List<IntPtr>();
        int owner, count = 0;
        GetWindowThreadProcessId(dialog, out owner);
        EnumChildWindows(dialog, (child, data) => {
            int pid; GetWindowThreadProcessId(child, out pid);
            string type = Class(child);
            if (pid != owner || !IsWindowVisible(child) || !IsWindowEnabled(child) ||
                !(type == "Edit" || type.StartsWith("RichEdit", StringComparison.OrdinalIgnoreCase))) return true;
            count++;
            if (IsSyntheticDefault(ReadEdit(child, 260))) choices.Add(child);
            return true;
        }, IntPtr.Zero);
        visibleEdits = count;
        return choices.Count == 1 ? choices[0] : IntPtr.Zero;
    }

    public static bool IsSyntheticDefault(string value) {
        return String.Equals(value, "synthetic-webview.anon.md", StringComparison.OrdinalIgnoreCase)
            || String.Equals(value, "synthetic-webview.anon", StringComparison.OrdinalIgnoreCase);
    }

    public static string Submit(IntPtr dialog, IntPtr edit, string path) {
        IntPtr ok = GetDlgItem(dialog, 1);
        if (ok == IntPtr.Zero || Class(ok) != "Button" || !IsWindowEnabled(ok)) return "ok_unavailable";
        IntPtr result;
        // WM_SETTEXT to the exact filename Edit, bounded and disabled for hung
        // peers; BM_CLICK posted to the exact native OK button (no key injection).
        if (SendMessageTimeout(edit, 0x000C, IntPtr.Zero, path, 0x0002, 2000, out result) == IntPtr.Zero
            || result == IntPtr.Zero) return "filename_write_failed";
        if (!String.Equals(ReadEdit(edit, path.Length + 2), path, StringComparison.Ordinal))
            return "filename_readback_failed";
        return PostMessage(ok, 0x00F5, IntPtr.Zero, IntPtr.Zero) ? "submitted" : "post_failed";
    }
}
'@
function Submit-SaveViaAccessibility([IntPtr]$Dialog, [int]$OwnerPid, [string]$Filename) {
    Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
    $root = [System.Windows.Automation.AutomationElement]::FromHandle($Dialog)
    if ($null -eq $root -or $root.Current.ProcessId -ne $OwnerPid) { return 'accessibility_wrong_owner' }
    $scope = [System.Windows.Automation.TreeScope]::Descendants
    # The hosted provider exposed writable values but no matching metadata.
    # Bind UI Automation to the exact Win32 filename HWND already verified by
    # FilenameEdit, not to an arbitrary writable field or a localized label.
    $filenameHwnd = [PcSyntheticFileDialog]::FilenameEdit($Dialog)
    if ($filenameHwnd -ne [IntPtr]::Zero) {
        Write-Output 'Native picker: filename HWND matched standard control' | Out-Host
    } else {
        $visibleEdits = 0
        $filenameHwnd = [PcSyntheticFileDialog]::SaveEditBySyntheticDefault($Dialog, [ref]$visibleEdits)
        if ($filenameHwnd -eq [IntPtr]::Zero) {
            return "accessibility_fixture_filename_hwnd_unavailable (visible_edits=${visibleEdits})"
        }
        Write-Output 'Native picker: filename HWND matched unique synthetic default' | Out-Host
    }
    $field = [System.Windows.Automation.AutomationElement]::FromHandle($filenameHwnd)
    if ($null -eq $field -or $field.Current.ProcessId -ne $OwnerPid -or
        $field.Current.NativeWindowHandle -ne $filenameHwnd.ToInt64() -or
        !$field.Current.IsEnabled -or $field.Current.ControlType -ne [System.Windows.Automation.ControlType]::Edit) {
        return 'accessibility_filename_hwnd_provider_mismatch'
    }
    $value = $null
    if (!$field.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern, [ref]$value) -or
        $value.Current.IsReadOnly) { return 'accessibility_filename_hwnd_value_unavailable' }
    Write-Output 'Native picker: exact filename HWND exposes writable accessibility value' | Out-Host
    $type = [System.Windows.Automation.AutomationElement]::ControlTypeProperty
    $okType = [System.Windows.Automation.ControlType]::Button
    $okCondition = [System.Windows.Automation.PropertyCondition]::new($type, $okType)
    $buttons = @($root.FindAll($scope, $okCondition) | ForEach-Object { $_ } | Where-Object {
        $it = $_.Current
        $it.ProcessId -eq $OwnerPid -and $it.IsEnabled -and !$it.IsOffscreen -and
            ($it.AutomationId -eq '1' -or $it.Name -match '^(Save|Enregistrer)$')
    })
    if ($buttons.Count -ne 1) { return 'accessibility_ok_unavailable' }
    $value.SetValue($Filename)
    if (![string]::Equals($value.Current.Value, $Filename, [StringComparison]::Ordinal)) {
        return 'accessibility_filename_readback_failed'
    }
    Write-Output 'Native picker: accessibility filename readback exact' | Out-Host
    try {
        $buttons[0].GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke()
    } catch {
        # The provider might have started the action before reporting failure.
        return 'accessibility_invoke_failed'
    }
    return 'submitted'
}

$end = [DateTime]::UtcNow.AddSeconds(24)
$image = [IO.Path]::GetFileNameWithoutExtension($Application)
$sawDialog = $false
$lastStage = 'no_filename_control'
$nextSaveProbe = [DateTime]::MinValue
$lastSaveProbe = ''
$loggedStage = $false
while ([DateTime]::UtcNow -lt $end) {
    $stage = 'find_owned_dialog'
    $owners = @(Get-Process -Name $image -ErrorAction SilentlyContinue | Where-Object Path -eq $Application)
    if ($owners.Count -eq 1) {
        $dialog = [PcSyntheticFileDialog]::Find($owners[0].Id, $Title)
        if ($dialog -ne [IntPtr]::Zero) {
            if (!$sawDialog) {
                Write-Output 'Native picker: expected owned dialog visible'
                $nextSaveProbe = [DateTime]::UtcNow.AddMilliseconds(700)
            }
            $sawDialog = $true
            $stage = 'submit_owned_dialog'
            if ($saveDialog) {
                # WM_SETTEXT reads back from the Edit HWND yet leaves the
                # native Save provider's committed filename at its default.
                # Use the existing verified accessibility controls for Save.
                if ([DateTime]::UtcNow -ge $nextSaveProbe) {
                    $nextSaveProbe = [DateTime]::UtcNow.AddMilliseconds(800)
                    $probe = try { Submit-SaveViaAccessibility $dialog $owners[0].Id $Path }
                             catch { 'accessibility_provider_failed' }
                    if ($probe -ne $lastSaveProbe) {
                        Write-Output "Native picker: Save accessibility $probe"
                        $lastSaveProbe = $probe
                    }
                    if ($probe -eq 'submitted') { exit 0 }
                    if ($probe -eq 'accessibility_invoke_failed') { exit 5 }
                }
            } else {
                $file = [PcSyntheticFileDialog]::FilenameEdit($dialog)
                $stage = if ($file -eq [IntPtr]::Zero) { 'no_filename_control' } else {
                    [PcSyntheticFileDialog]::Submit($dialog, $file, $Path)
                }
                if ($stage -eq 'submitted') {
                    Write-Output 'Native picker: submitted exact filename control'
                    exit 0
                }
                if ($stage -ne $lastStage -or !$loggedStage) {
                    Write-Output "Native picker: Win32 step $stage"
                    $lastStage = $stage
                    $loggedStage = $true
                }
            }
        }
    }
    Start-Sleep -Milliseconds 200
}
if ($sawDialog) { Write-Output 'Native picker: expected controls unavailable'; exit 3 }
Write-Output 'Native picker: no owned common dialog visible'
exit 2
