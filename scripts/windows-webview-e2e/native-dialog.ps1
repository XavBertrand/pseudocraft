param(
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$Title,
    [Parameter(Mandatory)][string]$Path
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes
$root = [System.Windows.Automation.AutomationElement]::RootElement
$children = [System.Windows.Automation.TreeScope]::Children
$descendants = [System.Windows.Automation.TreeScope]::Descendants
function Find-By {
    param($Element, $Scope, $Property, $Value)
    $filter = New-Object System.Windows.Automation.PropertyCondition -ArgumentList @($Property, $Value)
    $Element.FindFirst($Scope, $filter)
}
$end = [DateTime]::UtcNow.AddSeconds(24)
while ([DateTime]::UtcNow -lt $end) {
    $dialog = Find-By $root $children ([System.Windows.Automation.AutomationElement]::NameProperty) $Title
    if ($dialog -and $dialog.Current.ClassName -eq '#32770') {
        $owner = Get-Process -Id $dialog.Current.ProcessId -ErrorAction SilentlyContinue
        if (!$owner -or $owner.Path -ne $Application) { throw 'Unexpected process owns the native dialog.' }
        $file = Find-By $dialog $descendants ([System.Windows.Automation.AutomationElement]::AutomationIdProperty) '1148'
        if ($file -and $file.Current.ControlType -ne [System.Windows.Automation.ControlType]::Edit) {
            $file = Find-By $file $descendants ([System.Windows.Automation.AutomationElement]::ControlTypeProperty) ([System.Windows.Automation.ControlType]::Edit)
        }
        if (!$file) {
            $file = Find-By $dialog $descendants ([System.Windows.Automation.AutomationElement]::AutomationIdProperty) '1001'
        }
        $confirm = Find-By $dialog $descendants ([System.Windows.Automation.AutomationElement]::AutomationIdProperty) '1'
        if ($file -and $confirm) {
            $file.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern).SetValue($Path)
            $confirm.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke()
            return
        }
    }
    Start-Sleep -Milliseconds 200
}
throw 'Native Windows file dialog did not expose the expected filename and action controls.'
