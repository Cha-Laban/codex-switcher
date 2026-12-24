$ErrorActionPreference='Stop'
$pkg=Get-AppxPackage -Name OpenAI.Codex | Select-Object -First 1
if (!$pkg) {exit 2}
function Get-DesktopProcess {
    Get-Process -Name ChatGPT,Codex -ErrorAction SilentlyContinue | Where-Object {
        $_.Path -and $_.Path.StartsWith(($pkg.InstallLocation+'\'),[StringComparison]::OrdinalIgnoreCase)
    }
}
function Get-DesktopTree {
  $all=@(Get-DesktopProcess)
  if(!$all.Count){return}
  $ids=@($all.Id)
  $snapshot=@(Get-CimInstance Win32_Process -Filter "Name='ChatGPT.exe' OR Name='codex.exe'")
  $roots=@($snapshot | Where-Object {$_.ProcessId -in $ids -and $_.ParentProcessId -notin $ids -and $_.CommandLine -notmatch '--type=|--user-data-dir[= ]'})
  if($roots.Count -ne 1){exit 8}
  $root=$roots[0]
  $main=Get-Process -Id $root.ProcessId
  $main
  $ids=@($root.ProcessId)
  for ($level=0;$level -lt 5;$level++){
    $children=@($snapshot | Where-Object {$_.ParentProcessId -in $ids -and $_.ProcessId -notin $ids})
    if(!$children.Count){break}
    foreach($child in $children){
       $p=Get-Process -Id $child.ProcessId -ErrorAction SilentlyContinue
       if($p -and $p.Path -and ($p.Path.StartsWith(($pkg.InstallLocation+'\'),[StringComparison]::OrdinalIgnoreCase) -or
          ($p.Path.StartsWith(($env:LOCALAPPDATA+'\OpenAI\Codex\bin\'),[StringComparison]::OrdinalIgnoreCase) -and $child.CommandLine -match 'app-server'))) {
           $ids+=$child.ProcessId
           $p
       }
    }
  }
}
if($mode -eq 'inspect'){Get-DesktopTree | Select-Object Id,MainWindowHandle,ProcessName;exit 0}
if($mode -eq 'launch'){
    $target='shell:AppsFolder\'+$pkg.PackageFamilyName+'!App'
    Start-Process -FilePath "$env:WINDIR\explorer.exe" -ArgumentList $target
    for ($i=0;$i -lt 45;$i++) {
        $windows=@(Get-DesktopProcess | Where-Object {$_.MainWindowHandle -ne 0})
        if ($windows.Count) {
            $appServer=Get-DesktopTree | Where-Object {$_.Path.StartsWith(($env:LOCALAPPDATA+'\OpenAI\Codex\bin\'),[StringComparison]::OrdinalIgnoreCase)}
            if($appServer){exit 0}
        }
        Start-Sleep -Milliseconds 500
    }
    exit 4
}
if($mode -notin 'close','force'){exit 5}
$targets=@(Get-DesktopTree)
if(!$targets.Count){exit 0}
$main=$targets[0]
if($mode -eq 'close'){
  if ($main.MainWindowHandle -ne 0){$null=$main.CloseMainWindow()}
  Start-Sleep -Milliseconds 700
  if(!$main.HasExited){
     $task=Start-Process -FilePath "$env:SystemRoot\System32\taskkill.exe" -ArgumentList @('/PID',$main.Id) -PassThru -WindowStyle Hidden
     $null=$task.WaitForExit(3000)
  }
} else {
  if($main.Id -ne $expectedPid -or $main.StartTime.Ticks -ne $expectedStart){exit 9}
  foreach($p in $targets){
     if(!$p.HasExited){try {$p.Kill()} catch {if(!$p.HasExited){exit 9}}}
  }
}
for($i=0;$i -lt 30;$i++){
   if($main.HasExited -and !($targets | Where-Object {!$_.HasExited}) -and !(Get-DesktopProcess)){exit 0}
   Start-Sleep -Milliseconds 250
}
if($main.HasExited){exit 8}
[Console]::Write("$($main.Id),$($main.StartTime.Ticks)")
exit 0
