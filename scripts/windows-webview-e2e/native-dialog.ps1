param(
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$Title,
    [Parameter(Mandatory)][string]$Path,
    [switch]$Save
)
$ErrorActionPreference = 'Stop'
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

    public static string Submit(IntPtr dialog, IntPtr edit, string path) {
        IntPtr ok = GetDlgItem(dialog, 1);
        if (ok == IntPtr.Zero || Class(ok) != "Button" || !IsWindowEnabled(ok)) return "ok_unavailable";
        IntPtr result;
        // WM_SETTEXT to the exact filename Edit, bounded and disabled for hung
        // peers; BM_CLICK posted to the exact native OK button (no key injection).
        if (SendMessageTimeout(edit, 0x000C, IntPtr.Zero, path, 0x0002, 2000, out result) == IntPtr.Zero
            || result == IntPtr.Zero) return "filename_write_failed";
        return PostMessage(ok, 0x00F5, IntPtr.Zero, IntPtr.Zero) ? "submitted" : "post_failed";
    }
}
'@
function Submit-SaveViaAccessibility([IntPtr]$Dialog, [int]$OwnerPid, [string]$Filename) {
    Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
    $root = [System.Windows.Automation.AutomationElement]::FromHandle($Dialog)
    if ($null -eq $root -or $root.Current.ProcessId -ne $OwnerPid) { return 'accessibility_wrong_owner' }
    $scope = [System.Windows.Automation.TreeScope]::Descendants
    $id = [System.Windows.Automation.AutomationElement]::AutomationIdProperty
    $type = [System.Windows.Automation.AutomationElement]::ControlTypeProperty
    $edit = [System.Windows.Automation.ControlType]::Edit
    # Depending on the common dialog provider, the filename ID can be
    # exposed on the edit itself or on its container.
    $hosts = @('FileNameControlHost', '1148') | ForEach-Object {
        $root.FindAll($scope, [System.Windows.Automation.PropertyCondition]::new($id, $_)) |
            ForEach-Object { $_ }
    }
    $fields = @($hosts | ForEach-Object {
        if ($_.Current.ControlType -eq $edit) { $_ }
        $_.FindAll($scope, [System.Windows.Automation.PropertyCondition]::new($type, $edit)) |
            ForEach-Object { $_ }
    } | Where-Object { $_.Current.ProcessId -eq $OwnerPid -and $_.Current.IsEnabled -and !$_.Current.IsOffscreen } |
        Group-Object -Property { $_.GetRuntimeId() -join ':' } | ForEach-Object { $_.Group[0] })
    if ($fields.Count -eq 0) {
        # Some save dialogs expose the filename edit directly with the
        # shell's edit ID. Require its filename label as well as that ID.
        $fields = @($root.FindAll($scope, [System.Windows.Automation.PropertyCondition]::new($type, $edit)) |
            ForEach-Object { $_ } | Where-Object {
                $current = $_.Current
                $current.ProcessId -eq $OwnerPid -and $current.IsEnabled -and !$current.IsOffscreen -and
                    $current.AutomationId -eq '1001' -and (
                        $current.Name -match '^(File name|Nom du fichier)\s*:?$' -or
                        ($null -ne $current.LabeledBy -and
                            $current.LabeledBy.Current.Name -match '^(File name|Nom du fichier)\s*:?$'))
            })
    }
    if ($fields.Count -ne 1) { return 'accessibility_filename_unavailable' }
    $okType = [System.Windows.Automation.ControlType]::Button
    $okCondition = [System.Windows.Automation.AndCondition]::new([System.Windows.Automation.Condition[]]@(
        [System.Windows.Automation.PropertyCondition]::new($id, '1')
        [System.Windows.Automation.PropertyCondition]::new($type, $okType)
    ))
    $buttons = $root.FindAll($scope, $okCondition)
    if ($buttons.Count -ne 1 -or $buttons[0].Current.ProcessId -ne $OwnerPid -or
        !$buttons[0].Current.IsEnabled -or $buttons[0].Current.IsOffscreen) { return 'accessibility_ok_unavailable' }
    $value = $fields[0].GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern)
    if ($value.Current.IsReadOnly) { return 'accessibility_filename_readonly' }
    $value.SetValue($Filename)
    if (![string]::Equals($value.Current.Value, $Filename, [StringComparison]::Ordinal)) {
        return 'accessibility_filename_readback_failed'
    }
    Write-Output 'Native picker: accessibility filename readback exact' | Out-Host
    $buttons[0].GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke()
    return 'submitted'
}

$end = [DateTime]::UtcNow.AddSeconds(24)
$image = [IO.Path]::GetFileNameWithoutExtension($Application)
$sawDialog = $false
$lastStage = 'no_filename_control'
$fallbackAttempted = $false
$loggedStage = $false
while ([DateTime]::UtcNow -lt $end) {
    $owners = @(Get-Process -Name $image -ErrorAction SilentlyContinue | Where-Object Path -eq $Application)
    if ($owners.Count -eq 1) {
        $dialog = [PcSyntheticFileDialog]::Find($owners[0].Id, $Title)
        if ($dialog -ne [IntPtr]::Zero) {
            if (!$sawDialog) { Write-Output 'Native picker: expected owned dialog visible' }
            $sawDialog = $true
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
            if ($Save -and !$fallbackAttempted) {
                # Driver.dialog has an outer timeout and kills this helper
                # even if a cross-process accessibility provider stalls.
                $fallbackAttempted = $true
                $probe = try { Submit-SaveViaAccessibility $dialog $owners[0].Id $Path }
                         catch { 'accessibility_provider_failed' }
                Write-Output "Native picker: save fallback $probe"
                if ($probe -eq 'submitted') { exit 0 }
            }
        }
    }
    Start-Sleep -Milliseconds 200
}
if ($sawDialog) { Write-Output 'Native picker: expected controls unavailable'; exit 3 }
Write-Output 'Native picker: no owned common dialog visible'
exit 2
