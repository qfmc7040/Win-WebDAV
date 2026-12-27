param([Parameter(Mandatory=$true)][long]$Hwnd)
# 只读 UIA 快照：隔离探针用于读取原生 TaskDialog 或主窗口子树的元素类型/名称/ID/可用性/复选框切换状态，
# 以及是否可获得键盘焦点/当前有焦点/离屏（许可文本探针用）。不发送任何输入；仅读取 UIAutomation 树。
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
$root = [System.Windows.Automation.AutomationElement]::FromHandle([IntPtr]$Hwnd)
if ($null -eq $root) { Write-Output 'NULL_ROOT'; exit 1 }
$all = $root.FindAll([System.Windows.Automation.TreeScope]::Subtree, [System.Windows.Automation.Condition]::TrueCondition)
$out = @()
foreach ($e in $all) {
  $c = $e.Current
  $toggle = ''
  try {
    $tp = $e.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern)
    if ($null -ne $tp) { $toggle = $tp.Current.ToggleState.ToString() }
  } catch { }
  $out += [pscustomobject]@{ type=$c.ControlType.ProgrammaticName; name=$c.Name; id=$c.AutomationId; cls=$c.ClassName; enabled=$c.IsEnabled; toggle=$toggle; focusable=$c.IsKeyboardFocusable; focused=$c.HasKeyboardFocus; offscreen=$c.IsOffscreen }
}
ConvertTo-Json -InputObject @($out) -Depth 4 -Compress
