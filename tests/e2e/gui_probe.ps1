param([int]$ProcessId = 0, [string]$ProcessName = 'WinWebDAV')
# t6 read-only GUI probe using Windows UI Automation (no input sent, no UI state modified).
[void][System.Reflection.Assembly]::LoadWithPartialName('UIAutomationClient')
[void][System.Reflection.Assembly]::LoadWithPartialName('UIAutomationTypes')
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
[void][System.Reflection.Assembly]::LoadWithPartialName('UIAutomationClientsideProviders')
Add-Type -AssemblyName UIAutomationClientsideProviders
$p = if ($ProcessId -ne 0) { Get-Process -Id $ProcessId -ErrorAction Stop } else { Get-Process -Name $ProcessName -ErrorAction Stop | Select-Object -First 1 }
$root = [System.Windows.Automation.AutomationElement]::FromHandle($p.MainWindowHandle)
if ($null -eq $root) { Write-Output 'UIA_ROOT_NULL'; exit 1 }
Write-Output ("WINDOW pid={0} responding={1} title={2} class={3}" -f $p.Id, $p.Responding, $root.Current.Name, $root.Current.ClassName)
$all = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
foreach ($e in $all) {
    $c = $e.Current
    $val = ''
    try {
        $vp = $e.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern)
        if ($null -ne $vp) { $val = $vp.Current.Value }
    } catch { }
    $isPw = ''
    try { $isPw = $e.GetCurrentPropertyValue([System.Windows.Automation.AutomationElement]::IsPasswordProperty) } catch { }
    $line = "CTRL type={0} name={1} class={2} id={3} enabled={4}" -f $c.ControlType.ProgrammaticName, ($c.Name -replace "`r?`n", ' / '), $c.ClassName, $c.AutomationId, $c.IsEnabled
    if ($isPw -eq $true) { $line += " isPassword=True value=<MASKED>" }
    elseif ($val -ne '') { $line += (" value=" + ($val -replace "`r?`n", ' | ')) }
    Write-Output $line
}
