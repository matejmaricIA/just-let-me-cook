# Takes the README's screenshots (SPEC.md 8) from demo mode (SPEC.md 4.14):
# docs/screenshots/week.png, day.png, stats.png and switcher.png, of the main
# window in the dark theme.
#
#   .\scripts\screenshots.ps1 [-Exe <cook.exe with the tour>] [-Out <folder>]
#
# It needs a build with the developer tour: a debug build, or a release build
# with `--features tour`. It starts `cook --demo` with a tour script in the
# demo's window process (COOK_TOUR_SCRIPT), which clicks through the screens
# and saves each one from the window's own framebuffer, so nothing else on the
# screen is captured and no input reaches other windows. Then it quits the
# demo, which deletes its `cook-demo` folder, and writes the pictures:
# - week.png: this week (last week on a Monday or Tuesday, when this one has
#   little in it yet). The running timer is in it during the day.
# - day.png: a full weekday with a finished task (the demo finishes tasks 9,
#   12, 16 and 20 days back; the first of those on Monday to Thursday).
# - stats.png: this month (last month before the 15th).
# - switcher.png: the switcher as it opens, drawn inside the main window by the
#   tour and cut out of it by comparing with the same screen without it.
# The demo's data is made relative to now, so take them in the daytime.
#
# It only touches the demo it starts (found by its process ID), and refuses to
# run while another demo is running, since all demos share one pipe name. The
# tour's raw pictures (uncompressed, about 3 MB each) stay in `screenshots-raw`
# next to the exe; the ones written to -Out are lossless RGB PNGs of 30 to 100 KB.
# -Reuse cuts and compresses the raw pictures of the last run again, without a
# new demo.

param(
    [string]$Exe,
    [string]$Out = (Join-Path (Split-Path $PSScriptRoot -Parent) 'docs\screenshots'),
    [int]$TimeoutSeconds = 180,
    [switch]$Reuse
)

$ErrorActionPreference = 'Stop'
if (-not $Exe) {
    $targetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path (Split-Path $PSScriptRoot -Parent) 'target' }
    $Exe = Join-Path $targetDir 'debug\cook.exe'
}
$Exe = (Resolve-Path $Exe).Path
$raw = Join-Path (Split-Path $Exe -Parent) 'screenshots-raw'
$demoDir = Join-Path (Split-Path $Exe -Parent) 'cook-demo'

$running = if ($Reuse) { @() } else { @(Get-CimInstance Win32_Process -Filter "Name = 'cook.exe'" | Where-Object { $_.CommandLine -match '--demo' }) }
if ($running) { throw "A demo is already running (PID $($running.ProcessId -join ', ')): quit it from its tray icon first." }

Add-Type -ReferencedAssemblies System.Drawing -TypeDefinition @'
using System;
using System.Drawing;
using System.Drawing.Imaging;
using System.IO;
using System.IO.Compression;
using System.Runtime.InteropServices;
using System.Text;

public static class CookShots {
    // ---- the demo's background process ----

    delegate bool EnumProc(IntPtr hwnd, IntPtr data);
    [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc proc, IntPtr data);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out int pid);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr hwnd, StringBuilder name, int max);
    [DllImport("user32.dll")] static extern bool PostMessage(IntPtr hwnd, uint msg, IntPtr w, IntPtr l);

    // The tray menu's Quit (here: Quit demo), sent to this process's hidden window.
    public static bool Quit(int pid) {
        IntPtr found = IntPtr.Zero;
        EnumWindows((h, _) => {
            int owner; GetWindowThreadProcessId(h, out owner);
            var name = new StringBuilder(64); GetClassName(h, name, 64);
            if (owner == pid && name.ToString() == "JustLetMeCookBackground") { found = h; return false; }
            return true;
        }, IntPtr.Zero);
        return found != IntPtr.Zero && PostMessage(found, 0x0111, (IntPtr)2, IntPtr.Zero);
    }

    // ---- pictures ----

    // A PNG's pixels as rows of 8-bit BGRA.
    static byte[] Load(string path, out int width, out int height) {
        using (var bitmap = new Bitmap(path)) {
            width = bitmap.Width; height = bitmap.Height;
            var data = bitmap.LockBits(new Rectangle(0, 0, width, height), ImageLockMode.ReadOnly, PixelFormat.Format32bppArgb);
            var pixels = new byte[width * height * 4];
            for (int y = 0; y < height; y++) Marshal.Copy(data.Scan0 + y * data.Stride, pixels, y * width * 4, width * 4);
            bitmap.UnlockBits(data);
            return pixels;
        }
    }

    static bool Near(byte[] px, int i, byte[] color, int by = 2) {
        return Math.Abs(px[i] - color[0]) <= by && Math.Abs(px[i + 1] - color[1]) <= by && Math.Abs(px[i + 2] - color[2]) <= by;
    }

    // The box {x0, y0, x1, y1, radius} (ends excluded) of a popup drawn over
    // the window in `shot` and missing from `behind`, or null. Its top left
    // is where the two first differ (its shadow falls to the right and below
    // only); its right and bottom are its frame's last column and row, found
    // as the lines of the frame's color running 40 pixels along that edge,
    // so the shadow and whatever it darkens are left out. The radius of its
    // corners is where its top edge reaches the frame's color.
    public static int[] Popup(string shot, string behind) {
        int w, h, w2, h2;
        var pa = Load(shot, out w, out h);
        var pb = Load(behind, out w2, out h2);
        if (w != w2 || h != h2) throw new Exception("the pictures differ in size");
        int x0 = w, y0 = h;
        for (int y = 0; y < h; y++)
            for (int x = 0; x < w; x++) {
                int i = (y * w + x) * 4;
                if (Math.Abs(pa[i] - pb[i]) > 3 || Math.Abs(pa[i + 1] - pb[i + 1]) > 3 || Math.Abs(pa[i + 2] - pb[i + 2]) > 3) {
                    x0 = Math.Min(x0, x); y0 = Math.Min(y0, y);
                }
            }
        if (x0 >= w - 60 || y0 >= h - 60) return null;
        int at = ((y0 + 20) * w + x0) * 4;
        var frame = new[] { pa[at], pa[at + 1], pa[at + 2] };
        int x1 = 0, y1 = 0;
        for (int x = w - 1; x > x0 && x1 == 0; x--) {
            bool line = true;
            for (int y = y0 + 20; y < y0 + 60 && line; y++) line = Near(pa, (y * w + x) * 4, frame);
            if (line) x1 = x + 1;
        }
        for (int y = h - 1; y > y0 && y1 == 0; y--) {
            bool line = true;
            for (int x = x0 + 20; x < x0 + 60 && line; x++) line = Near(pa, (y * w + x) * 4, frame);
            if (line) y1 = y + 1;
        }
        int radius = 0;
        while (radius < 30 && !Near(pa, (y0 * w + x0 + radius) * 4, frame, 1)) radius++;
        return x1 > 0 && y1 > 0 ? new[] { x0, y0, x1, y1, radius } : null;
    }

    // How much of pixel (x, y) lies inside a w x h rectangle with corners
    // rounded to radius r, sampled 4 x 4.
    static double Coverage(int x, int y, int w, int h, int r) {
        int inside = 0;
        for (int i = 0; i < 4; i++)
            for (int j = 0; j < 4; j++) {
                double px = x + (i + 0.5) / 4, py = y + (j + 0.5) / 4;
                double cx = px < r ? r : px > w - r ? w - r : px;
                double cy = py < r ? r : py > h - r ? h - r : py;
                if ((px - cx) * (px - cx) + (py - cy) * (py - cy) <= (double)r * r) inside++;
            }
        return inside / 16.0;
    }

    // Writes the box {x0, y0, x1, y1} of `src` (or all of it for null) to
    // `dst` as an 8-bit PNG, deflated with its rows unfiltered or each with
    // the PNG filter that leaves the smallest sum, whichever comes out smaller
    // (unfiltered, for flat interface colors). RGB, or with a fifth number in
    // the box (a popup's corner radius) RGBA with the corners outside it
    // transparent, and the pixels on that edge in the frame's color, so
    // nothing of the window behind shows. Returns the file's size.
    public static long Save(string src, string dst, int[] box) {
        int w, h;
        var px = Load(src, out w, out h);
        if (box == null) box = new[] { 0, 0, w, h };
        int radius = box.Length > 4 ? box[4] : 0, bpp = radius > 0 ? 4 : 3;
        int bw = box[2] - box[0], bh = box[3] - box[1], stride = bw * bpp;
        int edge = ((box[1] + Math.Min(20, bh / 2)) * w + box[0]) * 4;
        var rows = new byte[bh][];
        for (int y = 0; y < bh; y++) {
            var row = new byte[stride];
            for (int x = 0; x < bw; x++) {
                int i = ((box[1] + y) * w + box[0] + x) * 4, o = x * bpp;
                row[o] = px[i + 2]; row[o + 1] = px[i + 1]; row[o + 2] = px[i];
                if (bpp == 4) {
                    double inside = Coverage(x, y, bw, bh, radius);
                    if (inside < 1) { row[o] = px[edge + 2]; row[o + 1] = px[edge + 1]; row[o + 2] = px[edge]; }
                    row[o + 3] = (byte)Math.Round(255 * inside);
                }
            }
            rows[y] = row;
        }
        var plain = new MemoryStream();
        var filtered = new MemoryStream();
        var prev = new byte[stride];
        var trial = new byte[stride];
        var best = new byte[stride];
        for (int y = 0; y < bh; y++) {
            var cur = rows[y];
            plain.WriteByte(0);
            plain.Write(cur, 0, stride);
            long bestSum = long.MaxValue; byte bestType = 0;
            for (byte type = 0; type <= 4; type++) {
                long sum = 0;
                for (int i = 0; i < stride; i++) {
                    int a = i >= bpp ? cur[i - bpp] : 0, b = prev[i], c = i >= bpp ? prev[i - bpp] : 0;
                    int pred = type == 0 ? 0 : type == 1 ? a : type == 2 ? b : type == 3 ? (a + b) / 2 : Paeth(a, b, c);
                    byte v = (byte)(cur[i] - pred);
                    trial[i] = v;
                    sum += v < 128 ? v : 256 - v;
                }
                if (sum < bestSum) { bestSum = sum; bestType = type; Array.Copy(trial, best, stride); }
            }
            filtered.WriteByte(bestType);
            filtered.Write(best, 0, stride);
            prev = cur;
        }
        var a1 = Zlib(plain.ToArray());
        var a2 = Zlib(filtered.ToArray());
        var idat = a1.Length <= a2.Length ? a1 : a2;

        using (var file = File.Create(dst)) {
            file.Write(new byte[] { 0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A }, 0, 8);
            var ihdr = new byte[13];
            Put32(ihdr, 0, (uint)bw); Put32(ihdr, 4, (uint)bh);
            ihdr[8] = 8; ihdr[9] = (byte)(bpp == 4 ? 6 : 2); // 8 bits, RGBA or RGB
            Chunk(file, "IHDR", ihdr);
            Chunk(file, "IDAT", idat);
            Chunk(file, "IEND", new byte[0]);
            return file.Length;
        }
    }

    // A zlib stream: .NET's deflate at its smallest (SmallestSize where the
    // runtime has it, PowerShell 7; Optimal on Windows PowerShell 5.1).
    static byte[] Zlib(byte[] data) {
        var level = Enum.IsDefined(typeof(CompressionLevel), 3) ? (CompressionLevel)3 : CompressionLevel.Optimal;
        var zlib = new MemoryStream();
        zlib.WriteByte(0x78); zlib.WriteByte(0xDA);
        using (var deflate = new DeflateStream(zlib, level, true)) deflate.Write(data, 0, data.Length);
        uint adler = Adler32(data);
        zlib.Write(new[] { (byte)(adler >> 24), (byte)(adler >> 16), (byte)(adler >> 8), (byte)adler }, 0, 4);
        return zlib.ToArray();
    }

    static int Paeth(int a, int b, int c) {
        int p = a + b - c, pa = Math.Abs(p - a), pb = Math.Abs(p - b), pc = Math.Abs(p - c);
        return pa <= pb && pa <= pc ? a : pb <= pc ? b : c;
    }

    static uint Adler32(byte[] data) {
        uint a = 1, b = 0;
        foreach (var v in data) { a = (a + v) % 65521; b = (b + a) % 65521; }
        return (b << 16) | a;
    }

    static readonly uint[] CrcTable = MakeCrcTable();
    static uint[] MakeCrcTable() {
        var table = new uint[256];
        for (uint n = 0; n < 256; n++) {
            uint c = n;
            for (int k = 0; k < 8; k++) c = (c & 1) != 0 ? 0xEDB88320u ^ (c >> 1) : c >> 1;
            table[n] = c;
        }
        return table;
    }

    static void Put32(byte[] buffer, int at, uint v) {
        buffer[at] = (byte)(v >> 24); buffer[at + 1] = (byte)(v >> 16); buffer[at + 2] = (byte)(v >> 8); buffer[at + 3] = (byte)v;
    }

    static void Chunk(Stream file, string kind, byte[] body) {
        var head = new byte[8];
        Put32(head, 0, (uint)body.Length);
        Encoding.ASCII.GetBytes(kind, 0, 4, head, 4);
        uint crc = 0xFFFFFFFFu;
        for (int i = 4; i < 8; i++) crc = CrcTable[(crc ^ head[i]) & 0xFF] ^ (crc >> 8);
        foreach (var v in body) crc = CrcTable[(crc ^ v) & 0xFF] ^ (crc >> 8);
        var tail = new byte[4];
        Put32(tail, 0, crc ^ 0xFFFFFFFFu);
        file.Write(head, 0, 8); file.Write(body, 0, body.Length); file.Write(tail, 0, 4);
    }
}
'@

# Which week, day and month to show (see the top).
$today = (Get-Date).Date
$weekKeys = if ([int]$today.DayOfWeek -in 1, 2) { 'key left; wait 300; ' } else { '' }
$dayBack = @(12, 9, 16, 20) | Where-Object { [int]$today.AddDays(-$_).DayOfWeek -in 1..4 } | Select-Object -First 1
if (-not $dayBack) { $dayBack = 12 }
$dayKeys = 'key left; wait 150; ' * $dayBack
$monthKeys = if ($today.Day -lt 15) { 'click prev range; wait 700; ' } else { '' }

$script = 'wait 2500; ' +
    "click Week; wait 800; $weekKeys" + 'wait 700; shot week; ' +
    "click Day; wait 500; $dayKeys" + 'wait 800; shot day; ' +
    "click Stats; wait 600; click range Month; wait 700; $monthKeys" + 'wait 600; shot stats; ' +
    'click Day; wait 400; key t; wait 600; shot switcher-behind; embed on; key ctrl+k; wait 900; shot switcher; ' +
    'key esc; wait 300; embed off; wait 300'

New-Item -ItemType Directory -Force $Out | Out-Null
if (-not $Reuse) {
    Remove-Item -Recurse -Force $raw -ErrorAction SilentlyContinue
    New-Item -ItemType Directory -Force $raw | Out-Null
    $trace = Join-Path $raw 'trace.log'
    $saved = @{}
    foreach ($name in 'COOK_DATA_DIR', 'COOK_TOUR_NOW', 'COOK_HOTKEY', 'COOK_TRACE', 'COOK_TOUR_SCRIPT', 'COOK_TOUR_SHOTS') {
        $saved[$name] = [Environment]::GetEnvironmentVariable($name)
        [Environment]::SetEnvironmentVariable($name, $null)
    }
    try {
        $env:COOK_TRACE = $trace
        $env:COOK_TOUR_SHOTS = $raw
        $env:COOK_TOUR_SCRIPT = $script
        Write-Host "Demo from $Exe; the Day view $dayBack days back"
        $demo = Start-Process $Exe -ArgumentList '--demo' -PassThru
        $clock = [Diagnostics.Stopwatch]::StartNew()
        $done = $false
        # The window process exits when the tour ends (`ui_exit` in the trace).
        while (-not $done -and $clock.Elapsed.TotalSeconds -lt $TimeoutSeconds) {
            Start-Sleep -Milliseconds 300
            if (Test-Path $trace) { $done = [bool](Select-String -Path $trace -Pattern ' ui_exit ' -SimpleMatch -Quiet) }
            if ($demo.HasExited) { throw "The demo exited early (code $($demo.ExitCode))." }
        }
        if ((Test-Path $trace) -and (Select-String -Path $trace -Pattern 'tour_label_missing' -SimpleMatch -Quiet)) {
            Write-Warning "The tour missed a label: see $trace"
        }
    } finally {
        if ($demo -and -not $demo.HasExited) {
            # Quit demo, once its hidden window exists (it deletes the demo's folder).
            $quit = [Diagnostics.Stopwatch]::StartNew()
            while (-not [CookShots]::Quit($demo.Id) -and $quit.Elapsed.TotalSeconds -lt 10) { Start-Sleep -Milliseconds 200 }
            if (-not $demo.WaitForExit(15000)) { Write-Warning "The demo (PID $($demo.Id)) didn't quit: quit it from its tray icon." }
        }
        foreach ($name in $saved.Keys) { [Environment]::SetEnvironmentVariable($name, $saved[$name]) }
    }
    if (-not $done) { throw "The tour didn't finish within $TimeoutSeconds s." }
    if (Test-Path $demoDir) { Write-Warning "The demo's folder is still there: $demoDir" }
}

foreach ($name in 'week', 'day', 'stats') {
    $bytes = [CookShots]::Save((Join-Path $raw "$name.png"), (Join-Path $Out "$name.png"), $null)
    Write-Host ('{0}.png: {1:N0} KB' -f $name, ($bytes / 1KB))
}
# The switcher: cut out along its frame (see Popup).
$box = [CookShots]::Popup((Join-Path $raw 'switcher.png'), (Join-Path $raw 'switcher-behind.png'))
if (-not $box) { throw 'The switcher was not found in switcher.png.' }
$bytes = [CookShots]::Save((Join-Path $raw 'switcher.png'), (Join-Path $Out 'switcher.png'), $box)
Write-Host ('switcher.png: {0:N0} KB, {1} x {2} cut at {3}, {4}, corners {5} px' -f ($bytes / 1KB), ($box[2] - $box[0]), ($box[3] - $box[1]), $box[0], $box[1], $box[4])
