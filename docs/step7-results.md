# Step 7 results: settings, start with Windows, first launch, demo mode, the icon

Built on 2026-11-28. This is step 7 from SPEC.md section 10, Windows only
(Ubuntu's share is step 8). It comes before step 6 (stats), as
`docs/step5-plan.md` proposed. The plan was `docs/step7-plan.md`. Its 15
decisions are built as recommended, and three more came up while building
(see Decisions). With this step the hotkey is set in Settings and Cook
starts with Windows: see "Using it daily".

After the write-up, the same day, a problem the checks found in step 5's
code was fixed: a window process whose UI thread stalled for a second
could be killed by the background process. See "Follow-up: a stalled
window is no longer killed".

## Verdict

| | Measured | Verdict |
|---|---|---|
| SPEC.md 4.9, 4.11, 4.14 and 4.1's icon and start with Windows | Each works end to end on a real database: unit tests for the rules, the tour's screens in both themes, a click script through every setting checked with `dbtool state`, and the background process checked with its trace and the registry (see How it was checked) | **Met** |
| RAM with the window open ≤ 40 MB | The Settings screen on 10 years of data **25.9 MB** (timer running) and 25.5 MB (no timer); **at most 32.1 MB** over every frame of a tour through Settings, the light theme, Back up now and the Week view; the demo's main window 15.4 MB | **Met** |
| No repaints while idle | On Settings: **5 frames in 5 s** with a timer running (the sidebar's clock, one a second) and **0** without one | **Met** |
| Hotkey to switcher ≤ 300 ms median | **231.2 ms** and **221.8 ms** medians in two runs of 10; **224.0 ms** over all 20 presses (200–257 ms, apart from one 904 ms first press). Step 5's 303 ms was with 0.4–1 GB free; this re-measure had 1.2–1.5 GB free. Step 7 adds nothing to this path (the switcher takes no icon) | **Met** |
| `cook.exe` ≤ 10 MB | **5.40 MB** (5,666,816 bytes), 132 KB more than step 5, about 52 KB of it the icon | **Met** |
| Background RAM ≤ 10 MB, no CPU while idle | **1.96 MB** after start, **1.94 MB** after 60 s idle, **0 ms CPU** in those 60 s; one check and one heartbeat a minute while a timer runs, as before | **Met** |
| Tests | `cook` **104 pass** (26 new, 5 of them the follow-up's; 1 more is the ignored perf test); `core` **82 of 83 pass**, with the known HDD test skipped. `cargo clippy --all-targets` is clean, also with `--features tour`, and `cargo clippy --release -p cook`; `cargo fmt --all --check` passes | **Met, except that one known test** |

## What was built

As in steps 3–5: the rules are plain data without egui in tested modules,
the screens draw on top, writes go through `Action` / `data::apply`
followed by one "changed" to the background process, and timed repaints
only through `ui/repaint.rs`. `core` needed no changes: `Settings` already
had every field, and the demo's data goes through its public API on an
in-memory database.

### Settings (`ui/settings.rs`; SPEC.md 4.9)
- **Where**: a Settings row at the bottom of the sidebar (Decision 1), opening in the main area like Day, Week and Stats.
- **One row per setting**, in SPEC.md 4.9's order, each saved as soon as it changes, as one `Action::SaveSettings` (Decision 4). Settings aren't undo steps.
  - **Hotkey**: the current one and **Change**. Change waits for a combination ("Press the new keys…"), saves it and the background process registers it on the "changed" that follows. `Esc` cancels (Decision 2). The main window's shortcuts are off meanwhile, so `Ctrl+K` or `Ctrl+1` reach the recorder. A letter, a digit or Space needs two of Ctrl, Alt and Shift; an F key works alone (Decision 3). Anything else is refused with the reason. A combination another program owns is said under it ("Ctrl+Alt+Shift+F11 is used by another program. Choose another one."): the background process now tells the window when `hotkey_unavailable` changes.
  - **Idle after** `15` minutes (0–999; "0 turns it off", and "Idle and away detection is off." at 0).
  - **Day starts at**, typed like the entry popup's times (`4`, `4:30`, `430`, `4am`) and shown in the clock setting's format.
  - **Start with Windows** ("Start in the tray when you sign in").
  - **Theme** (Dark, Light, System), applied at once to the open windows (Decision 5); **Week starts on** (Monday, Sunday); **Clock** (24-hour, 12-hour).
  - **Data folder**: its path, **Open data folder** (Explorer) and **Back up now**, which writes today's backup on a thread and says "Saved backups\cook-2026-11-28.db." (Decision 10).
- A wrong value (`abc` minutes, `25:00`) stays in its field with the reason under it in red and isn't saved; `Esc` goes back to the saved value. Both fields have fixed `TextEdit` ids.

### Start with Windows (`autostart.rs`, `background.rs`, `platform`; SPEC.md 4.1, 7.4)
- The value `JustLetMeCook` in `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, holding `"<folder>\cook.exe" --tray`.
- **The background process owns it** (Decision 6): at its start, and whenever the setting changes, it writes the value with its own exe's path or removes it. So a `cook.exe` that was moved is put right at its next start. It removes only a value that points at its own exe, so another copy of Cook with the setting off doesn't undo this one's.
- A `COOK_DATA_DIR` test instance uses `JustLetMeCook-dev-<hash>` (its pipe tag), so tests never touch the real value; demo mode never touches the registry.
- `cook --help` now lists `cook --tray` (Decision 15).

### First launch (SPEC.md 4.11)
- Unchanged where it already worked: the background process makes the data folder, `cook.db` and `backups\`, and the main window opens with "Create your first project, or press Ctrl+Alt+Space anywhere".
- When the hotkey can't be registered (Ctrl+Alt+Space is taken on this PC), the message says so and links to Settings: "Create your first project with + New project. Ctrl+Alt+Space is used by another program: choose another hotkey in **Settings**." (Decision 13).
- The tray balloon about a taken hotkey shows only when no window is open, since Settings and this message say it otherwise (Decision 14).

### Demo mode (`demo.rs`, `paths.rs`; SPEC.md 4.13, 4.14)
- `cook --demo` runs an instance of its own on `cook-demo\` next to `cook.exe` (Decision 7), with pipe names tagged `-demo`, "(demo)" in the window titles, "Demo · " in the tray tooltip and **Quit demo** in the tray menu. Its window processes inherit the demo folder through an internal environment variable. A second `cook --demo` shows the running demo's window.
- It has no global hotkey (`Ctrl+K` in its window opens the switcher), makes no daily backups and can't change start with Windows (Decision 8), so it can't take anything from a real instance.
- **The data** (Decision 9): about six weeks of made-up work up to today from a fixed pattern. There are six projects and an archived one ("Old site", worked on in the first weeks), tasks with estimates (four finished on earlier days) and Markdown notes on three projects. The entries are weekday blocks of 35–125 minutes with breaks and lunch, the odd evening or weekend session, and notes on some. A timer has been running on Webapp › Fix login ("staging repro") for 47 minutes. It's made in memory and written as one file with `VACUUM INTO`.
- **Quitting deletes the folder**, after the window process has exited and the database is closed. A folder left by a crash or a shutdown is wiped at the next `cook --demo`. Only a folder with Cook's marker file (`demo.txt`) is ever deleted; a `cook-demo` folder without it is refused with a message.

### The icon (`icon.rs`, `build.rs`, `build/res.rs`; SPEC.md 4.1, 7.2)
- **The frying pan**, drawn in code: a round pan seen from above with a darker rim, a light sheen along the inside's top left, and its handle to the top right. The handle is thicker at the grip, with a hanging hole from 32 px up. The tray draws it as before, in the running project's color and grey when nothing runs.
- **The exe's icon** is the same pan in the palette's orange (Decision 11) at 16, 20, 24, 32, 40, 48, 64 and 256 px. `build.rs` draws them, writes the `.ico` (32-bit images, and a PNG for 256 px with a small deflate of its own) and a COFF object holding icon resource 1, and links it into `cook.exe`. No resource compiler and no crate (Decision 12); about 52 KB.
- **The windows** (the main window, the idle popup on its own) take the exe's icon for the title bar, the taskbar and Alt+Tab on their first frame, at the system's small and large icon sizes. The idle popup over the main window gets the pan drawn at the small size; the switcher has no title bar or taskbar button.
- `assets/cook.ico` and `assets/cook.png` (256 px), written by `cargo run -p cook --example icon`.

### Other changes
- `hotkey.rs`: a hotkey as data (parse, write back, the rule, the virtual-key code); `platform::parse_hotkey` uses it.
- `background.rs`: trace marks for checking settings by hand (`bg_hotkey_registered`, `bg_settings_idle_<n>`, `bg_settings_autostart_<on>`, `bg_autostart_written|removed|kept`, `bg_demo_ready`, `bg_demo_removed`).
- `ui/style.rs`: `set_theme`; `ui/main_window.rs`: `View::Settings`, the live theme, the first-launch message; `ui/sidebar.rs`: the Settings row; `backup::file_name` public.
- `ui/tour.rs`: the sidebar rows and every Settings control can be clicked by label; scripts `COOK_TOUR_SETTINGS` and `COOK_TOUR_SETTINGS_CLICKS`; `COOK_TOUR_DRY_OPEN` keeps Open data folder from opening Explorer windows during a tour.
- `examples/dbtool.rs`: `set start_with_os|week_start|clock|day_start`, `app_state <key> <value>`, and `state` shows every setting.

## How it was checked

**Unit tests** (`cook`: 104 pass, 26 of them new, 5 of those the follow-up's), on in-memory databases with a frozen clock in CET where data is involved:
- **Hotkeys** (`hotkey.rs`, `platform`): parsing and writing back (`ctrl + alt + shift + f9` → `Ctrl+Alt+Shift+F9`), the virtual-key codes, the rule (`Ctrl+Alt+K`, `F9`, `Shift+F9` yes; `Ctrl+K`, `Shift+K`, `Win+K`, `K` no), and the reasons the background process gives.
- **The recorder and the form** (`ui/settings.rs`): a key event with its modifiers → `Ctrl+Alt+Shift+K`, `Ctrl+Alt+Space`, `F9`, `Ctrl+Alt+7`; `Esc` cancels; `Ctrl+K` and an arrow refused with their reasons; minutes `0`, `15`, `999` yes and `-1`, `1000`, `abc`, `+5` no; day start `4`, `4:30`, `430`, `4am` yes, `25:00` no, and what's shown reads back; the hotkey's line when it's taken, can't be one, or in demo mode.
- **Settings through `core`** (`ui/data.rs`): `Action::SaveSettings` with every field changed, read back whole, and the calendar following (a Sunday week).
- **Start with Windows** (`autostart.rs`): the value's name (real, test instance), the quoted command, and the rule: on → write when missing or pointing elsewhere; off → remove only our own (any case, any arguments).
- **Demo** (`demo.rs`): six projects and an archived one, notes, done tasks and estimates; over 120 entries on 30+ days, none overlapping or ahead of now; the 47-minute timer; the same data twice for the same day; a timer that still fits at 00:20; the folder rule (made with the marker, a leftover wiped, removed on quit, someone else's refused and kept).
- **The icon** (`icon.rs`, `build/res.rs`): the color inside, the rim, the handle and clear corners at every size, the hole and the sheen at 64 px; the `.ico`'s entries and offsets; the PNG inflated back (a test inflater) to the exact pixels, under 40 KB; the resource object's section, relocations and directory tree down to the icon group naming every image. `cook.exe`'s icon was also read back by Windows (`ExtractAssociatedIcon`).
- **Paths** and the command line: the demo folder next to the exe (temp only when that can't be made); `cook --demo`.

**By hand, without screen capture**, with the developer tour (debug build) on `COOK_DATA_DIR` folders on F:, seeded from step 4's `seed-calendar` copy, and drivers in `just-let-me-cook-target\step7\` (`common.ps1` holds the helpers). Screenshots (recompressed): `step7\shots-dark`, `shots-light`, `shots-clicks`, `shots-sync`, `shots-demo`.

| Run | What it did | Result |
|---|---|---|
| `screens.ps1`, dark and light | Settings (`COOK_TOUR_SETTINGS`): as it opens, recording, a refused `Ctrl+K`, `abc` minutes, `25:00`; with `hotkey_unavailable` set; the first launch on a folder that doesn't exist yet, with its own background process | As described above, in both themes. The first launch made the folder, `cook.db` and `backups\`; Ctrl+Alt+Space was taken (`bg_hotkey_unavailable`), so the message linked to Settings, and the tour's click on the link opened it. Found and fixed: the labels sat centered against two-line rows (now lined up with the first line), and the recorder's refusal mentioned the Win key, which it can't see |
| `clicks.ps1` (`COOK_TOUR_SETTINGS_CLICKS`) | Every setting changed once, Back up now, Open data folder (dry), then the Day and Week views | `dbtool state` before: `idle_minutes=15 hotkey="Ctrl+Alt+Space" day_start=00:00 start_with_os=false theme=Dark week_start=Monday clock_24h=true`; after: `idle_minutes=5 hotkey="Ctrl+Alt+Shift+K" day_start=04:30 start_with_os=true theme=System week_start=Sunday clock_24h=false` (the theme went Light, then back to System at the end). `last_backup` and `backups\cook-2026-11-25.db` (the tour's frozen date). The Week view started on Sunday with 12-hour times, in the light theme. Found and fixed: the recorder read only egui's `ctrl` flag, while the tour (like egui's own shortcuts) sets `command`; real presses set both |
| `sync.ps1`, with the background process | **A.** Change the hotkey from Ctrl+Alt+Shift+F9 to F10 in Settings, then press both for real (SendInput). **B.** Change it to F11, which a second test instance holds. **C.** Idle threshold 0 for 150 s, then 15 for 90 s, a timer running. **D.** Start with Windows on, off. **E.** Light, System, Dark | **A.** `bg_hotkey_registered` after the change; F10 → `bg_hotkey`, `ui_switcher_requested`, `bg_forwarded` (the switcher opened over Settings); F9 → nothing. **B.** `bg_hotkey_unavailable`, `hotkey_unavailable "Ctrl+Alt+Shift+F11"`, and the red line in Settings (screenshot). **C.** `bg_settings_idle_0`: **0 checks and 0 heartbeats in 150 s**; `bg_settings_idle_15`: checks again (1 check, 1 heartbeat in 90 s). **D.** `bg_settings_autostart_true` → `bg_autostart_written`, `bg_settings_autostart_false` → `bg_autostart_removed`. **E.** Screenshots in each theme, switched live. The first run found a step 5 problem, since fixed (see the follow-up) |
| `autostart-live.ps1` | The checkbox with the background process running, the registry polled every 200 ms | The test instance's value appeared 5.4 s after start (1.5 s after the click) as `"…\debug\cook.exe" --tray`, and went when the box was cleared |
| `autostart.ps1` | The background process's start, three times | Setting on, value pointing at `E:\Old\cook.exe`: rewritten with this exe. Off, pointing at this exe: removed. Off, pointing at `E:\Other\cook.exe`: left alone. The real `JustLetMeCook` value: absent before and after |
| `demo.ps1` | `cook --demo` from a shell without `COOK_DATA_DIR`, next to a running test instance; the tour takes pictures; a second `cook --demo`; `dbtool notify` to the test instance; Quit demo | `debug\cook-demo` made with `demo.txt` and `cook.db`: 7 projects, 157 entries in 50 days, Webapp › Fix login running for 47 minutes. No hotkey, backup or start-with-Windows marks. The window titled "Just Let Me Cook! (demo)". The second `cook --demo` exited (code 0) and the running demo opened a window. The test instance answered on its own pipe, heard nothing from the demo, and its entries and projects were unchanged (`dbtool` with a frozen clock). Quit: `bg_demo_removed`, the folder gone |
| `ram.ps1` (release, `tour` feature) | Memory on the Settings screen on 10 years of data, and frames while it sits there | See Measurements |

Not checked:
- **A person using it.** The recorder was driven by the tour's key events, not real key presses (the real hotkey was pressed only to check the registration). The look of the icon in the title bar and taskbar was checked through the API calls and the exe's icon, not by looking at the screen.
- **Signing in to Windows** with start with Windows on: the value was checked, not a sign-in.
- **An MSVC build**: the resource object was linked by GNU ld only (Open issues 4).

## Measurements

On the step 0 machine (i5-8250U, Intel UHD 620, Windows 10 22H2, 7.9 GB),
release build from `rel5`, data folders on F: (a spinning disk), with
360 MB–1.1 GB of RAM free during the day. RAM is the private working set,
as in steps 0–5.

### Size

| | Step 7 | Step 5 |
|---|---|---|
| `cook.exe` | **5.40 MB** (5,666,816 bytes) | 5.28 MB (5,535,232 bytes) |
| … of which the icon resource | 52 KB (eight images; the 256 px one a 9 KB PNG) | none |

### RAM on the Settings screen, and frames while it sits there

`ram.ps1`: the release build with the `tour` feature (`rel5\cook-tour.exe`)
on copies of step 1's 10-year database (14,565 entries, a running timer),
`COOK_TRACE` recording the private working set at each `tour_*` mark. Raw
output: `just-let-me-cook-target\step7\ram\*.trace.log`.

| Screen | Private working set |
|---|---|
| Main window, the Day view after 1.5 s | 20.1 MB (step 5: 20.0) |
| **Settings**, 1.5 s after opening / after 5 s idle | **25.9 / 25.9 MB** |
| … in the light theme (switched live) / after Back up now / back in dark | 27.3 / 27.0 / 25.8 MB |
| Week view, then Settings again | 26.1 / 26.2 MB |
| Peak over all frames of that tour | **32.1 MB** |
| Settings with no timer, and 5 s later | 25.5 / 25.5 MB |

Frames of the window itself in 5 s on Settings, the tour asking for none
(counted as in step 5): **5 with a timer running** (the sidebar's clock,
one a second) and **0 without**. Recording a hotkey and typing in the
fields repaint only on input; Back up now's thread asks for one frame when
it's done.

### The background process

`bg-ram.ps1`: `cook --tray` (release) on a copy of the 10-year database
with a timer running.

| | Step 7 | Step 5 |
|---|---|---|
| Private working set after start / after 60 s idle | **1.96 / 1.94 MB** | 1.99 / 1.95 MB |
| CPU in those 60 s | **0 ms** | 0 ms |
| Wake-ups | the start's heartbeat, then a check and a heartbeat at 59.8 s | the same |

### Demo mode

`bg-ram.ps1` and `demo.ps1`:

| | Release | Debug |
|---|---|---|
| `cook --demo` → its data written (`bg_demo_ready`) | **1.1 s** | 0.6–1.3 s in two runs |
| → the main window's first frame | 3.6 s | 3.7–4.5 s |
| The demo's background process / main window | 1.70 MB / 15.4 MB | |
| Its folder | 176 KB (`cook.db` 7 projects, 157 entries) | |
| Quit → folder gone | yes, in every run (3 of 3) | |

Writing the demo's file is one `VACUUM INTO` of an in-memory database
instead of a few hundred transactions, which on this disk would take
5–15 s (12–45 ms each, step 4).

### `scripts/measure.ps1`: hotkey latency, the switcher and the main window

`.\scripts\measure.ps1 -Exe <rel5 cook.exe> -Hotkey ctrl+alt+shift+f9
-SeedDb <10-year db> -TimerSeconds 0`, two runs, after you said the PC was
free. 1,176 MB of RAM was free at the start and 1,282 / 1,528 MB after the
runs (step 5: 410–1,046 MB). The CPU was 17% busy just before. Edge and
Spotify processes were still running. Raw output:
`just-let-me-cook-target\rel5\step7-measurements-1.json`, `-2.json` (and
their `.trace.log`).

| | Step 7 | Step 5 |
|---|---|---|
| **Hotkey → switcher on screen**, median (min–max), 10 runs each | **231.2 ms** (202–904); **221.8 ms** (200–247). All 20: **224.0 ms**, all but the first press 200–257 ms | 281.5 / 346.2 / 309.4 ms; 303.1 ms over 30 |
| … the steps, medians of the two runs: spawn / process start / eframe and OpenGL / our first UI pass / paint and swap / compositor | 3.8–4.3 / 12.0–13.2 / 121–133 / **4.4–5.0** / 60–62 / 9–13 ms | 3.4–4.4 / 12.2–14.9 / 145–179 / 4.5–9.2 / 69–103 / 9–14 ms |
| The one slow press | the first of run 1, 904 ms: the first switcher after the PC had sat idle, its OpenGL start slow (SPEC.md 6 allows 1–2 s for the first after boot) | |
| Switcher RAM (2 s after it appears) | **16.3 MB** (16.0–16.6) | 16.3 MB |
| Main window RAM, 10 years of data | **15.9 MB** | 15.9 MB |
| Tray click → main window on screen | **308–340 ms** | 1,023 ms (with 410 MB free) |
| Main window plus switcher, 5 openings | 19.1–24.9 MB (medians 22.5, 23.0) | 19.5–25.4 MB (23.4) |
| Hotkey → switcher while the main window is open | **57.6–68.7 ms** median | 59.1 ms |
| Background RAM after start / after 60 s idle | 2.05 / 2.00 MB; 15.6 and 0 ms CPU, 7 and 4 context switches | 1.99 / 1.95 MB |

Our part of a press (the first UI pass) is about 5 ms, as before. The rest
is starting a process and OpenGL, which were faster today with more memory
free. So step 5's borderline numbers came from the PC's load, as step 5
thought, and the fallback in SPEC.md 11 (a hidden switcher kept started)
isn't needed.

## Follow-up: a stalled window is no longer killed

Found by the first `sync.ps1` run: the tour's screenshot (3 MB written to
the HDD by a debug build) held the main window's UI thread for 1.7 s just as
the hotkey arrived. The window's pipe thread waited 1 s for the UI thread,
then answered "respawn" ("I'm closing, start a new window"). The background
process then waited 3 s for the window to exit and killed it, losing
the main window and up to a second of typing. The same could happen to
anyone on a busy PC: a slow disk, the GPU driver starting, a long frame.

**What changed** (`ipc.rs`, `platform::serve_window_requests`, `ui/mod.rs`,
`background.rs`):
- **The pipe thread answers `Busy`** when the UI thread doesn't take a command within 1 s: the command stays queued and is carried out when the UI thread gets to it. The background process counts that as delivered and moves on (`ipc::Relay`, `ipc::Answer`).
- **A late "can't" is handed back.** If the UI thread then finds it can't do the command (it's closing, or the switcher was asked for the main window), it sends the command back to the background process. The background starts a new window process for it once this one has exited, so the hotkey press or the tray click isn't lost. Commands still queued when the window exits are handed back the same way.
- **The pipe thread answers `Respawn` itself while the window is closing**, under the same lock the UI thread takes for its last look at its inbox, so no command slips in between.
- **Only a window that has stopped is killed.** That means one whose UI thread hasn't taken a command for 10 s (`Hung`, said on the next command), or whose pipe thread doesn't answer at all within 5 s: it gets 3 s, then it's killed. A window that said it's closing, or was told to quit, gets 10 s to save its typing and exit (before: 3 s).

**Checked**:
- Unit tests (`ipc.rs`, `background.rs`): an answer in time is relayed; a busy UI thread gets `Busy`, and its late answer is known as late; a UI thread that takes nothing for the hung time gets `Hung`; a closing window answers `Respawn` without queueing, and its last look at the inbox catches what came before; what each reply means for the background process.
- By hand: `step7\stall.ps1`, using a new tour step `stall <ms>` that holds the UI thread. The table below shows its traces, times from the background's start.

| Case | Before | After (`stall.ps1`) |
|---|---|---|
| **A.** The main window stalls 3 s; the real hotkey comes 0.4 s in | killed about 4 s after the press | `ui_ipc_busy` and `bg_forward_busy` 1.0 s after the press, the background moving on. At the stall's end (+6.8 s) the switcher opened over the main window in the same process. No kill; the window exited normally when its script ended |
| **B.** The switcher on its own stalls 3 s; `cook` (the main window) comes in the middle | answered "respawn" after 1 s; it worked only because the switcher closed itself within the 3 s the background waited. A stall over 4 s would have got it killed | `Busy`. At the stall's end the switcher couldn't become the main window: `ui_answered_late`, `ui_handed_back`, and it exited. The background started the main window 0.2 s later (`bg_spawned`, `ui_start`, `ui_data_loaded`) |
| **C.** The main window stops for 16 s; the hotkey at once and again 11 s later | killed 4 s after the first press | First press: `Busy`. Second press: `ui_ipc_hung`, `bg_ui_stuck`, and 3 s later `bg_ui_killed`; a fresh switcher started (`bg_spawned`) |

The step's other checks were run again with the change, with the same
results as above. `demo.ps1`: the second `cook --demo` handed over, Quit
deleted the folder, and the neighbour's data was unchanged. `sync.ps1`: F10
was forwarded to the main window (`bg_forwarded`) and F9 did nothing; F11
was reported taken; idle 0 gave 0 checks in 150 s; the `Run` value was read
while on, as `"…\debug\cook.exe" --tray`, and gone when off; the theme
switched live. `cargo test`, the three clippy runs and the fmt check pass.
The release `cook.exe` in `rel5` was rebuilt with the change: 5,663,232
bytes, 3.5 KB smaller than the build measured above.

## Deviations from SPEC.md

1. **The hotkey has a rule**: a letter, a digit or Space needs two modifiers; an F key works alone (Decision 3). SPEC.md 4.9 just says "Hotkey".
2. **The demo's folder is `cook-demo` next to `cook.exe`**, not the temp folder (Decision 7). The demo has no hotkey, no backups and no start with Windows (Decision 8). SPEC.md 4.14 says "a temporary data folder".
3. **The icon's source is code**, not an SVG (Decision 12; SPEC.md 7.2).
4. **The first-launch message changes when the hotkey is taken** (Decision 13; SPEC.md 4.11 has one message).
5. **`cook --tray`** is in `cook --help` (Decision 15; SPEC.md 4.13's table doesn't have it).
6. **Settings is at the bottom of the sidebar** (Decision 1; SPEC.md 4.4's sketch doesn't show it).

## Decisions

As before: any you don't answer counts as accepted. 1–15 are the plan's, built as recommended; 16–18 came up while building, 19 with the follow-up.

1. **Settings is a row at the bottom of the sidebar**, without a shortcut. Built as recommended.
2. **The hotkey is recorded, not typed.** Built as recommended. A combination another program owns never reaches the window, and the hint says so; the Win key can't be recorded.
3. **A letter, digit or Space needs two modifiers; an F key works alone.** Built as recommended. `Win+K` (step 2's tests allowed it) now needs a second modifier.
4. **Every setting applies as soon as it changes.** Built as recommended.
5. **Theme changes apply live.** Built as recommended.
6. **The background process keeps the `Run` value in line with the setting**, with its own path, removing only its own. Built as recommended.
7. **The demo's folder is `cook-demo` next to `cook.exe`**, `%TEMP%` only if that can't be made. Built as recommended.
8. **Demo mode has no hotkey, no backups and no start with Windows**; title, tooltip and Quit say "demo". Built as recommended.
9. **The demo's data is made fresh at each start** from a fixed pattern relative to today. Built as recommended.
10. **Back up now writes today's daily backup**, on a thread. Built as recommended.
11. **The exe's icon is the pan in the palette's orange.** Built as recommended.
12. **The icon's source is code**; the build embeds it without a resource compiler. Built as recommended.
13. **When the hotkey is taken, the first-launch message points to Settings.** Built as recommended.
14. **The tray balloon about a taken hotkey shows only when no window is open.** Built as recommended.
15. **`cook --help` lists `cook --tray`.** Built as recommended.
16. **The demo's tray icon is the same pan**; only the tooltip ("Demo · …") and the menu ("Quit demo") tell it apart. Recommended: as built. Two pans in the tray are rare (the demo is for screenshots and trying things), and a marked icon would show in the README's screenshots.
17. **The first launch keeps the empty Day view under the message** ("Nothing tracked on this day."). Recommended: as built; it's what "empty" looks like, and the Week view and Settings are a click away. The alternative is showing only the message until there's a project.
18. **A test instance's start-with-Windows value starts the exe without its `COOK_DATA_DIR`**, so one left on would start the real data folder at sign-in. The scripts always delete it. Recommended: as built; test instances are for development only, and the value's name keeps it apart from the real one.
19. **The window's pipe thread answers `Busy` after 1 s, and a window counts as stopped after 10 s untaken** (the follow-up). Recommended: a stall of a few seconds happens on this PC (a debug build's screenshot, the GPU driver's first start); 10 s is well past those and still short enough to be fixed by the next hotkey press. A window that's closing gets 10 s to save and exit.

## Other findings

- **Ctrl+Alt+Space is taken on this PC**, as step 5 found: the first launch showed the "used by another program" message, and Settings is where it's fixed now.
- **On keyboards with AltGr (the Croatian layout, among others), AltGr is Ctrl+Alt**: a hotkey of Ctrl+Alt plus a letter that AltGr turns into a character catches that character too. On the Croatian layout that's AltGr+V (`@`), AltGr+Q (`\`), AltGr+W (`|`), AltGr+F/G (`[` `]`), AltGr+B/N (`{` `}`) and others. Adding Shift (Ctrl+Alt+Shift+K) or using an F key avoids it.
- **A window process could be killed when its UI thread stalled for over a second** while a request came in: found by the first `sync.ps1` run, fixed in the follow-up.
- **PowerShell drops a bare `--`** when calling a script, and reads `0x811c9dc5` as a negative number: noted in the drivers (`common.ps1`).

## Open issues

1. **Hotkey latency is met again** (224 ms median over 20 presses) with 1.2–1.5 GB free; step 5's 303 ms came from a loaded PC. Not an issue any more, but it depends on free memory: worth one more look in step 9's release measurements.
2. **Fixed: a stalled window process was killed** (step 5's code). See the follow-up. What's left: a hung UI thread is found only on the next command, after 10 s untaken, so the first hotkey press to a hung window shows nothing.
3. **One `core` test fails on this PC's HDD**, as in steps 2–5: `shared_file::concurrent_writers_wait_for_each_other_and_keep_the_rules` ("database is locked"). The runs here used `-- --skip concurrent_writers`.
4. **The icon resource is linked by GNU ld only.** The object is the format resource compilers produce (`.rsrc`, `ADDR32NB` relocations), which MSVC's linker also takes, but no MSVC linker is installed here to try it. Step 9's CI will show; the fallback is `rc.exe`.
5. **The Win key can't be recorded** (egui doesn't report it); such hotkeys are mostly Windows' own.
6. **Carried over**: from step 5, a person using the switcher and the popup, and the click-outside rule; from steps 3–4, scrolling while dragging near an edge, short entries hard to grab, mixed-DPI placement.

## SPEC.md changes (proposed, not made)

For your OK, besides step 5's still waiting:
- 4.9, after the list: "The hotkey is set by pressing it: a letter, a digit or Space with two or more of Ctrl, Alt, Shift and Win, or an F key alone. A combination another program uses is said there. Each setting applies as soon as it's changed. Settings opens from the bottom of the sidebar." (Decisions 1–4)
- 4.11: "…anywhere". If another program has that hotkey, the message says so and links to Settings." (Decision 13)
- 4.13: a row "`cook --tray` | Starts in the tray only, as at sign-in" (Decision 15).
- 4.14: "`cook --demo` runs a separate instance on a `cook-demo` folder next to `cook.exe`. … It has no global hotkey (`Ctrl+K` opens the switcher in its window), makes no backups and doesn't start with Windows. Everything is deleted when you quit." (Decisions 7–9)
- 7.2: "`assets/`: the icon, generated from the code that draws it (`.ico`, `.png`)." (Decision 12)
- 7.4, Start with OS, Windows: "`HKCU\…\Run` value `JustLetMeCook`, kept in line with the setting by the background process" (Decision 6).
- The status line at the top: steps 0–5 and 7 are built.

## Using it daily

Everything on F:, nothing in `%APPDATA%` on C: (SPEC.md 7.3's portable
mode). Start with Windows is a registry value under `HKCU\…\Run`, not a
file.

1. **A folder for Cook** with the step 7 build and an empty `cook-data` folder next to it (Cook uses that folder because it exists, and never creates it itself):

   ```powershell
   New-Item -ItemType Directory -Force F:\Apps\JustLetMeCook\cook-data
   Copy-Item F:\Desktop\Programiranje\just-let-me-cook-target\rel5\release\cook.exe F:\Apps\JustLetMeCook\
   ```

2. **Start it** by double-clicking `F:\Apps\JustLetMeCook\cook.exe` (not from a shell that has `COOK_DATA_DIR` set: that makes a test instance). The pan appears in the tray and the main window opens. Since Ctrl+Alt+Space is taken on this PC, it says so: click **Settings** in that message (or at the bottom of the sidebar).
3. **In Settings**: Hotkey → **Change**, then press a free combination, for example `Ctrl+Alt+Shift+K` (with Shift, so it doesn't swallow an AltGr character). If it says "used by another program", pick another. Then tick **Start with Windows**: from your next sign-in Cook starts in the tray by itself. The other settings (idle time, day start, theme, week start, clock) take effect as you change them.
4. **Each day**: the hotkey, a few letters, `Enter`. Closing the window keeps the timer running; **Quit** is in the tray icon's right-click menu. Backups go to `cook-data\backups` once a day (the newest 14 are kept); Settings has **Back up now** and **Open data folder**.
5. **To look around without touching your data**: `F:\Apps\JustLetMeCook\cook.exe --demo` opens a demo with six weeks of made-up work (in `cook-demo` next to `cook.exe`). Tray → **Quit demo** deletes it.

The step 4 instance you've been trying (`just-let-me-cook-target\release\cook.exe` on `step4\try`) is a separate test instance; quit it from its tray menu when you switch. To stop starting with Windows, untick it in Settings (Task Manager's Startup tab can also turn it off).

## Reproducing

```powershell
. .\scripts\env-gnu.ps1
$env:TEMP = 'F:\Desktop\Programiranje\just-let-me-cook-target\tmp'; $env:TMP = $env:TEMP
cargo test -- --skip concurrent_writers; cargo clippy --all-targets; cargo clippy --all-targets --features tour -p cook; cargo clippy --release -p cook
cargo +stable-x86_64-pc-windows-msvc fmt --all --check     # after Remove-Item Env:RUSTUP_TOOLCHAIN
cargo build -p cook --bins --examples
cargo run -p cook --example icon     # assets\cook.ico, assets\cook.png
```

Release builds go to `rel5`, as in step 5 (the step 4 `release\cook.exe` may be running):

```powershell
. .\scripts\env-gnu.ps1 -TargetDir F:\Desktop\Programiranje\just-let-me-cook-target\rel5
cargo build --release -p cook --features tour     # copied to rel5\cook-tour.exe, for ram.ps1
cargo build --release -p cook
```

The checks are PowerShell scripts in `just-let-me-cook-target\step7\`
(debug build except `ram.ps1`), each on scratch data folders under
`step7\data`: `screens.ps1 -Theme dark|light`, `clicks.ps1`, `sync.ps1`
(starts two background processes, presses Ctrl+Alt+Shift+F9/F10 with
SendInput, takes about 5 minutes), `autostart.ps1` and
`autostart-live.ps1` (write and delete only the test instance's own `Run`
value), `demo.ps1`, `ram.ps1` and `bg-ram.ps1` (release), and `stall.ps1`
(the follow-up: three background processes in turn, presses
Ctrl+Alt+Shift+F9 with SendInput, about 2 minutes). The PNGs are
recompressed at the end of each.
