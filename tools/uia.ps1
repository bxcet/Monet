<# Development tool: prints the UI Automation tree of one of Monet's windows. Runs in Windows PowerShell. #>
param([string]$Class = 'MonetTaskbar', [string]$Invoke)
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$cond = New-Object Windows.Automation.PropertyCondition([Windows.Automation.AutomationElement]::ClassNameProperty, $Class)
$w = [Windows.Automation.AutomationElement]::RootElement.FindFirst('Children', $cond)
if (-not $w) { "no window $Class"; exit 1 }
$null = $w.FindAll('Descendants', [Windows.Automation.Condition]::TrueCondition); Start-Sleep -Milliseconds 300
$all = $w.FindAll('Descendants', [Windows.Automation.Condition]::TrueCondition)
"$Class '$($w.Current.Name)': $($all.Count) elements"
foreach ($e in $all) { $c = $e.Current; "  {0,-14} {1,-48} focusable={2} {3}" -f $c.ControlType.ProgrammaticName.Replace('ControlType.',''), $c.Name, $c.IsKeyboardFocusable, $c.BoundingRectangle }
if ($Invoke) { $e = $all | Where-Object { $_.Current.Name -eq $Invoke } | Select-Object -First 1; if ($e) { $e.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke(); "invoked $Invoke" } }
