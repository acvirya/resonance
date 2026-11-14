param([Parameter(Mandatory=$true)][int]$RootProcessId)
$allProcesses = @(Get-CimInstance Win32_Process)
$included = [System.Collections.Generic.HashSet[int]]::new()
[void]$included.Add($RootProcessId)
do {
  $added = $false
  foreach ($item in $allProcesses) {
    if ($included.Contains([int]$item.ParentProcessId) -and $included.Add([int]$item.ProcessId)) { $added = $true }
  }
} while ($added)
$privateWorkingSets = @{}
Get-CimInstance Win32_PerfFormattedData_PerfProc_Process | ForEach-Object { $privateWorkingSets[[int]$_.IDProcess] = [double]$_.WorkingSetPrivate }
$rows = @($allProcesses | Where-Object { $included.Contains([int]$_.ProcessId) } | ForEach-Object {
  [pscustomobject]@{
    pid = [int]$_.ProcessId
    parent = [int]$_.ParentProcessId
    name = $_.Name
    role = if ($_.CommandLine -match '--type=([^ ]+)') { $Matches[1] } else { 'browser-or-host' }
    workingSetMiB = [double]$_.WorkingSetSize / 1MB
    privateWorkingSetMiB = [double]$privateWorkingSets[[int]$_.ProcessId] / 1MB
    privateCommitMiB = [double]$_.PrivatePageCount / 1MB
  }
})
[pscustomobject]@{
  processes = $rows
  processCount = $rows.Count
  workingSetMiB = ($rows | Measure-Object workingSetMiB -Sum).Sum
  privateWorkingSetMiB = ($rows | Measure-Object privateWorkingSetMiB -Sum).Sum
  privateCommitMiB = ($rows | Measure-Object privateCommitMiB -Sum).Sum
} | ConvertTo-Json -Depth 4 -Compress
