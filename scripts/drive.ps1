# Drives the running app through Windows UI Automation, to check a change in the real window.
# It starts the executable, runs the steps, prints what it did and closes the window. What it cannot do through UI
# Automation (a click, a key, the wheel) it posts as window messages to the app's own window: it never sends input to
# the real keyboard or mouse (no SendInput), so it cannot act on another window and works on a hidden desktop.
#
# Do not call it directly: scripts\drive-hidden.ps1 runs it on a hidden desktop, with the same parameters.
#
# The app always gets `--quiet` (no tray icon, no toast, opens no other program) and a throwaway data folder, removed
# at the end. HONEYPOT_DATA_DIR names a prepared throwaway folder instead, which is kept; the person's own is refused.
# Without `--mock` in -AppArgs, HONEYPOT_PORT must name another port than 7420, the one of the person's service.
#
# -Steps: each one of (patterns are -like patterns on the whole accessible name, in the application's language: the
# comment field « Commentaire (Entrée pour envoyer) » is matched by 'Commentaire (*', not by 'Commentaire'):
#   press:<pattern>          invoke the first element whose name matches (button, tab, card); <pattern>#2 the second
#   expand:<pattern>         expand the first element whose name matches (a native expander), collapse:<pattern> too
#                            The kit's menu triggers (a select such as « View mode ») and their items expose no
#                            action: press: and expand: report NO ACTION or NOT EXPANDABLE on them; use click: for both.
#   click:<pattern>          post a left click at the centre of the first element whose name matches, as messages to
#                            the application's window: for what exposes no action (the kit's menu triggers). The
#                            real mouse does not move; <pattern>#2 the second. MOVES THE WINDOW: for a real mouse,
#                            that point is the title bar of the window, so the element cannot be clicked
#   clickat:<x>,<y>          post a left click at that point of the window's client area, in screen pixels as the
#                            shot: pictures are (their top-left corner is 0,0), for what has no accessible name
#   rightclickat:<x>,<y>     the same with the right button: the menu of what is there opens
#   hover:<pattern>          move the pointer over the first element whose name matches, as a message to the
#                            application's window, and leave it there: a tooltip opens after half a second. The
#                            real mouse does not move; <pattern>#2 the second
#   drag:<x>,<y>,<x2>,<y2>   post a drag of the left button from one point of the window's client area to another, in
#                            the same screen pixels, for an edge that resizes
#   key:<key>                post a key press to the application's window (WM_KEYDOWN then WM_KEYUP): escape, enter,
#                            tab, space, backspace, delete, up, down, left, right, home, end, pageup, pagedown, f1 to
#                            f12, or one letter or digit. shift+, ctrl+ and alt+ go before it (key:shift+tab): they are
#                            held in the state of the application's own thread, not on the real keyboard. Typed text
#                            goes through set:, not key:
#   focused:                 print what has the keyboard focus: its name and its kind
#   tabto:<pattern>          press Tab until an element whose name matches has the keyboard, as a person would
#   type:<text>              post characters to the application's window (WM_CHAR), to whatever has the keyboard there, for
#                            what is not a field: a terminal. A field takes set:
#   scroll:<pattern>:<n>     turn the mouse wheel n notches over the first element whose name matches (positive: down),
#                            as messages to the application's window, to bring an element low on a page into view
#   focus:<pattern>          give the first element whose name matches the accessibility focus (a field)
#   window:<state>           set the window's state: Maximized, Normal or Minimized
#   size:<width>x<height>    resize the window (screen pixels, top-left corner kept), as dragging its edge does.
#                            Do it first when a step acts on an element low on a page: an element scrolled out of
#                            view is listed but its action does nothing (a Settings switch stays as it was), so
#                            press: and click: on an element whose centre is outside the window say OUT OF VIEW and
#                            do nothing; scroll: it into view first.
#   use:<title pattern>      act on another window of the application (a companion window) from then on
#   set:<pattern>=<value>    write a field's value; <pattern>#2=<value> the second field whose name matches
#   wait:<pattern>:<seconds> wait until an element with that name exists
#   sleep:<seconds>          (stops waiting when the application ends)
#   named:<title>            print the named elements on screen
#   shot:<suffix>            save the window's picture next to -Shot, with the suffix
#
# When the application ends before the steps do, the driver skips the rest and says when and with which exit code.
# A step that misses its target (NOT FOUND, OUT OF VIEW, NO ACTION ON, NEVER APPEARED, an unknown step…) also ends the
# run, with STOPPED AT: the steps after it would act on a screen other than the one they were written for (a vote
# pressed with no draft saved before it). -KeepGoing runs them anyway and the check still exits unsuccessfully.
param([string]$Exe, [string]$Shot, [string[]]$Steps, [string[]]$AppArgs, [switch]$OnHiddenDesktop, [string]$Err, [switch]$KeepGoing)
$ErrorActionPreference = 'Stop'
# Relative paths are taken from the caller's current location ($PWD). .NET's own current directory, which
# [IO.Path]::GetFullPath and the file APIs read, stays where the process started and does not follow Set-Location.
$here = { param($path) if ($path) { $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($path) } }
$Exe = & $here $Exe; $Shot = & $here $Shot; $Err = & $here $Err
if (-not $Exe -or -not (Test-Path -LiteralPath $Exe -PathType Leaf)) { "NOT FOUND: no executable at '$Exe'"; exit 1 }

if (-not $OnHiddenDesktop) { 'REFUSED: run scripts\drive-hidden.ps1, which keeps the window off the screen'; exit 1 }

# The person's own data folder, what is in it and what contains it are refused.
$ownData = -not $env:HONEYPOT_DATA_DIR
$data = if ($ownData) { Join-Path ([IO.Path]::GetTempPath()) "hp-$([Guid]::NewGuid().ToString('N').Substring(0, 10))" } else { & $here $env:HONEYPOT_DATA_DIR }
$data = [IO.Path]::GetFullPath($data).TrimEnd('\')
$standard = Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'HoneyPot'
if ("$data\".StartsWith("$standard\", 'OrdinalIgnoreCase') -or "$standard\".StartsWith("$data\", 'OrdinalIgnoreCase')) {
  "REFUSED: $data is the person's own data folder"; exit 1
}
if ($AppArgs -notcontains '--mock' -and $env:HONEYPOT_PORT -notmatch '^(?!7420$)\d+$') {
  "REFUSED: without --mock, set HONEYPOT_PORT to another port than 7420, the person's own service"; exit 1
}
# The pictures and the error file are written into their folders as they are named, created when missing.
foreach ($file in @($Shot, $Err)) {
  if ($file) { [void][IO.Directory]::CreateDirectory((Split-Path -Parent $file)) }
}
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Drawing
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class WinD { [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint flags);
  [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, out RECT r);
  public struct RECT { public int L, T, R, B; } }
'@
# The application's window is the process's top-level window of GPUI's class. Windows can give the process other
# visible top-level windows (the input indicator's `UAC_InputIndicatorOverlayWnd`), which `MainWindowHandle` may
# return instead, so the window is looked up by its class.
Add-Type @'
using System; using System.Runtime.InteropServices; using System.Text;
public static class WinF { delegate bool CB(IntPtr h, IntPtr l);
  [DllImport("user32.dll", EntryPoint="PostMessageW")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
  [DllImport("user32.dll")] public static extern bool ScreenToClient(IntPtr h, ref POINT p);
  [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr h, ref POINT p);
  [DllImport("user32.dll", EntryPoint="SendMessageW")] public static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern uint MapVirtualKey(uint code, uint type);
  [DllImport("user32.dll")] static extern bool EnumWindows(CB cb, IntPtr l);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  public static IntPtr Find(int pid) { IntPtr found = IntPtr.Zero;
    EnumWindows((h, l) => { uint id; GetWindowThreadProcessId(h, out id); var c = new StringBuilder(64); GetClassName(h, c, 64);
      if (id == pid && c.ToString() == "Zed::Window") { found = h; return false; } return true; }, IntPtr.Zero);
    return found; }
  [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr h, CB cb, IntPtr l);
  [DllImport("user32.dll", EntryPoint="SendMessageW", CharSet = CharSet.Unicode)] static extern IntPtr SendText(IntPtr h, uint m, IntPtr w, string text);
  [DllImport("user32.dll")] static extern IntPtr GetWindow(IntPtr h, uint which);
  // Writes the classic edit field that a label of a Windows dialog names: the one in the control right after the
  // label. False when there is none.
  public static bool Write(IntPtr h, string text) { IntPtr edit = IntPtr.Zero;
    h = h == IntPtr.Zero ? h : GetWindow(h, 2); if (h == IntPtr.Zero) return false;                        // GW_HWNDNEXT
    EnumChildWindows(h, (c, l) => { var s = new StringBuilder(64); GetClassName(c, s, 64);
      if (s.ToString() == "Edit") { edit = c; return false; } return true; }, IntPtr.Zero);
    if (edit == IntPtr.Zero) return false; SendText(edit, 0x000C, IntPtr.Zero, text); return true; }             // WM_SETTEXT
  [DllImport("user32.dll")] static extern bool AttachThreadInput(uint from, uint to, bool attach);
  [DllImport("user32.dll")] static extern bool GetKeyboardState(byte[] state);
  [DllImport("user32.dll")] static extern bool SetKeyboardState(byte[] state);
  [DllImport("kernel32.dll")] static extern uint GetCurrentThreadId();
  // Presses a key, the modifier keys held in the key state of the window's own thread, which is what it reads. The
  // two threads share that state for as long as they are attached, so they stay so until the key is up. The state of
  // the real keyboard and of every other program stays as it is.
  public static bool Press(IntPtr h, byte[] held, int vk, uint scan) { uint pid; uint own = GetCurrentThreadId();
    uint thread = GetWindowThreadProcessId(h, out pid); bool hold = held.Length > 0;
    if (hold && !AttachThreadInput(own, thread, true)) return false;
    try { if (hold && !Set(held, 0x80)) return false;
      PostMessage(h, 0x0100, (IntPtr)vk, (IntPtr)(1 | (scan << 16)));                      // WM_KEYDOWN
      System.Threading.Thread.Sleep(hold ? 150 : 60);
      PostMessage(h, 0x0101, (IntPtr)vk, (IntPtr)(0xC0000001L | ((long)scan << 16)));      // WM_KEYUP
      if (hold) System.Threading.Thread.Sleep(100);
      return true; }
    finally { if (hold) { Set(held, 0); AttachThreadInput(own, thread, false); } } }
  static bool Set(byte[] keys, byte value) { var state = new byte[256]; if (!GetKeyboardState(state)) return false;
    foreach (var key in keys) state[key] = value; return SetKeyboardState(state); } }
'@
# Started with no console (CREATE_NO_WINDOW): a debug build is a console program, and from a process without a
# console Windows would open a new one for it, in the default terminal, on the person's desktop. Its own window
# still shows. -Err <file> keeps what the application writes on its error output (a panic's message). Each run
# is appended after a line naming its start, so the next run never overwrites a backtrace.
$start = New-Object Diagnostics.ProcessStartInfo $Exe
$start.UseShellExecute = $false
$start.CreateNoWindow = $true
$start.WorkingDirectory = (Get-Location).Path
$start.EnvironmentVariables['HONEYPOT_DATA_DIR'] = $data
# Windows PowerShell 5.1 takes the arguments as one line: each is quoted, a quote inside is refused.
if ($AppArgs -match '"') { 'BAD ARGUMENT: no double quote in -AppArgs'; exit 1 }
$start.Arguments = (@('--quiet') + $AppArgs | ForEach-Object { '"' + ($_ -replace '(\\+)$', '$1$1') + '"' }) -join ' '
$start.RedirectStandardError = [bool]$Err
try { $p = [Diagnostics.Process]::Start($start) } catch { "NOT STARTED: $Exe ($($_.Exception.Message))"; exit 1 }
if (-not $p) { "NOT STARTED: $Exe"; exit 1 }
$errFile = $null; $errCopy = $null
function Ended { "APPLICATION ENDED at $($p.ExitTime.ToString('HH:mm:ss.fff')) with exit code $($p.ExitCode) (0x$($p.ExitCode.ToString('X8')))" }
$main = [IntPtr]::Zero
$status = 0
try {
  # Held from the start: PowerShell needs the process handle to read the exit code once it ends.
  $null = $p.Handle
  if ($Err) {
    $errFile = New-Object IO.FileStream $Err, ([IO.FileMode]::Append), ([IO.FileAccess]::Write)
    $mark = [Text.Encoding]::UTF8.GetBytes("`n=== run of $Exe started $(Get-Date -Format 'yyyy-MM-dd HH:mm:ss') ===`n")
    $errFile.Write($mark, 0, $mark.Length)
    # Copied by .NET as it comes, so a full pipe never blocks the application.
    $errCopy = $p.StandardError.BaseStream.CopyToAsync($errFile)
  }
  $deadline = (Get-Date).AddSeconds(60); $hwnd = [IntPtr]::Zero
  do { Start-Sleep -Milliseconds 300; $hwnd = [WinF]::Find($p.Id) } until ($hwnd -ne [IntPtr]::Zero -or $p.HasExited -or (Get-Date) -gt $deadline)
  if ($hwnd -eq [IntPtr]::Zero) {
    throw 'NO WINDOW: the application ended or did not show a window within 60 s. No step ran.'
  }
  $main = $hwnd
  $root = [Windows.Automation.AutomationElement]::FromHandle($hwnd)
  function Elements { $root.FindAll([Windows.Automation.TreeScope]::Descendants, [Windows.Automation.Condition]::TrueCondition) }
  # Whether an element's centre lies inside the window: one scrolled out of view is still listed, but its action does
  # nothing, so a step on it says so rather than claim it acted.
  function OutOfView($e) {
    $r = $e.Current.BoundingRectangle; $w = $root.Current.BoundingRectangle
    if ($r.IsEmpty -or $r.Width -le 0 -or $r.Height -le 0) { return $true }
    $x = $r.X + $r.Width / 2; $y = $r.Y + $r.Height / 2
    -not ($x -ge $w.X -and $x -le $w.X + $w.Width -and $y -ge $w.Y -and $y -le $w.Y + $w.Height)
  }
  # The nth element named like the pattern, those in view first: a menu or a dialog can be listed after a hidden
  # element of the same name, which would otherwise hide it.
  function Target($pattern, $nth) {
    $all = @(Elements | Where-Object { $_.Current.Name -like $pattern })
    $shown = @($all | Where-Object { -not (OutOfView $_) })
    if ($shown.Count -ge $nth) { $shown[$nth - 1] } else { $all | Select-Object -Skip ($nth - 1) -First 1 }
  }
  # A left click at a point of the window's client area, posted as messages to the window: the real mouse does not move.
  # Before a real click, Windows asks the window what is under the pointer, and moves the window when the answer is its
  # title bar. The same question is asked here: without it, a button that a person cannot press would seem to work.
  function PostClick($x, $y, [switch]$Right) {
    $at = [IntPtr](($y -shl 16) -bor ($x -band 0xFFFF))
    [void][WinF]::PostMessage($main, 0x0200, [IntPtr]::Zero, $at)   # WM_MOUSEMOVE
    Start-Sleep -Milliseconds 150
    $on = New-Object WinF+POINT; $on.X = $x; $on.Y = $y
    [void][WinF]::ClientToScreen($main, [ref]$on)
    $area = [WinF]::SendMessage($main, 0x0084, [IntPtr]::Zero, [IntPtr](($on.Y -shl 16) -bor ($on.X -band 0xFFFF)))   # WM_NCHITTEST
    if ([int]$area -eq 2) { return "MOVES THE WINDOW: a real click at $x,$y does not reach the application" }   # HTCAPTION
    $down, $up, $held = if ($Right) { 0x0204, 0x0205, 2 } else { 0x0201, 0x0202, 1 }   # WM_RBUTTON…, WM_LBUTTON…
    [void][WinF]::PostMessage($main, $down, [IntPtr]$held, $at)
    Start-Sleep -Milliseconds 80
    [void][WinF]::PostMessage($main, $up, [IntPtr]::Zero, $at)
  }
  # A drag of the left button between two points of the client area, posted like the click, in a few moves.
  function PostDrag($x, $y, $x2, $y2) {
    $point = { param($px, $py) [IntPtr](([int]$py -shl 16) -bor ([int]$px -band 0xFFFF)) }
    [void][WinF]::PostMessage($main, 0x0200, [IntPtr]::Zero, (& $point $x $y))   # WM_MOUSEMOVE
    Start-Sleep -Milliseconds 150
    [void][WinF]::PostMessage($main, 0x0201, [IntPtr]1, (& $point $x $y))        # WM_LBUTTONDOWN
    foreach ($step in 1..8) {
      Start-Sleep -Milliseconds 60
      [void][WinF]::PostMessage($main, 0x0200, [IntPtr]1, (& $point ($x + ($x2 - $x) * $step / 8) ($y + ($y2 - $y) * $step / 8)))
    }
    Start-Sleep -Milliseconds 80
    [void][WinF]::PostMessage($main, 0x0202, [IntPtr]::Zero, (& $point $x2 $y2)) # WM_LBUTTONUP
  }
  # The innermost element that says it has the keyboard. The hidden window is told that it is the active one
  # first (WM_ACTIVATE, posted to it alone): an inactive window says that nothing in it has the keyboard.
  function Focused {
    [void][WinF]::PostMessage($main, 0x0006, [IntPtr]1, [IntPtr]::Zero)
    Start-Sleep -Milliseconds 300
    Elements | Where-Object { $_.Current.HasKeyboardFocus } | Select-Object -Last 1
  }
  # The virtual-key codes key: knows, by the names it takes.
  $keys = @{ escape = 0x1B; enter = 0x0D; tab = 0x09; space = 0x20; backspace = 0x08; delete = 0x2E; up = 0x26; down = 0x28
    left = 0x25; right = 0x27; home = 0x24; end = 0x23; pageup = 0x21; pagedown = 0x22 }
  $modifiers = @{ shift = 0x10; ctrl = 0x11; alt = 0x12 }
  for ($i = 1; $i -le 12; $i++) { $keys["f$i"] = 0x6F + $i }
  Start-Sleep -Seconds 2
  foreach ($step in $Steps) {
    if ($p.HasExited) { break }
    $kind, $rest = $step -split ':', 2
    $said = switch ($kind) {
      'press' {
        $nth = 1; if ($rest -match '^(.*)#(\d+)$') { $rest = $Matches[1]; $nth = [int]$Matches[2] }
        $b = Target $rest $nth
        if (-not $b) { "NOT FOUND: $rest"; break }
        if (OutOfView $b) { "OUT OF VIEW: $($b.Current.Name)"; break }
        $pat = $null
        if ($b.TryGetCurrentPattern([Windows.Automation.InvokePattern]::Pattern, [ref]$pat)) { $pat.Invoke(); "pressed: $($b.Current.Name)" }
        elseif ($b.TryGetCurrentPattern([Windows.Automation.SelectionItemPattern]::Pattern, [ref]$pat)) { $pat.Select(); "selected: $($b.Current.Name)" }
        elseif ($b.TryGetCurrentPattern([Windows.Automation.TogglePattern]::Pattern, [ref]$pat)) { $pat.Toggle(); "toggled: $($b.Current.Name) (was $($pat.Current.ToggleState))" }
        elseif ($b.Current.ClassName -eq 'Button' -and $b.Current.NativeWindowHandle) {
          # A button of a Windows dialog that offers no action to accessibility: BM_CLICK, as a message to it.
          [void][WinF]::PostMessage([IntPtr]$b.Current.NativeWindowHandle, 0x00F5, [IntPtr]::Zero, [IntPtr]::Zero); "pressed: $($b.Current.Name)"
        }
        else { "NO ACTION ON: $($b.Current.Name) ($($b.Current.ControlType.ProgrammaticName))" }
      }
      'focus' {
        # focus:<pattern> gives an element the accessibility focus, as a click in a field does; nothing is typed.
        $b = Elements | Where-Object { $_.Current.Name -like $rest } | Select-Object -First 1
        if (-not $b) { "NOT FOUND: $rest"; break }
        try {
          $b.SetFocus()
          if ($b.Current.HasKeyboardFocus) { "focused: $($b.Current.Name)" } else { "NO FOCUS ON: $($b.Current.Name)" }
        } catch { "NO FOCUS ON: $($b.Current.Name) ($($_.Exception.Message))" }
      }
      'click' {
        $nth = 1; if ($rest -match '^(.*)#(\d+)$') { $rest = $Matches[1]; $nth = [int]$Matches[2] }
        $b = Target $rest $nth
        if (-not $b) { "NOT FOUND: $rest"; break }
        if (OutOfView $b) { "OUT OF VIEW: $($b.Current.Name)"; break }
        $r = $b.Current.BoundingRectangle
        $pt = New-Object WinF+POINT; $pt.X = [int]($r.X + $r.Width / 2); $pt.Y = [int]($r.Y + $r.Height / 2)
        [void][WinF]::ScreenToClient($main, [ref]$pt)
        $refused = PostClick $pt.X $pt.Y
        if ($refused) { "$refused ($($b.Current.Name))"; break }
        "clicked: $($b.Current.Name) at $($pt.X),$($pt.Y)"
      }
      'hover' {
        $nth = 1; if ($rest -match '^(.*)#(\d+)$') { $rest = $Matches[1]; $nth = [int]$Matches[2] }
        $b = Target $rest $nth
        if (-not $b) { "NOT FOUND: $rest"; break }
        if (OutOfView $b) { "OUT OF VIEW: $($b.Current.Name)"; break }
        $r = $b.Current.BoundingRectangle
        $pt = New-Object WinF+POINT; $pt.X = [int]($r.X + $r.Width / 2); $pt.Y = [int]($r.Y + $r.Height / 2)
        [void][WinF]::ScreenToClient($main, [ref]$pt)
        [void][WinF]::PostMessage($main, 0x0200, [IntPtr]::Zero, [IntPtr](($pt.Y -shl 16) -bor ($pt.X -band 0xFFFF)))   # WM_MOUSEMOVE
        "hovered: $($b.Current.Name) at $($pt.X),$($pt.Y)"
      }
      'clickat' {
        if ($rest -notmatch '^(\d+),(\d+)$') { "BAD POINT: $rest (clickat:<x>,<y>)"; break }
        $refused = PostClick ([int]$Matches[1]) ([int]$Matches[2])
        if ($refused) { $refused; break }
        "clicked at $rest"
      }
      'rightclickat' {
        if ($rest -notmatch '^(\d+),(\d+)$') { "BAD POINT: $rest (rightclickat:<x>,<y>)"; break }
        $refused = PostClick ([int]$Matches[1]) ([int]$Matches[2]) -Right
        if ($refused) { $refused; break }
        "right-clicked at $rest"
      }
      'drag' {
        if ($rest -notmatch '^(\d+),(\d+),(\d+),(\d+)$') { "BAD DRAG: $rest (drag:<x>,<y>,<x2>,<y2>)"; break }
        PostDrag ([int]$Matches[1]) ([int]$Matches[2]) ([int]$Matches[3]) ([int]$Matches[4])
        "dragged $rest"
      }
      'key' {
        # A key press as the window receives one: WM_KEYDOWN, then WM_KEYUP, with the key's scan code, so that
        # GPUI reads the same keystroke as from the keyboard. Only this window's message queue sees it.
        $held = @($rest.ToLowerInvariant() -split '\+'); $name = $held[-1]
        $held = @($held | Select-Object -SkipLast 1)
        if ($held | Where-Object { -not $modifiers.ContainsKey($_) }) { "UNKNOWN KEY: $rest"; break }
        $vk = if ($keys.ContainsKey($name)) { $keys[$name] } elseif ($name -match '^[a-z0-9]$') { [int][char]$name.ToUpperInvariant() } else { $null }
        if ($null -eq $vk) { "UNKNOWN KEY: $rest"; break }
        [byte[]]$codes = @($held | ForEach-Object { $modifiers[$_] })
        $scan = [WinF]::MapVirtualKey([uint32]$vk, 0)   # MAPVK_VK_TO_VSC
        if (-not [WinF]::Press($hwnd, $codes, $vk, $scan)) { "ACTION REFUSED: $rest"; break }
        "key: $($rest.ToLowerInvariant())"
      }
      'focused' {
        $b = Focused
        if ($b) { "keyboard on: « $($b.Current.Name) » ($($b.Current.ControlType.ProgrammaticName -replace '^ControlType\.'))" }
        else { 'keyboard on: nothing named' }
      }
      'tabto' {
        for ($n = 0; $n -lt 80; $n++) {
          $b = Focused
          if ($b -and $b.Current.Name -like $rest) { break }
          [void][WinF]::Press($hwnd, [byte[]]@(), 0x09, [WinF]::MapVirtualKey(0x09, 0))
        }
        if ($n -lt 80) { "tab $n times to: $($b.Current.Name)" } else { "NOT FOUND: $rest (with Tab)" }
      }
      'type' {
        foreach ($char in $rest.ToCharArray()) {
          [void][WinF]::PostMessage($hwnd, 0x0102, [IntPtr][int]$char, [IntPtr]1)   # WM_CHAR
          Start-Sleep -Milliseconds 10
        }
        "typed: $rest"
      }
      'scroll' {
        # scroll:<pattern>:<notches> posts mouse wheel messages over the first element whose name matches, as
        # messages to the application's window: positive scrolls down. The real mouse does not move.
        $pattern, $notches = $rest -split ':(?=-?\d+$)', 2
        if (-not $notches) { "BAD SCROLL: $rest (scroll:<pattern>:<n>)"; break }
        $b = Elements | Where-Object { $_.Current.Name -like $pattern } | Select-Object -First 1
        if (-not $b) { "NOT FOUND: $pattern"; break }
        $r = $b.Current.BoundingRectangle
        # WM_MOUSEWHEEL carries the pointer in screen coordinates and the turn in the high word (120 a notch, up positive).
        $at = [IntPtr](([int]($r.Y + $r.Height / 2) -shl 16) -bor ([int]($r.X + $r.Width / 2) -band 0xFFFF))
        for ($i = 0; $i -lt [math]::Abs([int]$notches); $i++) {
          [void][WinF]::PostMessage($main, 0x020A, [IntPtr]([int](-120 * [math]::Sign([int]$notches)) -shl 16), $at)
          Start-Sleep -Milliseconds 60
        }
        "scrolled: $($b.Current.Name) by $notches"
      }
      { $_ -in 'expand', 'collapse' } {
        $b = Elements | Where-Object { $_.Current.Name -like $rest } | Select-Object -First 1
        if (-not $b) { "NOT FOUND: $rest"; break }
        $pat = $null
        if ($b.TryGetCurrentPattern([Windows.Automation.ExpandCollapsePattern]::Pattern, [ref]$pat)) {
          $state = if ($kind -eq 'expand') { 'Expanded' } else { 'Collapsed' }
          try {
            if ($pat.Current.ExpandCollapseState -ne $state) {
              if ($kind -eq 'expand') { $pat.Expand() } else { $pat.Collapse() }
            }
            "${kind}: $($b.Current.Name)"
          } catch { "ACTION REFUSED: $kind on $($b.Current.Name) ($($_.Exception.Message))" }
        } else { "NOT EXPANDABLE: $($b.Current.Name)" }
      }
      'window' {
        # window:<Maximized|Normal|Minimized> asks Windows for that state, as the title bar's buttons do.
        $pat = $null
        if ($root.TryGetCurrentPattern([Windows.Automation.WindowPattern]::Pattern, [ref]$pat)) {
          $pat.SetWindowVisualState([Windows.Automation.WindowVisualState]::$rest); "window: $rest (title « $($root.Current.Name) »)"
        } else { "NO WINDOW PATTERN" }
      }
      'size' {
        # size:<width>x<height> asks Windows to resize the window through its UI Automation transform. A maximized
        # window (the application restores its last state) cannot be resized: it is brought back to normal first.
        $w, $h = $rest -split 'x'; $pat = $null
        $state = $null
        if ($root.TryGetCurrentPattern([Windows.Automation.WindowPattern]::Pattern, [ref]$state) -and
            $state.Current.WindowVisualState -eq [Windows.Automation.WindowVisualState]::Maximized) {
          $state.SetWindowVisualState([Windows.Automation.WindowVisualState]::Normal); Start-Sleep -Milliseconds 300
        }
        if ($root.TryGetCurrentPattern([Windows.Automation.TransformPattern]::Pattern, [ref]$pat) -and $pat.Current.CanResize) {
          $pat.Resize([double]$w, [double]$h); "size: ${w}x$h"
        } else { "NO RESIZE" }
      }
      'wait' {
        $pattern, $seconds = $rest -split ':(?=\d+$)', 2
        if (-not $seconds) { "BAD WAIT: $rest (wait:<pattern>:<seconds>)"; break }
        $deadline = (Get-Date).AddSeconds([int]$seconds); $sw = [Diagnostics.Stopwatch]::StartNew()
        $found = $null
        do {
          Start-Sleep -Milliseconds 300
          if ($p.HasExited) { break }
          $found = Elements | Where-Object { $_.Current.Name -like $pattern }
        } until ($found -or (Get-Date) -gt $deadline)
        if ($found) { "appeared after $([math]::Round($sw.Elapsed.TotalSeconds,1))s: $pattern" } else { "NEVER APPEARED: $pattern" }
      }
      'use' {
        # use:<title pattern> makes another window of the application the one the next steps act on and picture.
        $own = New-Object Windows.Automation.PropertyCondition ([Windows.Automation.AutomationElement]::ProcessIdProperty), $p.Id
        $all = [Windows.Automation.AutomationElement]::RootElement.FindAll([Windows.Automation.TreeScope]::Children, $own)
        "windows: " + (($all | ForEach-Object { $_.Current.Name }) -join ' | ')
        $w = $all | Where-Object { $_.Current.Name -like $rest } | Select-Object -First 1
        if ($w) { $root = $w; $hwnd = [IntPtr]$w.Current.NativeWindowHandle; "using: $($w.Current.Name)" } else { "NO WINDOW: $rest" }
      }
      'sleep' {
        $seconds = [double]$rest
        if ($seconds -lt 0) { "BAD SLEEP: $rest"; break }
        $until = (Get-Date).AddSeconds($seconds)
        while (-not $p.HasExited -and (Get-Date) -lt $until) { Start-Sleep -Milliseconds 300 }
      }
      'named' { "--- $rest --- " + ((Elements | Where-Object { $_.Current.Name -and $_.Current.Name -notlike 'Select * line *' } | ForEach-Object { $n = $_.Current.Name; if ($n.Length -gt 30) { $n = $n.Substring(0, 30) + '…' }; "[{0}{1}]" -f $n, $(if ($_.Current.IsEnabled) { '' } else { ' (off)' }) }) -join ' ') }
      'shot' {
        if (-not $Shot -or $Shot -notmatch '\.png$' -or $rest -match '[\\/:*?"<>|]') { 'BAD SHOT: supply -Shot <file.png> and a filename suffix'; break }
        $path = $Shot.Substring(0, $Shot.Length - 4) + "-$rest.png"
        $r = New-Object WinD+RECT
        if (-not [WinD]::GetClientRect($hwnd, [ref]$r)) { 'NO SCREENSHOT: cannot read the window size'; break }
        $bmp = New-Object Drawing.Bitmap ($r.R - $r.L), ($r.B - $r.T)
        try {
          $g = [Drawing.Graphics]::FromImage($bmp)
          try {
            $dc = $g.GetHdc()
            try { $printed = [WinD]::PrintWindow($hwnd, $dc, 3) } finally { $g.ReleaseHdc($dc) }
          } finally { $g.Dispose() }
          if (-not $printed) { 'NO SCREENSHOT: Windows could not capture the window'; break }
          $bmp.Save($path)
          "screenshot: $path"
        } finally { $bmp.Dispose() }
      }
      'set' {
        # set:<pattern>=<value> writes into a field through its accessibility value, never through the keyboard.
        # <pattern>#2=<value> writes into the second field whose name matches.
        $pattern, $value = $rest -split '=', 2
        if ($null -eq $value) { "BAD VALUE: $rest (set:<pattern>=<value>)"; break }
        $nth = 1; if ($pattern -match '^(.*)#(\d+)$') { $pattern = $Matches[1]; $nth = [int]$Matches[2] }
        $b = Elements | Where-Object { $_.Current.Name -like $pattern } | Select-Object -Skip ($nth - 1) -First 1
        if (-not $b) {
          # A pattern matches the whole name: the fields on screen are listed, so a pattern missing its * shows at once.
          $fields = Elements | Where-Object { $v = $null; $_.Current.Name -and $_.TryGetCurrentPattern([Windows.Automation.ValuePattern]::Pattern, [ref]$v) } |
            ForEach-Object { "[$($_.Current.Name)]" }
          "NOT FOUND: $pattern (fields: $($fields -join ' '))"; break
        }
        $pat = $null
        # A named group holding an unnamed field (the folder field of Windows' folder dialog): the field inside it.
        $field = @($b) + @($b.FindAll([Windows.Automation.TreeScope]::Descendants, [Windows.Automation.Condition]::TrueCondition)) |
          Where-Object { $_.TryGetCurrentPattern([Windows.Automation.ValuePattern]::Pattern, [ref]$pat) } | Select-Object -First 1
        if ($field -and $field.TryGetCurrentPattern([Windows.Automation.ValuePattern]::Pattern, [ref]$pat)) { $pat.SetValue($value); "set: $($b.Current.Name) = $value" }
        # The file name of Windows' file dialog: a classic field that shows no value to accessibility.
        elseif ([WinF]::Write([IntPtr]$b.Current.NativeWindowHandle, $value)) { "set: $($b.Current.Name) = $value" }
        else { "NO VALUE ON: $($b.Current.Name) ($($b.Current.ControlType.ProgrammaticName))" }
      }
      default { "UNKNOWN STEP: $step" }
    }
    $said
    $missed = '^(NOT FOUND|OUT OF VIEW|NO ACTION ON|NO FOCUS ON|NOT EXPANDABLE|NO WINDOW|NO RESIZE|NO SCREENSHOT|NEVER APPEARED|MOVES THE WINDOW|NO VALUE ON|UNKNOWN KEY|UNKNOWN STEP|ACTION REFUSED|BAD \w+)\b'
    if ($said -match $missed) {
      $status = 1
      if (-not $KeepGoing) {
        "STOPPED AT: $step (the steps after a missed one are skipped; -KeepGoing runs them)"
        break
      }
    }
  }
  if ($p.HasExited) { throw 'The application ended before the driver asked it to quit.' }
  "RAM working set = $([math]::Round($p.WorkingSet64/1MB)) Mo"
} catch {
  "CHECK FAILED: $($_.Exception.Message)"
  $status = 1
} finally {
  if (-not $p.HasExited) {
    # Closed as its close button does (WM_CLOSE to the window found above), so the application quits normally. The
    # process's MainWindowHandle can name another of its windows, which ignores the close.
    if ($main -ne [IntPtr]::Zero) { [void][WinF]::PostMessage($main, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero) }
    if (-not $p.WaitForExit(5000)) {
      "STOPPED: the application had not quit 5 s after its window was closed"
      $status = 1
      if (-not $p.HasExited) { $p.Kill() }
      [void]$p.WaitForExit(5000)
    }
  }
  if ($p.HasExited) {
    Ended
    if ($p.ExitCode -ne 0) { $status = 1 }
  }
  try {
    if ($errCopy -and -not $errCopy.Wait(5000)) { 'INCOMPLETE OUTPUT: stderr is still open'; $status = 1 }
  } finally {
    if ($errFile) { $errFile.Dispose() }
    $p.Dispose()
  }
}
if ($ownData) { Remove-Item -LiteralPath $data -Recurse -Force -ErrorAction SilentlyContinue }
exit $status
