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
    $startup=[Diagnostics.Stopwatch]::StartNew()
    while ($startup.ElapsedMilliseconds -lt 25000) {
        $windows=@(Get-DesktopProcess | Where-Object {$_.MainWindowHandle -ne 0})
        if ($windows.Count) {
            $appServer=Get-DesktopTree | Where-Object {$_.Path.StartsWith(($env:LOCALAPPDATA+'\OpenAI\Codex\bin\'),[StringComparison]::OrdinalIgnoreCase)}
            if($appServer){exit 0}
        }
        Start-Sleep -Milliseconds 160
    }
    exit 4
}
if($mode -ne 'close'){exit 5}
$targets=@(Get-DesktopTree)
if(!$targets.Count){exit 0}
$main=$targets[0]
$expectedPid=$main.Id
$expectedStart=$main.StartTime.Ticks
if ($main.MainWindowHandle -ne 0){$null=$main.CloseMainWindow()}
if(!$main.WaitForExit(450) -and !$main.HasExited){
    $task=Start-Process -FilePath "$env:SystemRoot\System32\taskkill.exe" -ArgumentList @('/PID',$expectedPid) -PassThru -WindowStyle Hidden
    $null=$task.WaitForExit(1000)
}
# A tray-resident instance may ignore a normal close. Re-check its identity
# and descendants in this same PowerShell host before escalating.
if(!$main.HasExited -and !$main.WaitForExit(2500)){
    $remaining=@(Get-DesktopTree)
    if($remaining.Count){
        if($main.HasExited -or $remaining[0].Id -ne $expectedPid -or $remaining[0].StartTime.Ticks -ne $expectedStart){exit 9}
        foreach($p in $remaining){
            if(!$p.HasExited){try {$p.Kill()} catch {if(!$p.HasExited){exit 9}}}
        }
        $targets+=$remaining
    }
}
$wait=[Diagnostics.Stopwatch]::StartNew()
while($wait.ElapsedMilliseconds -lt 7500){
    if(!($targets | Where-Object {!$_.HasExited}) -and !(Get-DesktopProcess)){exit 0}
    Start-Sleep -Milliseconds 100
}
exit 8
