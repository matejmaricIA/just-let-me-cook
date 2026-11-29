# Step 3 results: the window process

Built on 2026-11-26. This is step 3 from SPEC.md section 10: the main
window, the sidebar, projects, tasks, notes and the Day view, on real data
through `cook-core`. It replaces step 0's dummy main window. The week
calendar is step 4, the real switcher and idle popup are step 5 (both are
still step 0's and step 2's placeholders, unchanged), stats are step 6.

## Verdict

| | Measured | Verdict |
|---|---|---|
| RAM with the window open ≤ 40 MB | **16.0 MB** for the main window on 10 years of data (17.1 MB after 10 s of the clock ticking); **at most 29.1 MB** on any screen (the Log scrolled through several pages); **21.7 MB** median with the switcher open over it | **Met** |
| Hotkey to switcher ≤ 300 ms median | **212 ms median**, 203–250 ms (10 runs, warm file cache); step 0 had 256 ms | **Met** |
| `cook.exe` ≤ 10 MB | **5.14 MB** (5,392,896 bytes), 97 KB *smaller* than step 2: the UI code added ~260 KB and the embedded font (353 KB) went | **Met** |
| Screens with 10 years of data, queries under 10 ms | **Medians 0.4–4.2 ms**: sidebar 0.4, Day view 1.2, project page 4.2, Log page 0.3 ms. The project page's first, cold read was 9.9 ms | **Met** |
| Tests | `cook` **40 pass** (19 new; 1 more is the ignored perf test, run separately in release); `core` **82 of 83 pass**, with the known HDD test skipped (see Open issues). `cargo clippy --all-targets` is clean (also with `--features tour`), and `cargo fmt --all --check` passes | **Met, except that one known test** |

## What was built

All in `crates/cook/src/ui/`, except where noted.

### The main window (`main_window.rs`)
- The sidebar, and the Day view, a project's page, or a placeholder for Week (step 4) and Stats (step 6).
- **It opens on today's Day view.** The window remembers its position, size and maximized state in `app_state.main_window`, saved when it closes. A saved position whose title bar would be on no monitor is ignored.
- **Data flow.** It keeps a read copy of what's on screen and draws from it. What the user does becomes an `Action`; after drawing, the actions go through `core` in one go, the window re-reads, and a small thread sends `changed` to the background process, so the UI never waits on the pipe. On `changed` from the background process it re-reads. Typing that waits to be saved always goes first, so a re-read never loses it.
- **Repaints.** Only on input, plus what the clock needs (SPEC.md 7.1): once a second while a timer runs, once a minute while the timer shows "idle since", and once when a typed note or a message is due. Totals that include the running timer are read once and grown with the clock between reads, so the per-second repaint doesn't touch the database.
- **Shortcuts (SPEC.md 4.12)** so far: `Ctrl+K` (opens step 0's dummy switcher over the window, like the hotkey), `Ctrl+1/2/3`, `←`/`→` and `T` in the Day view, `Ctrl+N` (new project, or on the Tasks tab a new task), `Esc` (closes menus, dialogs and edits). Single keys do nothing while a text field has the keyboard. `Ctrl+Z` and `Delete` come with the entry editing in step 4.
- **Messages.** A refused write shows `core`'s message ("That project is archived. Unarchive it first.") in a bar for 6 seconds. So does a timer that was thrown away for being under a minute, since it vanishes otherwise.
- **The first-launch line** from SPEC.md 4.11 shows above the Day view while there are no projects, with the hotkey from the settings (or "+ New project" when the hotkey is taken). Step 7 finishes the first launch.

### Sidebar (`sidebar.rs`, SPEC.md 4.4)
- **The running timer**: the project (click opens its page), the task, the clock as `00:47:06`, a stop button, and the timer's note, which saves a second after typing stops, on Enter, or when the field loses the keyboard. While `app_state.idle_question` holds a question for the running entry, the clock reads "idle since 14:05" (`idle::idle_since`) instead.
- **With no timer**: "No timer running" and **Resume Webapp › Fix login**, the last entry's project, task and note (the same as `cook toggle`, now shared in `src/timer.rs`).
- Day, Week and Stats, with their `Ctrl+` keys shown on hover.
- **The projects**, in the user's order, with their hours this week (blank under a minute; the running project's in the accent color). Click opens the page; **drag to reorder**, with a line where it will land; right-click for Start timer and Archive.
- **+ New project**: a name field in place; Enter creates the project and opens its page.
- **Archived (n)**, collapsed. It opens by itself while an archived project's page is shown. Right-click an archived project for Unarchive and Delete….

### Project page (`project_page.rs`, SPEC.md 4.7)
- **Header**: the color dot (click for the 12 colors), the name (double-click to rename), "5h 39m week · 20h 47m all", **Start** (a timer on the project, no task) or **Stop** when it runs on the project, and a **⋯ menu**: Rename, Color, Archive, or for an archived project Unarchive and Delete….
- An archived project's page says so, with Unarchive and Delete… buttons. **Deleting** asks first, with `core`'s summary: "This permanently deletes 47 entries (31h) and 12 tasks."
- **Tabs**: Notes, Tasks, Log. The page opens on Tasks, and keeps the tab while the window is open.
- **Tasks**: an "Add a task" field with an optional estimate field (`90m`, `1h30m`, `1.5h`, `1,5h`, `2`; `cook_core::parse_duration`). Each open task has a drag handle, a checkbox (done), the title (double-click to rename), `spent / estimate` (click to type the estimate; empty clears it; over the estimate it turns amber), ▶ to start a timer on it or ■ while it runs, and a ⋯ menu: Rename, Set estimate, Delete…. Deleting a task asks first and says its entries stay. **Done (n)** collapses the done tasks, with when each was finished and how long it took; unticking reopens one.
- **Notes**: the Markdown page as plain text, with headings in the semibold face, list markers and `[ ]` in the accent color, and ticked items struck through (`markdown.rs`). It saves about a second after typing stops, when another page opens, and when the window closes.
- **Log**: the project's entries, newest first, under a heading per day with that day's total. Only the visible lines are laid out, and older entries load 200 at a time as you scroll.

### Day view (`day_view.rs`, SPEC.md 4.5)
- ‹ › and the date ("Tuesday, 24 November", with the year when it isn't this one), **Today** when it isn't today, and the day total.
- **A timeline strip** for the logical day ("day starts at", 23 or 25 hours on DST days), with a tick every three hours, entries in their project colors (hover for details), and a "now" line on today.
- **Entries**: time range, color, project › task, note, duration. An entry across the day boundary shows the part inside the day; hovering shows the whole entry. The running entry reads "09:00 – now" and grows.
- **Projects**: each project's time with a bar and share of the day; click opens the project.
- **Finished**: the tasks marked done that day.
- **Not yet**: clicking an entry to edit it. SPEC.md 4.5 says it uses the Week view's popup, which comes with step 4's editing and undo (Decision 5).

### Fonts, theme and the palette
- **The UI font is the system's Segoe UI** (regular and semibold), memory-mapped from `%SystemRoot%\Fonts`, instead of embedding Ubuntu Light. See Decision 1.
- **The 2048 px font-atlas cap is permanent** (`style::MAX_TEXTURE_SIDE`), and applies to every window through an egui plugin. eframe's `raw_input_hook`, which step 0's `COOK_MAX_TEXTURE` lever used, only sees the main window's input. With the switcher or idle popup open over the main window, the two windows then reported different limits, and egui rebuilds its whole font atlas whenever the limit changes: every frame, with garbled text (found by this step's screenshots; see Other findings).
- **The theme** setting (dark, light, system) is applied; Settings comes in step 7. Both themes were looked at.
- **The 12 project colors are final** (`src/palette.rs`). See Decision 2.

### Other changes
- `src/timer.rs`: Resume, shared by `cook toggle` and the sidebar.
- `src/platform/windows.rs`: `map_file` (read-only memory mapping) and `title_bar_visible` (for the saved window position).
- `src/background.rs`: uses `timer::resume`; a `bg_refresh` trace mark when it re-reads after "changed".
- Trace marks in the window process: `ui_data_loaded`, `ui_reloaded` (after "changed"), `ui_frame` and `ui_frame_ui` (each frame), and `tour_*`.
- `ui/perf_tests.rs`: the screen timings below, an ignored test that needs `COOK_PERF_DB`.
- A `tour` cargo feature (off by default) puts the developer tour into a release build, for measuring memory per screen.
- `epaint_default_fonts` is no longer a dependency, and the step 0 dummy main window and `COOK_MAX_TEXTURE` are gone.
- `examples/dbtool.rs`: `seed-week` (two weeks of made-up work with tasks, estimates, done tasks, Markdown notes, an entry across midnight and a running timer), `set theme`, `idle <minutes>` (an idle question for the running entry), `projects`, and `main_window` in `state`.

## How it was checked

**Unit tests** for everything outside egui (`ui/data.rs`, `ui/markdown.rs`, `timer.rs`, `palette.rs`), on in-memory databases with a frozen clock in a fixed CET zone:
- the sidebar's week totals, with an entry across Sunday night and the running timer growing them
- "idle since" only for a question about the running entry
- Resume only for an active project, and with a deleted task's link gone
- the Day view: an entry across midnight split between two days, a "day starts at" of 04:00, totals per project, tasks finished
- the project header and a task's `spent / estimate` with the running timer on the task
- the Log grouped by start day, and read in pages that survive a re-read
- every action through `core`, including the refusals (empty name, archived project, deleting an active project) and the "under a minute" discard
- task and project reordering, done tasks keeping positions after the open ones
- autosave timing (typing again pushes the save back; a re-read never clobbers unsaved typing)
- the delete and estimate texts, the date and clock formats, the saved window position
- Markdown marks: headings, `-`/`*`/`+`/`1.`/`1)` lists, `[ ]`/`[x]`, and things that look similar but aren't
- the palette: dark text has at least 4.5:1 contrast on every color, every color has 4.5:1 against the dark panel, and none is grey
- the memory mapping and the monitor check

**By hand, without screen capture.** The user declined screen access in step 2, so the window checked itself: a developer tour (`ui/tour.rs`, in debug builds only, or with the `tour` feature) saves PNGs from the window's own framebuffer through egui's screenshot command, so nothing else on the screen is captured. All runs used `COOK_DATA_DIR` folders on F: seeded with `dbtool seed-week`.

| Run | What it did | Result |
|---|---|---|
| `COOK_TOUR` (screens) | Day view today and two days back, Tasks, Notes, Log, another project, the delete confirmation, the Day view with the switcher open over it | All as described above, in the dark and the light theme |
| `COOK_TOUR_CLICKS` (input) | Real egui pointer and key events: + New project, type "Garden", Enter; type a task and the estimate `1,5h`, Enter; ▶ on it; recolor from the header dot; type notes; `Ctrl+1`, `←`, `T`; drag Garden to the top; right-click → Archive; open Archived, right-click → Delete…, Enter | The database afterwards (`dbtool projects`): the task had the estimate 1h 30m, the notes `# Plan\n- [ ] bulbs`, Garden sort order 0 and the new color, then archived with its sub-minute timer thrown away ("…so it wasn't kept"), then deleted. Webapp's timer, stopped by ▶, was kept. Resume offered Webapp › Fix login |
| `COOK_TOUR_SYNC` with the background process | `cook` started the background and the main window; the script ran `cook toggle` twice; the tour clicked the sidebar's stop button | The trace has `bg_refresh` → `ui_reloaded` for both toggles (the sidebar showed "No timer running", then the timer again), and `bg_refresh` after the window's stop: "changed" works both ways |
| `COOK_TOUR_RAM` (release, `tour` feature) | The screens without screenshots, on the 10-year database | See Measurements |
| Frames and CPU | `COOK_TRACE` marks every frame (`ui_frame`) and, in developer builds, who asked for it (egui's repaint causes); CPU from the process's processor time | Found the three-frames-a-second clock (see Other findings); now one frame a second |
| Idle question | `dbtool idle 12`, then the main window | The clock read "idle since 00:57" in amber, with step 2's placeholder popup over the window |
| Window position | Each run's close | `app_state.main_window = "410 180 1100 720 0"`, used by the next run |

These checks found two bugs, both fixed and checked again: the font atlas rebuilt every frame while a second window was open (garbled text, seen in the idle-popup screenshot), and the clock's three frames a second.

Not checked by hand:
- **A person using it.** Everything above was clicked by the script at fixed positions, or looked at in screenshots. Hover states, the feel of dragging, and focus after Alt+Tab are worth a few minutes of real use.
- **High-DPI and multi-monitor**: this PC has one 1920×1080 screen at 100%.
- **A day with a DST change** in the Day view: covered by `core`'s tests, not looked at.

## Measurements

On the step 0 machine (i5-8250U, Intel UHD 620, Windows 10 22H2, 7.9 GB with 2.0 GB available at the start, Claude, Edge and others running), release build, data folders on F: (a spinning disk). RAM is the private working set, as in steps 0 and 2. Raw output: `just-let-me-cook-target\release\step3-measurements.json` (and its `.trace.log`).

### `scripts/measure.ps1`

`.\scripts\measure.ps1 -Hotkey ctrl+alt+shift+f9 -SeedDb <10-year db> -TimerSeconds 0 -IdleSeconds 30`. The 10-year database is step 1's realistic one (14,565 entries, 7.5 MB, a running timer); the main window opens on today's Day view.

| | Step 3 | Step 0 (dummy windows) |
|---|---|---|
| `cook.exe` | 5.14 MB | 4.03 MB (step 2: 5.24 MB) |
| Background RAM after start / after 30 s idle | 2.04 / 2.04 MB, 0 ms CPU, 0 context switches | 1.17 MB (step 2: 2.0 MB with this database) |
| **Hotkey → switcher on screen**, median (min–max), 10 runs | **212 ms** (203–250) | 256 ms |
| … the steps: spawn / process start / eframe and OpenGL / our first UI pass / paint and swap / compositor | 4 / 11 / 124 / 4 / 57 / 13 ms | 4 / 18 / 136 / 5 / 67 / 13 ms |
| Switcher RAM | 13.9 MB (commit 27.7) | 18.9 MB; 15.4 MB with the atlas cap |
| **Main window RAM**, 10 years of data | **16.0 MB** 4 s after opening (commit 29.3 MB); 17.1 MB after 10 s with the clock ticking | 20.4 MB; 15.0 MB with the cap |
| Tray click → main window on screen | 322 ms, of which reading the sidebar and the Day view took 3.7 ms (plus opening the file, 2.7 ms in step 1) | |
| Main window plus switcher, 5 openings | 19.0, 20.0, 22.2, 23.0, 23.9 MB (median 21.7); commit 30.5–32.6 MB | 23.3 → 25.9 MB; 25.9 → 32.9 with the cap |
| Hotkey → switcher while the main window is open | 67 ms median (54–99) | 66 ms |
| Main window, 10 s with a running timer | 78 ms CPU (0.78% of one core) | |
| Closing the main window → process gone | 230 ms | 164 ms |
| Second `cook`; Quit | handed over and exited; Quit in 160 ms, no process left | same |

The hotkey latency is better than step 0's, mostly from the font-atlas cap (as step 0 predicted) and less to lay out in the switcher's first frame.

### RAM on each screen

With the `tour` feature (`COOK_TOUR_RAM`: the same screens without screenshots, 1.5 s on each, with `COOK_TRACE` recording the private working set) on the 10-year database. The tour repaints every frame, so this is on the high side of normal use.

| Screen | Private working set |
|---|---|
| First frame (Day view) | 15.4 MB |
| Day view, after 1.5 s | 20.8 MB |
| Day view, two days back | 24.2 MB |
| Project page: Tasks | 28.7 MB |
| Notes | 28.4 MB |
| Log, first page | 28.7 MB |
| Log, scrolled through several pages | **29.1 MB** |
| Back on the Day view | 28.0 MB |
| With the switcher open over it | 28.3 MB, 27.1 MB 5 s later |

The growth after the first frame is mostly the GPU driver warming up as frames are drawn; our data is small (the Log keeps its loaded entries, ~200 per page).

### CPU of the main window

Over 20 s each, no input, final build:

| | CPU |
|---|---|
| No timer (no repaints) | 0.39% of one core |
| Timer running (one frame a second) | 0.63% |
| Timer running, before the repaint fix (three frames a second) | 2.3% |

The no-timer CPU is Intel's driver thread (step 0's ~90 wake-ups a second while any GL window is open). It varied between 0.16% and 0.63% across runs, so the clock's own cost is about 0.1–0.3%.

### Screen queries, 10 years of data

`ui/perf_tests.rs` times what each screen of the window reads, through the same functions the window uses, on a copy of the 10-year database: 101 runs each (21 for the Log pages), in release. 53 projects; the biggest, used for the project page and the Log, has 5,969 entries. Opening the copy took 9.8 ms (the first open after copying the file on the HDD).

| Screen | First run | Median | Max |
|---|---:|---:|---:|
| Sidebar (settings, projects, week totals, running timer, idle question, Resume) | 2.67 ms | **0.40 ms** | 2.67 ms |
| Day view, today (entries and tasks finished) | 3.33 ms | **1.18 ms** | 3.33 ms |
| Day view, 8 years back | 3.48 ms | **1.43 ms** | 3.85 ms |
| Project page: header totals and all tasks with their time | 9.90 ms | **4.17 ms** | 10.32 ms |
| Project page: notes | 0.07 ms | 0.01 ms | 0.07 ms |
| Log: first page (200 entries, grouped by day) | 0.77 ms | **0.34 ms** | 0.77 ms |
| Log: each further page | 0.77 ms | 0.58 ms | 0.77 ms |
| Log: grouping all 5,969 entries into rows | 1.06 ms | 1.04 ms | 1.08 ms |
| Day view totals, on each repaint (no database) | 0.00 ms | 0.00 ms | 0.00 ms |

Every screen's median is under 5 ms. The slowest is the biggest project's page, as in step 1 (4.2 ms there too): its all-time total and its tasks' time read every entry of the project. Its first run and one later one touched 10 ms, both from the disk cache (the file had just been copied on the HDD); the window shows a project page once per click, not per frame.

## Deviations from SPEC.md

1. **The UI font is the system's Segoe UI, memory-mapped, not an embedded font** (7.5). Decision 1.
2. **Clicking an entry in the Day view does nothing yet** (4.5): its edit popup is step 4's. Decision 5.
3. **Week and Stats are placeholders** until steps 4 and 6, as planned.
4. **The first-launch message** (4.11) shows as a hint above the Day view while there are no projects; step 7 does the first launch properly.
5. **The window's position** is in `app_state.main_window` (7.3 mentions window position there already; the key name is new).

## Decisions to confirm

As before: any you don't answer counts as accepted.

1. **The UI font.** Recommended: the system font, as built. Segoe UI is memory-mapped from Windows' Fonts folder, so it adds nothing to `cook.exe` (353 KB less than embedding Ubuntu Light) and no private memory, and it's hinted for screens, so text at 14 px is crisp; Ubuntu Light was thin and faint at that size. egui 0.35 hints with it. On Ubuntu (step 8) the same code would map the Ubuntu font from `/usr/share/fonts`. Alternatives: embed a font with an open license (Inter or Noto Sans, roughly +300 to 600 KB; needs a download), or keep Ubuntu Light. If accepted, SPEC.md 7.5 would read: "The interface uses the system's UI font (Segoe UI on Windows, Ubuntu on Ubuntu), memory-mapped from the OS, instead of egui's default font set, to keep the size under control."
2. **The 12 colors**, in the order new projects get them: blue `#6a95ec`, orange `#f0923a`, green `#5cb85f`, red `#e8605c`, violet `#9d82e8`, yellow `#e8c547`, teal `#45b5a0`, pink `#f08cb0`, brown `#b4865f`, cyan `#4ab8dc`, lime `#a8cc52`, magenta `#cf6fd0`. The placeholder set had a grey (which looked like the tray's "no timer"), and two blues and two greens. Recommended: as built.
3. **The main window opens on today's Day view, and a project page on its Tasks tab**; the tab is kept while the window is open. Recommended: as built. The alternative is remembering the last view across openings in `app_state`.
4. **Resume in the sidebar** while no timer runs, like the switcher's first item (SPEC.md 4.2). Recommended: keep it; it's the one-click way back from the main window.
5. **Day view entries become clickable in step 4**, with the Week view's edit popup and undo, rather than a separate popup now without undo. Recommended: as planned.
6. **Starting timers from the main window**: ▶ on a task, Start in the project header (no task), Start timer in a project's right-click menu, and Resume. Stopping: the sidebar's ■, a running task's ■, or Stop in the header. Recommended: as built.
7. **Deleting a task asks first** ("Its time entries stay in the project, without the task."). SPEC.md doesn't say; a deleted task can't be undone. Recommended: as built.
8. **Deleting a project**: from the Archived list's right-click menu and from an archived project's page (its ⋯ menu and its banner). SPEC.md 3 says "only possible from the Archived list" and 4.7 puts Delete in the header menu; both hold, since it's offered only for archived projects. Recommended: as built, and reword 3 to "only possible once a project is archived".
9. **Renaming** is a double-click on the name (project header, task title) or Rename in the ⋯ menu, edited in place: Enter or clicking away saves, Esc cancels. Recommended: as built.
10. **The Log's day totals** are the time of the entries listed under the day each started, so an evening entry that runs past midnight counts fully on the day it started. The Day view splits it at the boundary (SPEC.md 3). Recommended: as built; the Log is a diary of entries, and splitting would make its totals disagree with the lines under them.
11. **The sidebar leaves a project's hours blank** below one minute this week instead of "0m". Recommended: as built.
12. **The developer tour** stays (debug builds only, plus a `tour` cargo feature for measuring a release build), next to `COOK_TRACE`, `COOK_DATA_DIR` and `dbtool`. Recommended: keep; step 4's calendar and step 5's switcher can be checked the same way.

## Other findings

- **The font atlas was rebuilt every frame with two windows open** (fixed, see Fonts). This went back to step 0's `COOK_MAX_TEXTURE` lever, which only reached the main window. It likely explains part of step 0's growth from 25.9 to 32.9 MB "with the font-atlas cap" over five switcher openings. Now five openings measured 19.0, 20.0, 22.2, 23.0 and 23.9 MB, with private commit level at 30.5–32.6 MB; whether the working set settles is for step 5's soak test (SPEC.md 11).
- **The clock's repaint ran three frames a second** (fixed). egui starts a delayed frame one predicted frame time (~17 ms) early, so the frame asked for "just after the second turns" came just before it, still showed the old second, and asked again. The window with a running timer used 2.2% of one core; now it's one frame a second and 0.78% (measured over 10 s by `measure.ps1`; the same window without a timer uses 0.2–0.6%, nearly all of it the GPU driver). Our own UI code takes about 0.5 ms of a frame (`ui_frame` trace marks).
- **vsync and the driver's idle wake-ups.** With vsync off (`COOK_VSYNC=0`), the window process with no timer used 0.08% of one core instead of 0.3–0.6%: the ~90 wake-ups a second step 0 saw in Intel's driver thread go away. But vsync also caps the frame rate while the mouse moves over the window (each move repaints), so it stays on. A possible later lever: vsync off plus a frame-rate cap of our own.
- **Segoe UI covers Latin, Greek and Cyrillic, but not CJK or emoji**: such characters in names and notes show as boxes. Other system fonts could be added as fallbacks, memory-mapped the same way.

## Open issues

1. **One `core` test fails on this PC's HDD**, as in step 2: `shared_file::concurrent_writers_wait_for_each_other_and_keep_the_rules` ("database is locked"). The runs here used `cargo test -- --skip concurrent_writers`.
2. **Dragging a project or task doesn't scroll the list** when it's taller than the window.
3. **Mixed-DPI setups**: the saved window position is in points and checked against the monitors with the system DPI, so on two monitors with different scales it can land slightly off. It's never restored off-screen.
4. **Undo covers entries only** (SPEC.md 4.6). Renaming, recoloring, reordering and task changes have none; deleting asks first.

## SPEC.md changes

Made on 2026-11-27 with the user's OK:
- 7.5: the font sentence from Decision 1.
- 3 (Projects, Deleting): "only possible once the project is archived, from the Archived list or its page" (Decision 8).
- 7.3: `main_window` in the `app_state` comment, next to step 2's `idle_question` and `hotkey_unavailable`.
- 10: step 3 is built (the status line at the top, updated with step 4's).

## Reproducing

```powershell
. .\scripts\env-gnu.ps1
$env:TEMP = 'F:\Desktop\Programiranje\just-let-me-cook-target\tmp'; $env:TMP = $env:TEMP
cargo test -- --skip concurrent_writers; cargo clippy --all-targets
cargo +stable-x86_64-pc-windows-msvc fmt --all --check     # after Remove-Item Env:RUSTUP_TOOLCHAIN
cargo build --release
$t = $env:CARGO_TARGET_DIR
.\scripts\measure.ps1 -Hotkey ctrl+alt+shift+f9 -SeedDb "$t\step2\cook-10y.db" -TimerSeconds 0 -OutFile "$t\release\step3-measurements.json"
$env:COOK_PERF_DB = "$t\step2\cook-10y.db"
cargo test --release -p cook screens_with_ten_years -- --ignored --nocapture
```

Looking at the screens, on a scratch data folder:

```powershell
cargo build -p cook --example dbtool; cargo build -p cook
$env:COOK_DATA_DIR = "$t\step3\look"; & "$t\debug\examples\dbtool.exe" seed-week
$env:COOK_TOUR = "$t\step3\shots"; & "$t\debug\cook.exe" --ui main     # or COOK_TOUR_CLICKS, COOK_TOUR_SYNC, COOK_TOUR_RAM
```

The PNGs use stored (uncompressed) deflate, about 3 MB each. The click script's positions assume a 1100×720 window at 100% scale and `seed-week`'s data.

Memory on each screen, in a release build with the tour:

```powershell
cargo build --release -p cook --features tour        # then rebuild without it before measuring the real exe
$env:COOK_DATA_DIR = "$t\step3\screens-data"          # with a copy of the 10-year cook.db in it
$env:COOK_TRACE = "$t\step3\screens-trace.log"; $env:COOK_TOUR_RAM = "$t\step3\screens"
& "$t\release\cook.exe" --ui main                     # the tour_* lines in the trace carry the private working set
```
