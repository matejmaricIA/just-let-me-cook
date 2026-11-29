# Step 0 results: feasibility on Windows

Measured on 2026-11-25. This is the step 0 build from SPEC.md section 10: a
tray process with a hotkey that starts an egui window process, measured
against the budgets in section 6. There is no database and no timer; the
windows show dummy data.

## Verdict

| Budget (SPEC.md 6) | Measured, glow as specified | With the font-atlas cap (see Levers) | Verdict |
|---|---|---|---|
| `cook.exe` ≤ 10 MB | **4.03 MB** (4,222,976 bytes, final build) | same | **Go** |
| Background RAM ≤ 10 MB, aim ~5 | **1.17 MB** after start, 1.12 MB after 60 s idle, 1.14 MB after windows were opened and closed | 1.16 MB | **Go** |
| RAM with the window open ≤ 40 MB | **18.9 MB** switcher, **20.4 MB** main window, **25.8 MB** main window plus the switcher (median of 5 openings) | **15.4 MB** switcher, **15.0 MB** main, 31.1 MB main plus switcher (see Other findings) | **Go** |
| CPU when idle ~0% | Background: **0 ms CPU and 0 wake-ups in 60 s**. Window process: our UI thread sleeps, but Intel's OpenGL driver wakes ~90×/s (~0.2–0.9% of one core) while a window is open. | same | **Go** for the background; see the note on the window process |
| Hotkey to switcher visible: ≤ 200 ms in SPEC.md, **relaxed to ~300 ms by the user** (see Decision) | **256 ms median, 1021 ms worst** (10 runs). Without the first, cold-cache run: 253 ms median, 281 ms worst. | 228 ms median in a short batch, 291 ms median in a full run under heavier memory pressure | **Go** against ~300 ms (median, warm file cache). No-go against 200 ms. |
| Screens with 10 years of data | Not covered by step 0 (no database) | | Step 1 |

The two-process design holds for size, background RAM, background CPU and
window RAM. The background process is about 1 MB with no wake-ups, and all of
the window's memory goes back to the OS when it closes. RAM with a window open
is about half the budget.

**The original 200 ms hotkey budget is missed.** About 55% of the time is
starting eframe and creating the OpenGL context, which loads Intel's OpenGL
driver; about 25–30% is the first draw and swap. Our own code accounts for
under 10 ms of it. No cheap lever gets it under 200 ms: the best (the
font-atlas cap) brings the median to ~230 ms, and wgpu is slower and uses 10×
the RAM. The user then relaxed the budget to ~300 ms, which the medians meet
(see Decision).

## Decision (2026-11-25)

The user relaxed the hotkey budget from 200 ms to **~300 ms**. The CPU-renderer spike and the pre-started hidden window (options a and b below) are not pursued.

What ~300 ms covers, and what it doesn't:

| Case | Measured | Against ~300 ms |
|---|---|---|
| Median, warm file cache | 228 ms (with the atlas cap), 244–256 ms (without) | Met |
| Median under heavy memory pressure (1.0 GB available) | 291 ms (with the atlas cap) | Met, with no margin |
| Single runs under memory pressure | up to 420–564 ms | Over |
| First press after boot, or after the driver was evicted from the file cache | 1.0–1.9 s | Over |

The budget therefore only holds as a **median with a warm file cache**.
At the user's request, SPEC.md section 6 now reads:

> Hotkey to switcher visible: ≤ 300 ms median (integrated GPU, warm file cache). The first press after boot can take 1–2 s while the GPU driver loads.

The matching risk in section 11 is updated too. The README should state the same. Keeping the margin depends on adopting the font-atlas cap in step 3.

## Machine

| | |
|---|---|
| OS | Windows 10 Pro 22H2 (10.0.19045) |
| CPU | Intel Core i5-8250U (4 cores / 8 threads, 1.6 GHz) |
| RAM | 7.9 GB. During the runs 1.0–2.2 GB was available and ~12 GB was committed, with Claude, Edge, Spotify, Stremio and Task Manager running. |
| GPU | Intel UHD Graphics 620 (integrated), driver 31.0.101.2140, 1920×1080 |
| Disk | Project and build output on F:; C: had 3.9 GB free |

## Build

- **eframe/egui 0.35.0** with the **glow** backend; winit 0.30.13, glutin 0.32.3, `windows` 0.62.2.
  eframe 0.36 and 0.37 need Rust 1.95, and 1.94.1 is installed.
  The workspace sets `rust-version = "1.94"` and resolver 3, so cargo picks dependency versions that build on it.
- eframe is built with `default-features = false, features = ["glow"]`: no wgpu, no default fonts, no accesskit, no persistence.
  eframe's `glow` feature still turns on egui-winit's `clipboard` and `links` features.
  One embedded font, Ubuntu Light from `epaint_default_fonts`, as a stand-in.
- The release profile is the one from SPEC.md 7.5.
- **Toolchain: `1.94.1-x86_64-pc-windows-gnu`, not MSVC.** This PC has no Visual Studio Build Tools or Windows SDK, so nothing links on the MSVC toolchain.
  The user chose the GNU toolchain over installing VS Build Tools.
  `scripts/env-gnu.ps1` sets up the shell, working around two problems on this PC:
  - The `windows` crate links through `raw-dylib`. On windows-gnu, rustc 1.94 creates those import libraries with `dlltool`, which needs an assembler (`as`) that rustup's toolchain doesn't include.
    The script stages the toolchain's `dlltool.exe` next to Cygwin's `as.exe` (GNU binutils 2.42).
  - `dlltool` passes paths to `as` without quoting, and the project folder name contains spaces.
    The script sets `CARGO_TARGET_DIR` to `F:\Desktop\Programiranje\just-let-me-cook-target`.

  An MSVC build would differ a little in exe size and process baseline. It would also depend on `VCRUNTIME140.dll` unless built with `+crt-static`.
  The big costs (GPU driver init and driver memory) are the same either way.
- Statically imported DLLs:
  - `kernel32`, `ntdll`, `user32`, `gdi32` and `msvcrt`
  - `advapi32`, `shell32`, `shlwapi`, `ole32` and `oleaut32`
  - `imm32`, `uxtheme`, `dwmapi` and `bcryptprimitives`
  - `OPENGL32` and `api-ms-win-core-synch`

  So the background process maps `OPENGL32.dll` and `GLU32.dll` too, because glutin links `opengl32` statically.
  It never loads Intel's driver (`ig9icd64.dll`), which only loads when a GL context is created.
  Delay-loading `opengl32` (MSVC's `/DELAYLOAD`) would trim the background a little further; not needed at 1.2 MB.

## What was built

- `crates/cook`, binary `cook`; `crates/core` is an empty stub.
- **Background process** (`cook`), in `src/platform/windows.rs` and `src/background.rs`:
  - Plain Win32 with no GUI toolkit, in a single thread that blocks in `MsgWaitForMultipleObjectsEx(INFINITE)` and has no timers.
  - A hidden window for the tray icon (`Shell_NotifyIcon`, placeholder `IDI_APPLICATION` icon). Left-click opens the main window; right-click shows a menu with Open and Quit. The icon is added again after Explorer restarts (`TaskbarCreated`).
  - `RegisterHotKey` for Ctrl+Alt+Space, which opens the switcher.
  - A named pipe `\\.\pipe\just-let-me-cook-<session>` created with `FILE_FLAG_FIRST_PIPE_INSTANCE`. It is both the single-instance lock and the IPC channel: a second `cook` sends `main` and exits.
  - The background starts `cook --ui switcher|main` on demand. If the window process is already running, it forwards the request over the window process's own pipe (`...-ui-<session>`).
    The window process replies `k` (done) or `r` (respawn: it is closing, or it is a switcher being asked to become the main window). On `r` the background waits for it to exit and starts a new one.
- **Window process** (`cook --ui ...`), in `src/ui/`:
  - eframe on glow.
  - The switcher is a borderless, always-on-top window without a taskbar button. It's placed at the top center of the monitor under the mouse, in physical pixels, before it's first shown. It filters 30 dummy items; ↑/↓ move the selection, and Esc or losing focus closes it.
  - The main window has a sidebar plus a week grid: 24 h × 7 days, about 50 colored blocks with text and hover tooltips, scrolled to working hours.
  - The hotkey while the main window is open shows the switcher as a second window in the same process.
  - The cursor blink is off, so egui repaints only on input.
  - The process exits when its window closes.
- **Trace:** with `COOK_TRACE=<file>`, both processes append `pid event QPC-ticks private-working-set` lines. `QueryPerformanceCounter` is one clock for the whole machine, so differences between processes are valid.

## How each number was measured

`scripts/measure.ps1`, run as `.\scripts\measure.ps1 -Hotkey ctrl+alt+shift+f9` against the release build. It writes raw JSON plus the trace next to the exe.

- **Size:** the file size of `release\cook.exe`.
- **RAM:** private working set from `K32GetProcessMemoryInfo` (`PROCESS_MEMORY_COUNTERS_EX2.PrivateWorkingSetSize`), which is Task Manager's "Memory (private working set)".
  It's cross-checked against the "Working Set - Private" counter, read through WMI (`Win32_PerfRawData_PerfProc_Process.WorkingSetPrivate`) so it works on any display language. The two matched to the KB every time.
  Private commit is recorded too.
  Window process numbers are sampled 250, 500, 1000 and 2000 ms after the first frame; within a run they were flat.
- **Idle CPU:** the process's CPU time over 60 s. Wake-ups are counted as the difference in each thread's cumulative context-switch count (`Win32_PerfRawData_PerfProc_Thread`).
  Each thread is matched by ID, so worker threads that exit in between (the Windows loader's) don't skew the count.
- **Hotkey latency:**
  - The script presses the hotkey with `SendInput`.
  - The background logs `bg_hotkey` when it handles `WM_HOTKEY`.
  - The window process logs `ui_first_frame_presented` at the start of its second frame. eframe shows the window and swaps the first frame's buffers before that.
  - A helper thread then calls `DwmFlush()` and logs `ui_first_frame_composed`, when the desktop compositor has put the frame on screen.
  - **The reported latency is `bg_hotkey` → `ui_first_frame_composed`**, over 10 runs, each closed with Esc.
  - Across all 94 hotkey runs in every batch, the switcher was the foreground window when checked in 93, and all 94 closed on Esc, so the one exception had focus by then.
- **Main window:** opened by posting the tray icon's left-click message to the background window. It's the same code path as a real click, minus Explorer.
- **Second instance and Quit:** a second `cook.exe` forwards to the running instance and exits. Quit posts the tray menu's Quit command.
- **The hotkey was Ctrl+Alt+Shift+F9, not Ctrl+Alt+Space.** Another program on this PC already owns Ctrl+Alt+Space, so `RegisterHotKey` fails for it; Windows doesn't say which program, but it's most likely the Claude desktop app's quick entry.
  A step-0-only `COOK_HOTKEY` variable picks another combination; it's the same `RegisterHotKey`/`WM_HOTKEY` path.

## Hotkey → switcher: where the time goes

Medians over 12 runs (the `glow-base` batch), in milliseconds:

| Step | Trace events | ms |
|---|---|---|
| Background handles the hotkey, starts the window process | `bg_hotkey` → `bg_spawned` | 4 |
| Process start (loader, CRT, our `main`) | `bg_spawned` → `ui_start` | 18 |
| eframe init: event loop, window, **OpenGL context (loads Intel's driver)**, glow painter | `ui_start` → `ui_gl_ready` | **136** |
| Our first `ui()` pass (layout, glyph rasterizing) | `ui_first_frame_start` → `ui_first_ui_end` | 5 |
| First tessellate, font-atlas upload, **first draw**, buffer swap | `ui_first_ui_end` → `ui_first_frame_presented` | **67** |
| Compositor shows it | → `ui_first_frame_composed` | 13 |
| **Total** (median of the totals; the step medians don't add up exactly) | | **250** |

The private working set at each step (run 2 of the full run):

| Event | Private WS |
|---|---|
| `ui_start` | 1.0 MB |
| `ui_gl_ready` | 11.5 MB (+10.5 MB: OpenGL driver) |
| `ui_first_frame_start` | 13.6 MB |
| `ui_first_frame_composed` | 18.6 MB (+5 MB: font atlas and first frame) |

**The first press after a while is much slower:** 1021 ms and 1896 ms as run 1 of the two full runs.
In the 1021 ms run, `ui_start` → `ui_gl_ready` alone took 671 ms. That is the OpenGL driver's DLLs loading from disk: `ig9icd64.dll` and the shader compiler `igc64.dll`, 56 MB.
It will happen on the first hotkey press after boot, or after memory pressure evicts the driver from the file cache, which is likely on an 8 GB machine.
**Under memory pressure,** single runs also stall in process creation. With 1.0 GB available, one run took 60 ms to spawn and 235 ms for the process to start, against ~4 ms and ~18 ms normally.

The warm path is the hotkey while the main window is already open: the switcher opens as a second window in the running process. It takes **52–93 ms (median 66 ms)** in the baseline run and 53–244 ms (median 127 ms) in the heavier-pressure run.

## Levers tried

Cold switcher runs on the same machine, which was in normal use, so allow ±20–30 ms of noise between batches.

| Variant | Median | Worst | Median without run 1 | Switcher RAM (private WS / commit) | eframe+GL init / first paint+swap (medians) |
|---|---|---|---|---|---|
| **glow, as specified** (full run) | 256 ms | 1021 ms (run 1) | 253 ms | 18.9 / 32.7 MB | 140 / 84 ms |
| glow, as specified (`glow-base`, 12 runs) | 250 ms | 419 ms | 244 ms | 19.0 / 32.8 MB | 136 / 67 ms |
| glow (`glow-vsync-on`, an earlier batch of the same build) | 286 ms | 1422 ms (mid-batch spike) | 271 ms | 19.0 MB | 170 / 76 ms |
| glow, vsync off (`COOK_VSYNC=0`) | 266 ms | 437 ms | 268 ms | 19.6 MB | 151 / 69 ms |
| glow, font atlas capped at 2048 px (`COOK_MAX_TEXTURE=2048`, 12 runs) | **228 ms** | 276 ms | 231 ms | **13.9 / 27.7 MB** | 126 / 60 ms |
| glow, font atlas cap (full run, 1.0 GB available) | 291 ms | 1896 ms (run 1) | 287 ms | 15.4 / 29.0 MB | 141 / 97 ms |
| wgpu 29, default backends (`--features wgpu`) | 342 ms | 2380 ms | 335 ms | **244 / 269 MB** | 222 / 68 ms |
| wgpu 29, DX12 (`WGPU_BACKEND=dx12`) | 291 ms | 944 ms | 285 ms | **289 / 301 MB** | 190 / 54 ms |
| wgpu 29, Vulkan (`WGPU_BACKEND=vulkan`) | 267 ms | 305 ms | 262 ms | **222 / 237 MB** | 157 / 67 ms |

Notes on the levers:
- **Font atlas cap:** egui makes its font atlas as wide as the GPU allows, 16384 px on this driver, and uploads all of it on the first frame. Capping the size egui assumes at 2048 (`App::raw_input_hook`) is a one-line change.
  It saves 4–5 MB with one window open and a few ms. Recommended for step 3, whatever else is decided. Check its effect with two windows open (see Other findings).
- **vsync:** no measurable effect on the first frame.
- **wgpu instead of glow:** slower to start with every backend, and over 5× the RAM budget. The exe grows to 7.13 MB (7,473,152 bytes). Not an option; this confirms SPEC.md 7.5's choice of glow.
- **opt-level 3 instead of "s":** not tried. Our code's whole first pass is ~5 ms. The 200+ ms are spent in the GPU driver (context creation, first draw, swap), which compiler flags on our side don't touch.

## Other findings

- **Ctrl+Alt+Space was already taken on this PC**, most likely by the Claude desktop app's quick-entry shortcut.
  This makes the hotkey setting (SPEC.md 4.9) matter from day one. The app should also tell the user when `RegisterHotKey` fails, for example in the first-launch message (4.11), which assumes the hotkey works.
- **Idle wake-ups in the window process come from the GPU driver.** While any window is open, two threads started inside `ig9icd64.dll` wake about 87 and 6 times a second, using 2–9 ms of CPU per second in total.
  Our UI thread had 0 wake-ups in 10 s with the mouse outside the window, and 2 with the mouse parked over a block (its tooltip). So "repaint only on input" works.
  The background process loads no GPU driver and has no wake-ups at all, which is what the "no wake-ups while no timer runs" budget is about. It is one more reason the window process should exit when closed.
- **Memory pressure trims working sets.** In a debug-build smoke test, the main window reported 21 MB from inside right after its first frame and 1.8 MB from outside 4 s later. The release runs didn't show this within a run.
  Private working set is what SPEC.md 6 asks for and what Task Manager shows. It can drop on a loaded 8 GB machine, so the README should state the conditions. Private commit (28–33 MB per window process) is the upper bound.
- **Second window in the same process:** each time the switcher opens over the main window, the process grows a little.
  - **Baseline:** 23.3 → 25.0 → 26.6 → 25.8 → 25.9 MB over five openings, settling at ~26 MB; commit stayed at 32–34 MB.
  - **With the font-atlas cap:** 25.9 → 29.0 → 31.1 → 32.1 → 32.9 MB, while commit levelled off at ~39 MB after the second opening, so it looks like pages coming back in rather than a leak.

  Both are within budget, but a main window kept open all day with many switcher openings needs a soak test (step 5).
- **Focus:** the background calls `AllowSetForegroundWindow` before starting or messaging the window process. With that, the switcher had keyboard focus in 93 of 94 hotkey runs when checked, and in all 94 by the time Esc was pressed.
- **Close and quit:**
  - After WM_CLOSE, the main window process exited in 164 ms (432 ms under heavier pressure).
  - Quit through the tray command took 82–85 ms, left no `cook` process behind, and removed the tray icon.
  - A second `cook` launch exited at once and the main window opened.

## Deviations from SPEC.md and the step 0 brief

- **GNU toolchain instead of MSVC** (see Build). The release target for CI is still open.
- **Build output lives outside the project folder** (`..\just-let-me-cook-target`), only because the folder name contains spaces (see Build). The wgpu comparison build went to `..\just-let-me-cook-target-wgpu`, deleted after measuring; rebuild it with `cargo build --release --features wgpu`. The GitHub repo name `just-let-me-cook` doesn't have this problem.
- **`cook switch`** (SPEC.md 4.13) is in, as a one-line scripting aid; the command line as a whole is step 2.
- **Step-0-only knobs** that should go or become real settings later:
  - `COOK_TRACE`: the startup trace
  - `COOK_HOTKEY`: hotkey override, until the hotkey setting in step 7
  - `COOK_VSYNC=0` and `COOK_MAX_TEXTURE=<px>`: lever experiments
  - the `wgpu` cargo feature: backend comparison
- **The tray menu** has only Open and Quit. The running timer and the last 5 projects come with the data in step 2.
- **The switcher as a second window:** when the window process is showing the switcher and the main window is requested, it closes and a new process opens the main window. That only happens via a second `cook` launch, since clicking the tray already makes the switcher lose focus and close. The switcher's window would otherwise need to change into a decorated, taskbar-visible window.
  When the main window is open, the hotkey opens the switcher as a second egui window in the same process.

## Recommended next step

1. **Go ahead with step 1 (core).** With the relaxed ~300 ms hotkey budget, every step 0 budget is met and the architecture stays as specified: two processes, glow, the window process exits on close.
2. **The hotkey budget is decided:** ~300 ms, see Decision. The options below are kept for the record, in case real use shows the latency matters more than expected.
   SPEC.md 11 asked for alternatives to be evaluated first.
   The cost is Intel's OpenGL driver: ~140 ms to start it, ~60–100 ms for its first draw, and ~10 MB of RAM, plus up to ~2 s when its DLLs aren't in the file cache. Glow can't get under 200 ms on this machine. Options, in the order I'd try them:
   - **a. Time-boxed spike (about a day): draw the window process on the CPU instead of the GPU.** egui produces triangle meshes that can be rasterized in software and blitted with a plain Win32/softbuffer surface.
     This skips the driver entirely, which removes its startup time, its ~10 MB and its idle wake-ups.
     Unknowns: per-frame cost at 1100×720 when the week view repaints, and how mature the available crates are (to be checked).
     The same `measure.ps1` measures it, and the architecture doesn't change.
   - **b. SPEC.md 11's fallback: keep a window process started and hidden.** The warm path measured 52–127 ms median.
     It would add ~15–20 MB that never goes away, plus the driver's ~90 wake-ups/s around the clock. That breaks the spirit of the background RAM and "no wake-ups" budgets.
   - **c. Relax the budget** to about 300 ms for integrated GPUs, and state it in the README with the cold-cache caveat. **Chosen.**
3. **Adopt the 2048-px font-atlas cap** in step 3: the ~300 ms budget relies on its margin. Soak-test the switcher opening many times over the main window in step 5.
4. **SPEC.md section 6 is updated** to the wording in Decision. Section 11's hotkey and window-RAM risks now carry the step 0 numbers.
5. **Handle a taken hotkey:** report a failed `RegisterHotKey`, and make the hotkey setting (step 7) and the first-launch message (4.11) cover it.
6. **Pick the release toolchain** (MSVC on GitHub's Windows runners, or GNU as here). Re-measure size and the background baseline on whichever ships.

## Reproducing

```powershell
. .\scripts\env-gnu.ps1                 # only on a PC without VS Build Tools (see Build)
cargo build --release
.\scripts\measure.ps1 -BackgroundOnly   # no windows, no typing
.\scripts\measure.ps1 -Hotkey ctrl+alt+shift+f9   # full run, ~4 minutes, hands off the PC
$env:COOK_MAX_TEXTURE = '2048'; .\scripts\measure.ps1 -LatencyOnly -Runs 12 -Hotkey ctrl+alt+shift+f9   # one lever
```

Raw output of the runs above:
- `just-let-me-cook-target\release\step0-measurements.json`: baseline full run, with its `.trace.log`
- `just-let-me-cook-target\release\step0-background.json`: background only
- `just-let-me-cook-target\levers\*.json`: one file per lever batch
  - glow: `glow-base`, `glow-vsync-on`, `glow-vsync-off`, `glow-tex2048`, `full-tex2048`
  - wgpu: `wgpu-default`, `wgpu-dx12`, `wgpu-vulkan`
