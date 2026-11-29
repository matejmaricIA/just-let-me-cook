# Step 0 and step 2 measurements (SPEC.md sections 6 and 10) on Windows.
#
# Usage, from the repo root, with the release build done:
#   .\scripts\measure.ps1 [-Exe <path>] [-Runs 10] [-IdleSeconds 60] [-Hotkey ctrl+alt+space]
#   .\scripts\measure.ps1 -BackgroundOnly     # exe size, background RAM and idle CPU only
#   .\scripts\measure.ps1 -BackgroundOnly -SeedDb big.db -TimerSeconds 300
#   .\scripts\measure.ps1 -Soak 50          # also: the switcher opened 50 times over the main window
#
# `cook` runs on a scratch data folder (COOK_DATA_DIR, default `measure-data`
# next to the exe), never on the real one. -SeedDb copies a database in
# first, e.g. the 10 years of data from `cargo run --release -p cook-core
# --example perf -- --keep`. The background starts with `--tray`.
#
# Step 2 adds the timer phase (-TimerSeconds, 0 skips it): `cook toggle`
# resumes the last entry, the background is measured with a timer running
# (heartbeat and idle checks), and a second `cook toggle` stops it. The
# phase needs a database with at least one entry (-SeedDb, or -DbTool to
# seed one with the dbtool example). Whether the user touches the PC during
# it matters: after 15 minutes without input the background stops waking
# until the next input (SPEC.md 4.3), so the user's idle time is recorded.
#
# The full run starts `cook` with COOK_TRACE set and presses the hotkey with
# SendInput. It closes the switcher with Esc, opens the main window through the
# message the tray icon sends, and quits through the tray menu's Quit command.
# It types into whatever window has focus and opens windows on top, so leave
# the PC alone for the ~4 minutes it takes. -BackgroundOnly opens no windows
# and types nothing.
#
# If another program owns Ctrl+Alt+Space, pass e.g. -Hotkey ctrl+alt+shift+f9.
# It goes to cook through COOK_HOTKEY and takes the same RegisterHotKey path.
#
# It only touches the processes it starts: another Cook instance running on
# the PC (yours, or another test folder's) is left alone. Its windows are
# found by the process that owns them, not by their class.
#
# -Soak <n> (step 5, SPEC.md 11): with the main window open, the switcher is
# opened over it n times (the hotkey, or Ctrl+K when the main window has the
# keyboard, taking turns) and closed with Esc, with the window process's
# private working set recorded after each opening and each closing.
#
# Memory is the private working set: PROCESS_MEMORY_COUNTERS_EX2.PrivateWorkingSetSize,
# which is Task Manager's "Memory (private working set)". The same number from
# the "Working Set - Private" perf counter is read through WMI
# (Win32_PerfRawData_PerfProc_Process), which works on any Windows display
# language. Private commit (memory the process holds, whether or not Windows has
# trimmed it from RAM) is recorded next to it.

param(
    [string]$Exe,
    [int]$Runs = 10,
    [int]$WarmRuns = 5,
    [int]$IdleSeconds = 60,
    [int]$SettleMs = 2000,
    [string]$Hotkey = 'ctrl+alt+space',
    [switch]$BackgroundOnly,
    # Only the cold switcher runs: for comparing build variants and settings.
    [switch]$LatencyOnly,
    [string]$OutFile,
    [string]$DataDir,
    [string]$SeedDb,
    # The dbtool example (crates/cook/examples/dbtool.rs), to seed an empty
    # data folder for the timer phase.
    [string]$DbTool,
    [int]$TimerSeconds = 120,
    # During the timer phase, stand in for a user at the PC: a mouse move by
    # zero pixels every 15 s, so the idle threshold is never reached.
    [switch]$SimulateActiveUser,
    # Step 5's soak test: the switcher opened this many times over the main window.
    [int]$Soak = 0
)

$ErrorActionPreference = 'Stop'
$repo = Split-Path $PSScriptRoot -Parent
if (-not $Exe) {
    $targetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $repo 'target' }
    $Exe = Join-Path $targetDir 'release\cook.exe'
}
$Exe = (Resolve-Path $Exe).Path
if (-not $OutFile) {
    $name = if ($BackgroundOnly) { 'step0-background.json' } else { 'step0-measurements.json' }
    $OutFile = Join-Path (Split-Path $Exe -Parent) $name
}

Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;

public static class Probe {
    [StructLayout(LayoutKind.Sequential)]
    struct Counters {
        public uint cb, PageFaultCount;
        public UIntPtr PeakWorkingSetSize, WorkingSetSize, QuotaPeakPagedPoolUsage, QuotaPagedPoolUsage,
            QuotaPeakNonPagedPoolUsage, QuotaNonPagedPoolUsage, PagefileUsage, PeakPagefileUsage,
            PrivateUsage, PrivateWorkingSetSize;
        public ulong SharedCommitUsage;
    }

    [DllImport("kernel32.dll")] static extern IntPtr OpenProcess(uint access, bool inherit, int pid);
    [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr handle);
    [DllImport("kernel32.dll", EntryPoint = "K32GetProcessMemoryInfo")]
    static extern bool GetProcessMemoryInfo(IntPtr process, ref Counters counters, uint size);

    // [private working set, working set, private commit] in bytes, or null.
    public static long[] Memory(int pid) {
        IntPtr h = OpenProcess(0x1000 | 0x0010, false, pid);
        if (h == IntPtr.Zero) return null;
        try {
            var c = new Counters();
            c.cb = (uint)Marshal.SizeOf(typeof(Counters));
            if (!GetProcessMemoryInfo(h, ref c, c.cb)) return null;
            return new long[] { (long)c.PrivateWorkingSetSize, (long)c.WorkingSetSize, (long)c.PrivateUsage };
        } finally { CloseHandle(h); }
    }

    [StructLayout(LayoutKind.Explicit, Size = 40)]
    struct Input {
        [FieldOffset(0)] public uint type;
        [FieldOffset(8)] public ushort vk;
        [FieldOffset(10)] public ushort scan;
        [FieldOffset(12)] public uint flags;
    }

    [DllImport("user32.dll")] static extern uint SendInput(uint count, Input[] inputs, int size);

    // Presses `keys` in order and releases them in reverse order.
    public static uint Chord(int[] keys) {
        var inputs = new Input[keys.Length * 2];
        for (int i = 0; i < keys.Length; i++) {
            inputs[i].type = 1; inputs[i].vk = (ushort)keys[i];
            var up = inputs.Length - 1 - i;
            inputs[up].type = 1; inputs[up].vk = (ushort)keys[i]; inputs[up].flags = 2;
        }
        return SendInput((uint)inputs.Length, inputs, 40);
    }

    public static uint Escape() { return Chord(new[] { 0x1B }); }

    [StructLayout(LayoutKind.Sequential)] struct LastInput { public uint cb; public uint time; }
    [DllImport("user32.dll")] static extern bool GetLastInputInfo(ref LastInput info);
    // Milliseconds since the user last touched the keyboard or mouse.
    public static uint UserIdleMs() {
        var info = new LastInput(); info.cb = 8;
        GetLastInputInfo(ref info);
        return (uint)Environment.TickCount - info.time;
    }

    [StructLayout(LayoutKind.Explicit, Size = 40)]
    struct MouseInput {
        [FieldOffset(0)] public uint type;
        [FieldOffset(8)] public int dx;
        [FieldOffset(12)] public int dy;
        [FieldOffset(20)] public uint flags;
    }
    [DllImport("user32.dll", EntryPoint = "SendInput")] static extern uint SendMouse(uint count, MouseInput[] inputs, int size);

    // Input that changes nothing on screen: a mouse move by zero pixels.
    public static uint Nudge() {
        var m = new MouseInput[1]; m[0].type = 0; m[0].flags = 1; // MOUSEEVENTF_MOVE
        return SendMouse(1, m, 40);
    }

    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr FindWindow(string cls, string title);
    [DllImport("user32.dll")] static extern bool PostMessage(IntPtr hwnd, uint msg, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out int pid);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr hwnd);
    delegate bool EnumProc(IntPtr hwnd, IntPtr data);
    [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc proc, IntPtr data);

    // The background process this script started: its window, found by
    // owner, so another Cook instance on the PC is never touched.
    public static int BackgroundPid;
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr hwnd, System.Text.StringBuilder name, int max);
    static IntPtr Background() {
        IntPtr found = IntPtr.Zero;
        EnumWindows((hwnd, _) => {
            int owner; GetWindowThreadProcessId(hwnd, out owner);
            var name = new System.Text.StringBuilder(64); GetClassName(hwnd, name, 64);
            if (owner == BackgroundPid && name.ToString() == "JustLetMeCookBackground") { found = hwnd; return false; }
            return true;
        }, IntPtr.Zero);
        return found;
    }

    // Same message the tray icon sends on a left click (WM_APP + 1, WM_LBUTTONUP).
    public static bool TrayClick() { return PostMessage(Background(), 0x8001, IntPtr.Zero, (IntPtr)0x0202); }
    // Same command as the tray menu's Quit (WM_COMMAND, ID_QUIT).
    public static bool Quit() { return PostMessage(Background(), 0x0111, (IntPtr)2, IntPtr.Zero); }
    public static bool BackgroundReady() { return Background() != IntPtr.Zero; }

    public static int ForegroundPid() {
        int pid; GetWindowThreadProcessId(GetForegroundWindow(), out pid); return pid;
    }

    // Posts WM_CLOSE to the visible top-level windows of `pid`, like clicking X.
    public static int CloseWindowsOf(int pid) {
        var found = new List<IntPtr>();
        EnumWindows((hwnd, _) => {
            int owner; GetWindowThreadProcessId(hwnd, out owner);
            if (owner == pid && IsWindowVisible(hwnd)) found.Add(hwnd);
            return true;
        }, IntPtr.Zero);
        foreach (var hwnd in found) PostMessage(hwnd, 0x0010, IntPtr.Zero, IntPtr.Zero);
        return found.Count;
    }
}
'@

# "ctrl+alt+space" -> virtual-key codes for SendInput.
function ConvertTo-Keys([string]$Spec) {
    foreach ($part in $Spec.ToLower().Split('+')) {
        switch -Regex ($part.Trim()) {
            '^ctrl$' { 0x11 } '^alt$' { 0x12 } '^shift$' { 0x10 } '^win$' { 0x5B } '^space$' { 0x20 }
            '^f(\d+)$' { 0x70 + [int]$Matches[1] - 1 }
            '^[a-z0-9]$' { [int][char]$part.Trim().ToUpper() }
            default { throw "Unknown key '$part' in -Hotkey" }
        }
    }
}
$hotkeyKeys = [int[]]@(ConvertTo-Keys $Hotkey)
if ($Hotkey -ne 'ctrl+alt+space') { $env:COOK_HOTKEY = $Hotkey } else { Remove-Item Env:COOK_HOTKEY -ErrorAction SilentlyContinue }

if (-not $DataDir) { $DataDir = Join-Path (Split-Path $Exe -Parent) 'measure-data' }
Remove-Item -Recurse -Force $DataDir -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $DataDir | Out-Null
$env:COOK_DATA_DIR = $DataDir
if ($SeedDb) { Copy-Item $SeedDb (Join-Path $DataDir 'cook.db') }
elseif ($DbTool) { & $DbTool seed | Out-Null }
# Start without a running timer; the timer phase resumes the last entry.
if ($DbTool) { & $DbTool stop | Out-Null }

$trace = Join-Path ([IO.Path]::GetTempPath()) ("cook-trace-{0}.log" -f [guid]::NewGuid())
$env:COOK_TRACE = $trace
$results = [ordered]@{ exe = $Exe; started = (Get-Date).ToString('s'); hotkey = $Hotkey; data_dir = $DataDir; seed_db = $SeedDb }

function Get-Mem([int]$ProcessId) {
    $m = [Probe]::Memory($ProcessId)
    if (-not $m) { return $null }
    $wmi = Get-CimInstance Win32_PerfRawData_PerfProc_Process -Filter "IDProcess = $ProcessId" -ErrorAction SilentlyContinue
    [ordered]@{
        private_ws_kb   = [math]::Round($m[0] / 1KB)
        perf_counter_kb = if ($wmi) { [math]::Round([double]$wmi.WorkingSetPrivate / 1KB) } else { $null }
        working_set_kb  = [math]::Round($m[1] / 1KB)
        commit_kb       = [math]::Round($m[2] / 1KB)
    }
}

# Private working set (KB) at several moments after a window appeared.
function Get-MemSeries([int]$ProcessId, [int[]]$AtMs = @(250, 500, 1000, 2000, 4000)) {
    $series = [ordered]@{}
    $sw = [Diagnostics.Stopwatch]::StartNew()
    foreach ($at in $AtMs) {
        $wait = $at - $sw.ElapsedMilliseconds
        if ($wait -gt 0) { Start-Sleep -Milliseconds $wait }
        $m = [Probe]::Memory($ProcessId)
        if ($m) { $series["$at"] = [math]::Round($m[0] / 1KB) }
    }
    $series
}

# The window process the background started (its child): not another
# instance's.
function Get-UiProcess([int]$BackgroundPid) {
    $child = Get-CimInstance Win32_Process -Filter "ParentProcessId = $BackgroundPid AND Name = 'cook.exe'" -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($child) { Get-Process -Id $child.ProcessId -ErrorAction SilentlyContinue }
}

function Read-Trace {
    if (-not (Test-Path $trace)) { return @() }
    Get-Content $trace | ForEach-Object {
        $p = $_ -split ' '
        [pscustomobject]@{ Pid = [int]$p[0]; Event = $p[1]; Ticks = [int64]$p[2]; PrivateWs = if ($p.Count -gt 3) { [int64]$p[3] } else { $null } }
    }
}

function Wait-TraceEvent([string]$Event, [int]$After, [int]$TimeoutMs = 5000) {
    $sw = [Diagnostics.Stopwatch]::StartNew()
    while ($sw.ElapsedMilliseconds -lt $TimeoutMs) {
        $lines = @(Read-Trace)
        if ($lines.Count -gt $After -and ($lines[$After..($lines.Count - 1)] | Where-Object Event -eq $Event)) { return $true }
        Start-Sleep -Milliseconds 20
    }
    $false
}

function Wait-Exit([System.Diagnostics.Process]$Process, [int]$TimeoutMs = 3000) {
    if (-not $Process) { return $true }
    $Process.WaitForExit($TimeoutMs)
}

# Milliseconds from `$From` to each later event of one run (QPC ticks from the
# trace), plus the private working set each process reported at that event.
function Get-Timeline([object[]]$Lines, [string]$From) {
    $freq = [double]((Read-Trace | Where-Object Event -eq 'qpc_freq' | Select-Object -First 1).Ticks)
    $start = $Lines | Where-Object Event -eq $From | Select-Object -First 1
    if (-not $start) { return $null }
    $t = [ordered]@{}
    foreach ($l in $Lines) {
        if ($l.Event -eq 'qpc_freq' -or $l.Ticks -lt $start.Ticks -or $t.Contains($l.Event)) { continue }
        $t[$l.Event] = [ordered]@{ ms = [math]::Round(($l.Ticks - $start.Ticks) * 1000.0 / $freq, 1); private_ws_kb = [math]::Round($l.PrivateWs / 1KB) }
    }
    $t
}

function Get-Stats([double[]]$Values) {
    $s = @($Values | Sort-Object)
    $n = $s.Count
    if (-not $n) { return $null }
    $median = if ($n % 2) { $s[[int][math]::Floor($n / 2)] } else { ($s[$n / 2 - 1] + $s[$n / 2]) / 2 }
    [ordered]@{ n = $n; median = [math]::Round($median, 1); min = [math]::Round($s[0], 1); max = [math]::Round($s[-1], 1) }
}

# Cumulative context switches per thread ID. A context switch is a thread
# waking up, so the difference over an idle period counts wake-ups.
function Get-Switches([int]$ProcessId) {
    $byThread = @{}
    Get-CimInstance Win32_PerfRawData_PerfProc_Thread -Filter "IDProcess = $ProcessId" |
        ForEach-Object { $byThread[[int]$_.IDThread] = [int64]$_.ContextSwitchesPersec }
    $byThread
}

function Get-Idle([System.Diagnostics.Process]$Process, [int]$Seconds, [switch]$Nudge) {
    $Process.Refresh(); $cpu0 = $Process.TotalProcessorTime; $cs0 = Get-Switches $Process.Id
    if ($Nudge) {
        # An active user: input every 15 s (a mouse move by zero pixels), so
        # the OS idle time never reaches the idle threshold.
        $until = (Get-Date).AddSeconds($Seconds)
        while (($left = ($until - (Get-Date)).TotalSeconds) -gt 0) {
            Start-Sleep -Milliseconds ([int]([math]::Min(15, $left) * 1000))
            [void][Probe]::Nudge()
        }
    } else {
        Start-Sleep -Seconds $Seconds
    }
    $Process.Refresh(); $cpu1 = $Process.TotalProcessorTime; $cs1 = Get-Switches $Process.Id
    # Threads that exited in between (e.g. the loader's worker threads) drop
    # out; threads that started count in full.
    $switches = 0
    $perThread = [ordered]@{}
    foreach ($id in $cs1.Keys) {
        $delta = $cs1[$id] - $(if ($cs0.ContainsKey($id)) { $cs0[$id] } else { 0 })
        $switches += $delta
        $perThread["$id"] = $delta
    }
    [ordered]@{
        seconds          = $Seconds
        cpu_ms           = [math]::Round(($cpu1 - $cpu0).TotalMilliseconds, 1)
        cpu_percent      = [math]::Round(($cpu1 - $cpu0).TotalMilliseconds / ($Seconds * 10.0), 4)
        context_switches = $switches
        threads_before   = $cs0.Count
        threads_after    = $cs1.Count
        per_thread       = $perThread
    }
}

# "<thread id> <module>+0x<offset> <state>" for each thread: where it started.
function Get-Threads([int]$ProcessId) {
    $p = Get-Process -Id $ProcessId -ErrorAction SilentlyContinue
    if (-not $p) { return @() }
    $modules = @($p.Modules | ForEach-Object { [pscustomobject]@{ Name = $_.ModuleName; Base = [int64]$_.BaseAddress; End = [int64]$_.BaseAddress + $_.ModuleMemorySize } })
    @($p.Threads | ForEach-Object {
        $start = [int64]$_.StartAddress
        $m = $modules | Where-Object { $start -ge $_.Base -and $start -lt $_.End } | Select-Object -First 1
        $where = if ($m) { '{0}+0x{1:x}' -f $m.Name, ($start - $m.Base) } else { '0x{0:x}' -f $start }
        '{0} {1} {2}' -f $_.Id, $where, $_.ThreadState
    })
}

function Get-Ms($Run, [string]$Event) {
    if ($Run.timeline -and $Run.timeline.Contains($Event)) { $Run.timeline[$Event].ms }
}

# --------------------------------------------------------------------------
# (Other Cook instances, on other data folders, are left running: their pipe
# names differ, see paths::instance_tag.)

$os = Get-CimInstance Win32_OperatingSystem
$results.machine = [ordered]@{
    os        = "$($os.Caption) $($os.Version)"
    cpu       = (Get-CimInstance Win32_Processor | Select-Object -First 1).Name.Trim()
    ram_gb    = [math]::Round($os.TotalVisibleMemorySize / 1MB, 1)
    available_mb_at_start = [math]::Round($os.FreePhysicalMemory / 1KB)
    gpu       = @(Get-CimInstance Win32_VideoController | ForEach-Object { "$($_.Name), driver $($_.DriverVersion)" })
}

$results.exe_bytes = (Get-Item $Exe).Length
Write-Host ("cook.exe: {0:N0} bytes ({1:N2} MB)" -f $results.exe_bytes, ($results.exe_bytes / 1MB))

$bg = Start-Process -FilePath $Exe -ArgumentList '--tray' -PassThru
[Probe]::BackgroundPid = $bg.Id
$sw = [Diagnostics.Stopwatch]::StartNew()
while (-not [Probe]::BackgroundReady() -and $sw.ElapsedMilliseconds -lt 5000) { Start-Sleep -Milliseconds 20 }
# Startup includes opening the database and the first backup of the day.
$results.background_ready = Wait-TraceEvent 'bg_ready' 0 30000
$results.background_start_ms = $sw.ElapsedMilliseconds
$results.background_start_series_kb = Get-MemSeries $bg.Id @(250, 1000, $SettleMs)
$results.background_start = Get-Mem $bg.Id
$results.background_hotkey_registered = -not (Read-Trace | Where-Object Event -eq 'bg_hotkey_unavailable')
Write-Host "background after start: $($results.background_start | ConvertTo-Json -Compress); hotkey registered: $($results.background_hotkey_registered)"

if ($LatencyOnly) { $IdleSeconds = 1 }
Write-Host "background idle for $IdleSeconds s..."
$results.background_idle = Get-Idle $bg $IdleSeconds
$results.background_after_idle = Get-Mem $bg.Id
Write-Host "background idle: $($results.background_idle | ConvertTo-Json -Compress)"

if ($TimerSeconds -gt 0 -and -not $LatencyOnly) {
    # A running timer: the heartbeat once a minute and the idle checks.
    $results.timer_simulated_active_user = [bool]$SimulateActiveUser
    if ($SimulateActiveUser) { [void][Probe]::Nudge() }
    $mark = @(Read-Trace).Count
    & $Exe toggle
    $results.timer_started = Wait-TraceEvent 'bg_heartbeat' $mark 5000
    if (-not $results.timer_started) { Write-Warning 'No timer started: the data folder has no entry to resume (use -SeedDb or -DbTool).' }
    Start-Sleep -Milliseconds 500
    $results.timer_user_idle_at_start_s = [math]::Round([Probe]::UserIdleMs() / 1000)
    Write-Host "background with a timer running for $TimerSeconds s (user idle for $($results.timer_user_idle_at_start_s) s)..."
    $mark = @(Read-Trace).Count
    $results.background_timer = Get-Idle $bg $TimerSeconds -Nudge:$SimulateActiveUser
    $lines = @(Read-Trace)
    $during = if ($lines.Count -gt $mark) { $lines[$mark..($lines.Count - 1)] } else { @() }
    $results.background_timer.checks = @($during | Where-Object Event -eq 'bg_check').Count
    $results.background_timer.heartbeats = @($during | Where-Object Event -eq 'bg_heartbeat').Count
    $results.timer_user_idle_at_end_s = [math]::Round([Probe]::UserIdleMs() / 1000)
    $results.timer_threads = Get-Threads $bg.Id
    $results.background_after_timer = Get-Mem $bg.Id
    Write-Host "background with timer: $($results.background_timer | ConvertTo-Json -Compress)"
    & $Exe toggle
    Start-Sleep -Milliseconds 1000
}

if (-not $BackgroundOnly) {
    if (-not $results.background_hotkey_registered) { Write-Warning "$Hotkey is taken by another program; hotkey runs will fail. Try -Hotkey ctrl+alt+shift+f9." }

    # Cold switcher: hotkey -> new window process -> first frame.
    $cold = @()
    for ($i = 1; $i -le $Runs; $i++) {
        $mark = @(Read-Trace).Count
        [void][Probe]::Chord($hotkeyKeys)
        $run = [ordered]@{ run = $i; shown = (Wait-TraceEvent 'ui_first_frame_composed' $mark) }
        $ui = Get-UiProcess $bg.Id
        if ($ui) {
            $run.memory_series_kb = Get-MemSeries $ui.Id @(250, 500, 1000, $SettleMs)
            $run.memory = Get-Mem $ui.Id
            $run.focused = ([Probe]::ForegroundPid() -eq $ui.Id)
            [void][Probe]::Escape()
            $run.closed_by_esc = Wait-Exit $ui 3000
            if (-not $run.closed_by_esc) { [void][Probe]::CloseWindowsOf($ui.Id); [void](Wait-Exit $ui 3000) }
        }
        Start-Sleep -Milliseconds 300
        $lines = @(Read-Trace)
        $run.timeline = Get-Timeline $lines[$mark..($lines.Count - 1)] 'bg_hotkey'
        $cold += $run
        Write-Host ("cold switcher {0}: composed {1} ms, private WS {2} KB, focused {3}, esc {4}" -f $i, (Get-Ms $run 'ui_first_frame_composed'), $run.memory.private_ws_kb, $run.focused, $run.closed_by_esc)
        Start-Sleep -Milliseconds 500
    }
    $results.cold_switcher = $cold
    Start-Sleep -Milliseconds $SettleMs
    $results.background_after_switcher = Get-Mem $bg.Id

  if (-not $LatencyOnly) {
    # Main window, opened the way a tray click opens it.
    $mark = @(Read-Trace).Count
    [void][Probe]::TrayClick()
    $main = [ordered]@{ shown = (Wait-TraceEvent 'ui_first_frame_composed' $mark) }
    $ui = Get-UiProcess $bg.Id
    if ($ui) {
        $main.memory_series_kb = Get-MemSeries $ui.Id @(250, 500, 1000, 2000, 4000)
        $main.memory = Get-Mem $ui.Id
        $main.idle_10s = Get-Idle $ui 10
        $main.memory_after_idle = Get-Mem $ui.Id
        $main.modules = @($ui.Modules | ForEach-Object ModuleName)
    }
    $lines = @(Read-Trace)
    $main.timeline = Get-Timeline $lines[$mark..($lines.Count - 1)] 'bg_tray_click'
    Write-Host "main window: composed $(Get-Ms $main 'ui_first_frame_composed') ms after the click, private WS $($main.memory.private_ws_kb) KB"

    # Warm switcher: hotkey while the main window is open -> second window in the same process.
    $warm = @()
    if ($ui) {
        for ($i = 1; $i -le $WarmRuns; $i++) {
            $mark = @(Read-Trace).Count
            [void][Probe]::Chord($hotkeyKeys)
            $run = [ordered]@{ run = $i; shown = (Wait-TraceEvent 'ui_switcher_composed' $mark) }
            Start-Sleep -Milliseconds $SettleMs
            $run.memory = Get-Mem $ui.Id
            [void][Probe]::Escape()
            Start-Sleep -Milliseconds 500
            $lines = @(Read-Trace)
            $run.timeline = Get-Timeline $lines[$mark..($lines.Count - 1)] 'bg_hotkey'
            $warm += $run
            Write-Host ("warm switcher {0}: composed {1} ms, private WS {2} KB" -f $i, (Get-Ms $run 'ui_switcher_composed'), $run.memory.private_ws_kb)
        }
        Start-Sleep -Milliseconds $SettleMs
        $main.memory_after_switchers = Get-Mem $ui.Id

        if ($Soak -gt 0) {
            # The soak test (SPEC.md 11): open and close the switcher over the
            # main window many times; RAM must stay under 40 MB and level off.
            $soakRuns = @()
            for ($i = 1; $i -le $Soak; $i++) {
                $mark = @(Read-Trace).Count
                $byCtrlK = ($i % 2 -eq 0) -and ([Probe]::ForegroundPid() -eq $ui.Id)
                if ($byCtrlK) { [void][Probe]::Chord(@(0x11, 0x4B)) } else { [void][Probe]::Chord($hotkeyKeys) }
                $shown = Wait-TraceEvent 'ui_switcher_composed' $mark 3000
                Start-Sleep -Milliseconds 700
                $open = Get-Mem $ui.Id
                [void][Probe]::Escape()
                Start-Sleep -Milliseconds 600
                $closed = Get-Mem $ui.Id
                $soakRuns += [ordered]@{ run = $i; by = $(if ($byCtrlK) { 'ctrl+k' } else { 'hotkey' }); shown = $shown; open_kb = $open.private_ws_kb; closed_kb = $closed.private_ws_kb; open_commit_kb = $open.commit_kb }
                Write-Host ("soak {0,2} ({1,-6}): shown {2}, open {3} KB, closed {4} KB" -f $i, $soakRuns[-1].by, $shown, $open.private_ws_kb, $closed.private_ws_kb)
            }
            $results.soak = $soakRuns
            Start-Sleep -Milliseconds $SettleMs
            $main.memory_after_soak = Get-Mem $ui.Id
        }
        $mark = @(Read-Trace).Count
        $closeWatch = [Diagnostics.Stopwatch]::StartNew()
        [void][Probe]::CloseWindowsOf($ui.Id)
        $main.exited_on_close = Wait-Exit $ui 5000
        $main.close_to_exit_ms = $closeWatch.ElapsedMilliseconds
    }
    $results.main_window = $main
    $results.warm_switcher = $warm
    Start-Sleep -Milliseconds $SettleMs
    $results.background_after_main = Get-Mem $bg.Id

    # Second launch: `cook` again must hand over to the running instance and exit.
    $mark = @(Read-Trace).Count
    $second = Start-Process -FilePath $Exe -PassThru
    $results.second_instance_exited = $second.WaitForExit(3000)
    [void](Wait-TraceEvent 'ui_first_frame_composed' $mark)
    $ui = Get-UiProcess $bg.Id
    $results.second_instance_opened_main = [bool]$ui
    if ($ui) { Start-Sleep -Milliseconds 500; [void][Probe]::CloseWindowsOf($ui.Id); [void](Wait-Exit $ui 5000) }
    Start-Sleep -Milliseconds $SettleMs
    $results.background_end = Get-Mem $bg.Id
  }
}

$quitWatch = [Diagnostics.Stopwatch]::StartNew()
[void][Probe]::Quit()
$results.quit_ok = Wait-Exit $bg 5000
$results.quit_ms = $quitWatch.ElapsedMilliseconds
# Processes of this exe left running (other Cook instances don't count).
$results.leftover_processes = @(Get-CimInstance Win32_Process -Filter "Name = 'cook.exe'" | Where-Object ExecutablePath -eq $Exe).Count

# Summary (MB = 1024 KB)
function MB($kb) { if ($null -ne $kb) { [math]::Round($kb / 1KB, 2) } }
$summary = [ordered]@{
    exe_mb                           = MB ($results.exe_bytes / 1KB)
    background_start_mb              = MB $results.background_start.private_ws_kb
    background_after_idle_mb         = MB $results.background_after_idle.private_ws_kb
    background_idle_cpu_ms           = $results.background_idle.cpu_ms
    background_idle_context_switches = $results.background_idle.context_switches
}
if ($results.background_timer) {
    $summary.timer_seconds                    = $results.background_timer.seconds
    $summary.timer_cpu_ms                     = $results.background_timer.cpu_ms
    $summary.timer_context_switches           = $results.background_timer.context_switches
    $summary.timer_checks                     = $results.background_timer.checks
    $summary.timer_heartbeats                 = $results.background_timer.heartbeats
    $summary.background_after_timer_mb        = MB $results.background_after_timer.private_ws_kb
    $summary.timer_user_idle_s                = "$($results.timer_user_idle_at_start_s) -> $($results.timer_user_idle_at_end_s)"
}
if (-not $BackgroundOnly) {
    $summary.background_after_switcher_mb = MB $results.background_after_switcher.private_ws_kb
    $summary.background_after_main_mb = MB $results.background_after_main.private_ws_kb
    $summary.switcher_process_mb = Get-Stats @($cold | Where-Object memory | ForEach-Object { $_.memory.private_ws_kb / 1KB })
    $summary.switcher_process_commit_mb = Get-Stats @($cold | Where-Object memory | ForEach-Object { $_.memory.commit_kb / 1KB })
    $summary.switcher_process_at_first_frame_mb = Get-Stats @($cold | ForEach-Object { if ($_.timeline -and $_.timeline.Contains('ui_first_frame_composed')) { $_.timeline['ui_first_frame_composed'].private_ws_kb / 1KB } })
    $summary.main_process_mb = MB $main.memory.private_ws_kb
    $summary.main_process_commit_mb = MB $main.memory.commit_kb
    $summary.main_process_peak_series_mb = MB (@($main.memory_series_kb.Values) | Measure-Object -Maximum).Maximum
    $summary.main_plus_switcher_mb = Get-Stats @($warm | Where-Object memory | ForEach-Object { $_.memory.private_ws_kb / 1KB })
    $summary.hotkey_to_composed_ms = Get-Stats @($cold | ForEach-Object { Get-Ms $_ 'ui_first_frame_composed' })
    $summary.hotkey_to_presented_ms = Get-Stats @($cold | ForEach-Object { Get-Ms $_ 'ui_first_frame_presented' })
    $summary.warm_hotkey_to_composed_ms = Get-Stats @($warm | ForEach-Object { Get-Ms $_ 'ui_switcher_composed' })
    $steps = [ordered]@{ spawn = @('bg_hotkey', 'bg_spawned'); process_start = @('bg_spawned', 'ui_start'); eframe_and_gl_init = @('ui_start', 'ui_gl_ready'); first_ui_pass = @('ui_first_frame_start', 'ui_first_ui_end'); paint_and_swap = @('ui_first_ui_end', 'ui_first_frame_presented'); compositor = @('ui_first_frame_presented', 'ui_first_frame_composed') }
    $summary.cold_breakdown_median_ms = [ordered]@{}
    foreach ($step in $steps.Keys) {
        $from, $to = $steps[$step]
        $summary.cold_breakdown_median_ms[$step] = (Get-Stats @($cold | ForEach-Object { $a = Get-Ms $_ $from; $b = Get-Ms $_ $to; if ($null -ne $a -and $null -ne $b) { $b - $a } })).median
    }
    if ($results.soak) {
        $open = @($results.soak | ForEach-Object { $_.open_kb / 1KB })
        $summary.soak_runs = $open.Count
        $summary.soak_shown = @($results.soak | Where-Object shown).Count
        $summary.soak_open_mb = Get-Stats $open
        $summary.soak_closed_mb = Get-Stats @($results.soak | ForEach-Object { $_.closed_kb / 1KB })
        $summary.soak_first_10_open_mb = Get-Stats @($open | Select-Object -First 10)
        $summary.soak_last_10_open_mb = Get-Stats @($open | Select-Object -Last 10)
        $summary.main_after_soak_mb = MB $main.memory_after_soak.private_ws_kb
    }
    $summary.hotkey_to_composed_ms_without_run_1 = Get-Stats @($cold | Select-Object -Skip 1 | ForEach-Object { Get-Ms $_ 'ui_first_frame_composed' })
    $summary.switcher_focused_runs = @($cold | Where-Object focused).Count
    $summary.switcher_closed_by_esc_runs = @($cold | Where-Object closed_by_esc).Count
}
$results.summary = $summary
$results | ConvertTo-Json -Depth 8 | Set-Content -Path $OutFile -Encoding utf8
Copy-Item $trace ([IO.Path]::ChangeExtension($OutFile, '.trace.log')) -Force -ErrorAction SilentlyContinue
Remove-Item $trace -ErrorAction SilentlyContinue
Write-Host "`nSummary:"
$summary | ConvertTo-Json -Depth 4
Write-Host "Raw results: $OutFile"
