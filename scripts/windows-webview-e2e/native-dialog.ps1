param(
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$Title,
    [Parameter(Mandatory)][string]$Path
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

    public static bool Submit(IntPtr dialog, IntPtr edit, string path) {
        IntPtr ok = GetDlgItem(dialog, 1);
        if (ok == IntPtr.Zero || Class(ok) != "Button" || !IsWindowEnabled(ok)) return false;
        IntPtr result;
        // WM_SETTEXT to the exact filename Edit, bounded and disabled for hung
        // peers; BM_CLICK posted to the exact native OK button (no key injection).
        if (SendMessageTimeout(edit, 0x000C, IntPtr.Zero, path, 0x0002, 2000, out result) == IntPtr.Zero
            || result == IntPtr.Zero) return false;
        return PostMessage(ok, 0x00F5, IntPtr.Zero, IntPtr.Zero);
    }
}
'@
$end = [DateTime]::UtcNow.AddSeconds(24)
$image = [IO.Path]::GetFileNameWithoutExtension($Application)
$sawDialog = $false
while ([DateTime]::UtcNow -lt $end) {
    $owners = @(Get-Process -Name $image -ErrorAction SilentlyContinue | Where-Object Path -eq $Application)
    if ($owners.Count -eq 1) {
        $dialog = [PcSyntheticFileDialog]::Find($owners[0].Id, $Title)
        if ($dialog -ne [IntPtr]::Zero) {
            if (!$sawDialog) { Write-Output 'Native picker: expected owned dialog visible' }
            $sawDialog = $true
            $file = [PcSyntheticFileDialog]::FilenameEdit($dialog)
            if ($file -ne [IntPtr]::Zero -and [PcSyntheticFileDialog]::Submit($dialog, $file, $Path)) {
                Write-Output 'Native picker: submitted exact filename control'
                exit 0
            }
        }
    }
    Start-Sleep -Milliseconds 200
}
if ($sawDialog) { Write-Output 'Native picker: expected controls unavailable'; exit 3 }
Write-Output 'Native picker: no owned common dialog visible'
exit 2
