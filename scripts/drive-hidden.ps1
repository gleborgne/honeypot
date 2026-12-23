# Drives the app in its real window, on a separate, invisible Windows desktop, so the person at the machine can keep
# working: the window never appears on their screen and never takes their keyboard focus. This is the ONLY way an
# agent runs the app. The steps are listed at the top of drive.ps1, which this script runs on the hidden desktop.
# Prints the driver's output as it goes and returns its exit code.
#
# Sizes and captures are in screen pixels. Several runs may go at the same time: each has its own desktop.
# The clipboard is shared with the person's desktop: do not press a "copy" button.
#
# Example (demo data, picture written to C:\tmp\check-git.png):
#   scripts\drive-hidden.ps1 -Exe src\crates\honeypot-desktop\target\debug\honeypot-desktop.exe -Shot C:\tmp\check.png `
#     -AppArgs '--mock','--lang','fr','--screen','thread-git' -Steps 'size:1440x1000','sleep:1','shot:git'
param([string]$Exe, [string]$Shot, [string[]]$Steps, [string[]]$AppArgs, [string]$Err, [ValidateRange(1, 2147483647)][int]$TimeoutSeconds = 120, [ValidatePattern('^[a-zA-Z0-9_-]+$')][string]$Desktop = 'honeypot-check', [switch]$KeepGoing)
$ErrorActionPreference = 'Stop'
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class HiddenDesk {
  [DllImport("user32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
  public static extern IntPtr CreateDesktopW(string name, IntPtr dev, IntPtr mode, uint flags, uint access, IntPtr sa);
  [DllImport("user32.dll")] public static extern bool CloseDesktop(IntPtr h);
  [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
  public struct STARTUPINFO { public int cb; public string lpReserved; public string lpDesktop; public string lpTitle;
    public int dwX, dwY, dwXSize, dwYSize, dwXCountChars, dwYCountChars, dwFillAttribute, dwFlags; public short wShowWindow, cbReserved2;
    public IntPtr lpReserved2, hStdInput, hStdOutput, hStdError; }
  [StructLayout(LayoutKind.Sequential)] public struct PROCESS_INFORMATION { public IntPtr hProcess, hThread; public int pid, tid; }
  [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
  public static extern bool CreateProcessW(IntPtr app, System.Text.StringBuilder cmd, IntPtr pa, IntPtr ta, bool inherit, uint flags,
    IntPtr env, IntPtr dir, ref STARTUPINFO si, out PROCESS_INFORMATION pi);
  [StructLayout(LayoutKind.Sequential)]
  struct BasicLimits {
    public long ProcessTime, JobTime;
    public uint Flags;
    public UIntPtr MinWorkingSet, MaxWorkingSet;
    public uint ActiveProcesses;
    public UIntPtr Affinity;
    public uint PriorityClass, SchedulingClass;
  }
  [StructLayout(LayoutKind.Sequential)]
  struct IoCounters { public ulong ReadOps, WriteOps, OtherOps, ReadBytes, WriteBytes, OtherBytes; }
  [StructLayout(LayoutKind.Sequential)]
  struct ExtendedLimits { public BasicLimits Basic; public IoCounters Io; public UIntPtr ProcessMemory, JobMemory, PeakProcessMemory, PeakJobMemory; }
  [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
  static extern IntPtr CreateJobObjectW(IntPtr attributes, string name);
  [DllImport("kernel32.dll", SetLastError = true)]
  static extern bool SetInformationJobObject(IntPtr job, int infoClass, ref ExtendedLimits limits, uint size);
  [DllImport("kernel32.dll", SetLastError = true)]
  public static extern bool AssignProcessToJobObject(IntPtr job, IntPtr process);
  [DllImport("kernel32.dll", SetLastError = true)] public static extern uint ResumeThread(IntPtr thread);
  [DllImport("kernel32.dll", SetLastError = true)] public static extern bool TerminateProcess(IntPtr process, uint code);
  [DllImport("kernel32.dll")] public static extern uint WaitForSingleObject(IntPtr h, uint ms);
  [DllImport("kernel32.dll", SetLastError = true)] public static extern bool GetExitCodeProcess(IntPtr h, out uint code);
  [DllImport("kernel32.dll")] public static extern bool CloseHandle(IntPtr h);
  public static IntPtr RunJob() {
    IntPtr job = CreateJobObjectW(IntPtr.Zero, null);
    if (job == IntPtr.Zero) throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
    var limits = new ExtendedLimits();
    limits.Basic.Flags = 0x2000; // JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
    if (SetInformationJobObject(job, 9, ref limits, (uint)Marshal.SizeOf(limits))) return job; // JobObjectExtendedLimitInformation
    var error = Marshal.GetLastWin32Error();
    CloseHandle(job);
    throw new System.ComponentModel.Win32Exception(error);
  }
}
'@
# Relative paths are taken from the caller's current location ($PWD), and handed to the hidden driver absolute.
# .NET's own current directory, which [IO.Path]::GetFullPath reads, stays where the process started and does not
# follow Set-Location.
$here = { param($path) if ($path) { $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($path) } }
$Exe = & $here $Exe; $Shot = & $here $Shot; $Err = & $here $Err
if (-not $Exe -or -not (Test-Path -LiteralPath $Exe -PathType Leaf)) { "NOT FOUND: no executable at '$Exe'"; exit 1 }
$id = [Guid]::NewGuid().ToString('N')
$tempRoot = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\')
$work = [IO.Path]::GetFullPath((Join-Path $tempRoot "honeypot-drive-$id"))
if ([IO.Path]::GetDirectoryName($work) -ne $tempRoot) { throw 'The hidden runner needs a working directory directly under TEMP.' }
# Even two invocations with the same label get distinct desktops.
$Desktop = "$Desktop-$id"
$utf8 = New-Object Text.UTF8Encoding $true   # Windows PowerShell 5.1 reads UTF-8 (« », accents) only with a BOM
$quote = { param($s) "'" + ($s -replace "'", "''") + "'" }
$stepList = ($Steps | ForEach-Object { & $quote $_ }) -join ', '
$appList = ($AppArgs | Where-Object { $_ } | ForEach-Object { & $quote $_ }) -join ', '
$errArg = if ($Err) { " -Err $(& $quote $Err)" } else { '' }
if ($KeepGoing) { $errArg += ' -KeepGoing' }
$log = "$work\log.txt"
$runner = @"
try {
  `$ErrorActionPreference = 'Stop'
  Set-Location -LiteralPath $(& $quote (Get-Location).Path)
  & $(& $quote "$work\drive.ps1") -Exe $(& $quote $Exe) -Shot $(& $quote $Shot)$errArg -OnHiddenDesktop -AppArgs @($appList) -Steps @($stepList) *> $(& $quote $log)
  exit `$LASTEXITCODE
} catch {
  "CHECK FAILED: `$(`$_.Exception.Message)" | Out-File -LiteralPath $(& $quote $log) -Append
  exit 1
}
"@

# Windows PowerShell rather than pwsh: a Store-installed pwsh is an app alias that CreateProcess cannot start.
$ps = Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe'
$desk = [IntPtr]::Zero
$job = [IntPtr]::Zero
$assigned = $false
$pi = $null
$shown = 0
$ended = $false
$status = 1
function Show-Output([switch]$Final) {
  $content = Get-Content -LiteralPath $log -Raw -ErrorAction SilentlyContinue
  if (-not $content) { return }
  $lines = @($content -split "`r?`n")
  # During the run the last line may be only partly written. At the end retain it, even if it has no newline.
  $ready = if ($Final -and $lines[-1]) { $lines.Count } else { $lines.Count - 1 }
  if ($ready -gt $script:shown) {
    $lines[$script:shown..($ready - 1)]
    $script:shown = $ready
  }
}
try {
  [void][IO.Directory]::CreateDirectory($work)
  [IO.File]::WriteAllText("$work\drive.ps1", (Get-Content -LiteralPath (Join-Path $PSScriptRoot 'drive.ps1') -Raw -Encoding UTF8), $utf8)
  [IO.File]::WriteAllText("$work\run.ps1", $runner, $utf8)
  $desk = [HiddenDesk]::CreateDesktopW($Desktop, [IntPtr]::Zero, [IntPtr]::Zero, 0, 0x10000000, [IntPtr]::Zero)
  if ($desk -eq [IntPtr]::Zero) { throw "CreateDesktop failed: $([Runtime.InteropServices.Marshal]::GetLastWin32Error())" }
  $si = New-Object HiddenDesk+STARTUPINFO; $si.cb = [Runtime.InteropServices.Marshal]::SizeOf($si); $si.lpDesktop = "WinSta0\$Desktop"
  $pi = New-Object HiddenDesk+PROCESS_INFORMATION
  $cmd = New-Object Text.StringBuilder "`"$ps`" -NoProfile -NonInteractive -ExecutionPolicy Bypass -File `"$work\run.ps1`""
  $job = [HiddenDesk]::RunJob()
  # CREATE_NO_WINDOW | CREATE_SUSPENDED. Assign the driver to its job before it can start any child processes.
  # Closing the job handle stops the driver and its descendants, including on timeout or interrupt.
  if (-not [HiddenDesk]::CreateProcessW([IntPtr]::Zero, $cmd, [IntPtr]::Zero, [IntPtr]::Zero, $false, 0x08000004, [IntPtr]::Zero, [IntPtr]::Zero, [ref]$si, [ref]$pi)) {
    throw "CreateProcess failed: $([Runtime.InteropServices.Marshal]::GetLastWin32Error())"
  }
  $assigned = [HiddenDesk]::AssignProcessToJobObject($job, $pi.hProcess)
  if (-not $assigned) { throw "AssignProcessToJobObject failed: $([Runtime.InteropServices.Marshal]::GetLastWin32Error())" }
  if ([HiddenDesk]::ResumeThread($pi.hThread) -eq [uint32]::MaxValue) {
    throw "ResumeThread failed: $([Runtime.InteropServices.Marshal]::GetLastWin32Error())"
  }
  $elapsed = [Diagnostics.Stopwatch]::StartNew()
  do {
    $wait = [HiddenDesk]::WaitForSingleObject($pi.hProcess, 250)
    if ($wait -ne 0 -and $wait -ne 258) { throw "Waiting for the driver failed (Win32 result $wait)." }
    $ended = $wait -eq 0
    Show-Output -Final:$ended
  } until ($ended -or $elapsed.Elapsed.TotalSeconds -ge $TimeoutSeconds)
  if ($ended) {
    $code = [uint32]0
    if (-not [HiddenDesk]::GetExitCodeProcess($pi.hProcess, [ref]$code)) { throw 'Could not read the driver exit code.' }
    if ($shown -eq 0) {
      "NO OUTPUT from the driver (exit code $code)"
    } elseif ($code -eq 0) {
      $status = 0
    } else {
      "DRIVER EXIT CODE: $code"
      if ($code -le [int]::MaxValue) { $status = [int]$code }
    }
  } else {
    "TIMEOUT after $TimeoutSeconds s"
    $status = 124
  }
} catch {
  "CHECK FAILED: $($_.Exception.Message)"
} finally {
  if ($job -ne [IntPtr]::Zero) { [void][HiddenDesk]::CloseHandle($job) }
  if ($pi -and $pi.hProcess -ne [IntPtr]::Zero) {
    # A failed assignment leaves a suspended process outside the job.
    if (-not $assigned) { [void][HiddenDesk]::TerminateProcess($pi.hProcess, 1) }
    if (-not $ended) {
      [void][HiddenDesk]::WaitForSingleObject($pi.hProcess, 5000)
      Show-Output -Final
      'STOPPED: the interrupted hidden run'
    }
    [void][HiddenDesk]::CloseHandle($pi.hProcess); [void][HiddenDesk]::CloseHandle($pi.hThread)
  }
  if ($desk -ne [IntPtr]::Zero) { [void][HiddenDesk]::CloseDesktop($desk) }
  # The driver's copy, its runner and its log go with the run, a failed start included.
  Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
}
exit $status
