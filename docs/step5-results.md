# Step 5 results: the quick switcher and the idle popup

Built on 2026-11-27. This is step 5 from SPEC.md section 10: the real quick
switcher (SPEC.md 4.2) in place of step 0's dummy, and the idle popup
(SPEC.md 4.3) in place of step 2's placeholder, each on its own and over the
main window. The plan was `docs/step5-plan.md`; its eight decisions are built
as recommended, and six more came up while building (see Decisions). With
this step Cook tracks time end to end on Windows; see "Using it daily".

## Verdict

| | Measured | Verdict |
|---|---|---|
| RAM with the window open ≤ 40 MB | **15.9 MB** for the main window on 10 years of data; **at most 31.1 MB** on any screen (the switcher open over the main window, tour); the switcher on its own **16.3 MB**, the idle popup on its own **13.4 MB** | **Met** |
| The soak test (SPEC.md 11): ≤ 40 MB and levelling off | **50 openings with real input** (hotkey and `Ctrl+K` taking turns): 24.3–25.4 MB, the first ten 24.9 MB median, the last ten 25.2 MB. **50 tour openings**: 24.1 MB first, 26.7 MB highest (opening 7), flat at 25–26 MB after | **Met**, no fallback needed |
| Hotkey to switcher ≤ 300 ms median | **281.5 ms**, **346.2 ms** and **309.4 ms** medians in three runs of 10; **303.1 ms** over all 30 presses, half of them at or under 296 ms. Step 4 had 245–260 ms on the same path. Our part of each press is 5.5 ms (the first UI pass); the first frame waited 0.1 ms at most for the data read on its thread. The slow presses lost their time starting the process and in the GPU driver, with 410–1,046 MB of RAM free (step 4: 1.2–1.5 GB) and the PC 19% busy with other programs | **Borderline**: met in one run, over in two, from the PC's load rather than the code (see Measurements). A re-measure on a quieter PC is worth doing before anything else |
| `cook.exe` ≤ 10 MB | **5.28 MB** (5,535,232 bytes), 29.7 KB more than step 4 | **Met** |
| Screens with 10 years of data, queries under 10 ms | The switcher's whole read **4.75 ms** median (8.2 ms first run); its list per keystroke 0.01 ms; every screen's median under 8 ms | **Met** |
| No repaints while nothing runs | The switcher on its own: **one frame a second** while a timer runs (its clock), **none** without one; the idle popup: **none** | **Met** |
| Tests | `cook` **78 pass** (8 new; 1 more is the ignored perf test, run separately in release); `core` **82 of 83 pass**, with the known HDD test skipped. `cargo clippy --all-targets` is clean, also with `--features tour`, and `cargo clippy --release -p cook`; `cargo fmt --all --check` passes | **Met, except that one known test** |

## What was built

All in `crates/cook/src/ui/` except where noted. As in steps 3 and 4, the
rules are plain data without egui in tested modules (the list, what running a
row does, the top line, the note, the popup's `Enter` rule), the windows draw
on top, and every write goes through `core` (`Action` and `data::apply` for the
switcher), followed by one "changed" to the background process on the
notifier thread. `core` needed no changes.

### The quick switcher (`switcher.rs`; SPEC.md 4.2)
- **Opening**: the hotkey and `cook switch` (through the background process: a window process of its own, or a second window over the main window if one is open) and `Ctrl+K` in the main window. It appears at the top center of the monitor under the mouse.
- **Top line**: `● Webapp · Fix login · 0:47:00` in the project's color, `Webapp · Fix login · idle since 14:48` in amber while an idle question waits, or "No timer running". Under it, the running timer's **note**: `Tab` goes to it and back, it saves a second after typing stops and when the switcher closes, and typing in it isn't lost when the timer changes elsewhere (it goes to the entry it was typed on; `data::follow_running`, shared with the sidebar).
- **The list** (Decision 7): with nothing typed, **Stop** while a timer runs or **Resume Webapp › Fix login** when stopped (the last entry, if its project is active), then every active project followed by its open tasks, most recently used first (`search.rs` from step 4). About eight rows are in sight; the rest scroll. The row the timer runs on says "running"; the selected row says "Enter".
- **Typing** filters loosely (`web log` → Webapp › Fix login). Stop or Resume stays only if the words match it too ("stop", "resume", the resumed project), after the projects and tasks (Decision 9). Text that matches nothing offers **Create project "Garden"**.
- **Keys**: `↑`/`↓` move, `Enter` runs the selected row (a click runs any row), `Tab` the note, `Enter` in the note closes (Decision 10), `Esc` or clicking outside closes. A hint line at the bottom says so.
- **Running a row**: a project starts a timer on it with no task, a task on the task (stopping the running timer, under `core`'s one-minute rule), Stop stops, Resume resumes, Create creates the project and starts its timer (Decision 1). Picking what's already running leaves it running (Decision 3). The switcher then closes (Decision 2).
- **Messages**: a refused start ("That project is archived…") or a timer thrown away for being under a minute ("The timer ran for under a minute, so it wasn't kept.") shows in the switcher, which stays open.
- **On its own** it reads the database on a thread while eframe and OpenGL start (Decision 4), and closes by hiding first, then writing, telling the background process and exiting (Decision 12). **Over the main window** its writes go through the main window's connection, which flushes its own typing first and re-reads after.
- **Repaints**: once a second while the clock shows seconds (through the main window's early-frame fix, now `repaint.rs`), when the note is due, and otherwise only on input.

### The idle popup (`idle_popup.rs`; SPEC.md 4.3)
- The project and task it's about (`● Webapp › Fix login`), "You were idle from 14:18 to 15:00 (42 min)" or "Cook wasn't running from 18:02 to 09:14", and **Discard and continue** (the default, filled in the accent color), **Discard and stop** and **Keep**. Answers go through `Db::resolve_idle` and clear the question (`idle_popup::answer`); they aren't undo steps (Decision 8). A refusal (`core` says the continued entry would overlap) shows in the popup.
- **It doesn't take the keyboard by itself** (Decision 5): it's shown without activating (`with_active(false)`), and `Enter` answers only once it has had the keyboard for a whole frame (`EnterGate`), so a key pressed in another program as it appears can't answer it. A click answers it. The hint line says which: "Until you answer, the timer shows "idle since"." or "Enter: Discard and continue · Esc: answer later".
- **The hotkey goes to a waiting question first** (Decision 11): the background process shows the popup if it isn't up, then the window process gives it the keyboard instead of opening the switcher — on its own (a new `--ui idle` process), over the main window, and from a switcher process (which closes for it). Opening the main window (tray, `cook`) shows the popup over it with the keyboard. `Ctrl+K` in the main window still opens the switcher.
- `Esc` or closing it leaves the question waiting (Decision 6): the timer keeps showing "idle since", and the popup comes back with the main window or the hotkey.
- Over the main window it's centered on it where it first appears; after an answer the main window re-reads (the sidebar's "idle since" goes away at once; step 2's placeholder left that to the next "changed").

### Other changes
- `ui/mod.rs`: the window process holds the switcher and the popup in both roles, writes through the main window's connection or the window's own (`App::write`), hides-then-writes for windows on its own, and routes the hotkey as above. The startup `Focus` is now only for the switcher.
- `ui/notifier.rs` (moved out of `main_window.rs`), `ui/repaint.rs` (`NextRepaint`, the early-frame fix shared by all windows).
- `background.rs`: the hotkey and `cook switch` ask a waiting question first (`open_switcher`).
- `paths.rs`: a `COOK_DATA_DIR` instance's pipe names now carry a hash of its folder (`-dev-17c7fff7`), so test instances on different folders can't reach each other (see Other findings). `examples/dbtool.rs` follows (`notify`), freezes its clock with `COOK_TOUR_NOW` like the tour, and has `away <minutes>`.
- `ui/tour.rs`: moved from the main window to the window process, so it drives the switcher and the popup when they're the only window; input goes to the window a step names through an egui plugin (which sees every window's input) and ignores the real mouse; switcher rows and popup buttons are clicked by their label; scripts can be text (`COOK_TOUR_SCRIPT`). New scripts: `COOK_TOUR_SWITCHER`, `COOK_TOUR_SWITCHER_OVER`, `COOK_TOUR_SWITCHER_CLICKS`, `COOK_TOUR_IDLE`, `COOK_TOUR_SOAK`.
- `scripts/measure.ps1`: `-Soak <n>`, and it now only touches the processes it starts (see Other findings).
- `ui/perf_tests.rs`: the switcher's read and its list.

## How it was checked

**Unit tests** for everything outside egui, on in-memory databases with a frozen clock in a fixed CET zone:
- **The list** (`switcher.rs`): Resume first when stopped (the last entry's project and task), Stop first while a timer runs; no Resume when the last entry's project is archived or there are no entries; projects and open tasks most recently used first, without archived projects, their tasks, or done tasks; `web log` → Webapp › Fix login (and Resume after it), `WEB`, `stop` → Stop, `hidden` (an archived project's task) and ` Garden ` → Create.
- **Running each kind of row through `core`**: Resume; a project (no task) stopping a timer that ran 20 minutes (kept, ended at the switch); a task 30 seconds later (the short timer thrown away, the message, the switcher stays); the running task picked again (nothing written, the same entry runs on) while its project's row starts a timer without the task; Stop; Create (the project exists and its timer runs from now); an empty name and a project archived meanwhile refused with `core`'s messages.
- **The top line**: `Webapp · Fix login · 1:23:45` growing with the clock, `Webapp · Fix login · idle since 14:05`, `No timer running`.
- **The note**: saved a second after typing stops, not before; typing kept when the note changes elsewhere; typing handed to the old entry when the tray starts another timer, the field following the new one; saved on closing; no field without a timer.
- **The idle popup** (`idle_popup.rs`): `Enter` not in the frame the keyboard arrives in, then yes, and not again after losing the keyboard; nothing to show while the user is still away; the sentence for idle and away and the project and task; Keep, Discard and continue (ends at 14:05, a new entry from 14:47 with the task and note) and Discard and stop through `core`, each clearing the question; the same question keeping its keyboard state on a re-read.
- **Pipe names** (`paths.rs`): one folder written two ways gives one name, two folders two.

**By hand, without screen capture**, with the developer tour (debug build) on `COOK_DATA_DIR` folders on F:, seeded with `dbtool seed-calendar` (a timer running since Wed 25 Nov 14:13), with the clock frozen at 15:00 (`COOK_TOUR_NOW`) except where the background process ran. Screenshots (recompressed): `just-let-me-cook-target\step5\shots-dark`, `shots-light`, `shots-clicks`, `shots-idle`, `shots-sync`.

| Run | What it did | Result |
|---|---|---|
| `screens.ps1`, dark and light | The switcher on its own with a timer (the list, moved down, `web log`, `Garden`, the note), stopped, with "idle since 14:48", with a message (Reading started at 15:00, then Webapp › Fix login picked); over the main window; the popup on its own for idle and away, and over the main window | As described above, in both themes. Found two things, fixed: the popup's hint sat at the window's bottom and overlapped the buttons in a shorter window; the hint line said "Enter start", wrong for Stop (now "Enter choose") |
| `clicks.ps1` (`COOK_TOUR_SWITCHER_CLICKS`) | The plan's click script over the main window, in the real second window (table below), then `dbtool entries` and `state` | Every step left what it should. Found two tour bugs, fixed: the real mouse over the switcher disturbed a scripted click (the tour now ignores real pointer input), and a row scrolled out of sight could be "clicked" (only visible rows count). One run of three lost a step because the switcher closed on focus loss while the PC was in use (Open issues 4) |
| `idle.ps1` (`COOK_TOUR_IDLE`) | The popup on its own after `dbtool idle 12`: `Enter` sent while it doesn't have the keyboard, then each answer clicked, `dbtool entries` after each | `Enter` didn't answer (the hint still said "Until you answer…": the popup never had the keyboard). **Keep**: the entry from 14:13 runs on. **Discard and continue**: it ended at 11:32:42, a new one runs from 11:44:42 with the same task and note. **Discard and stop** (idle 5 minutes of an entry started 10 minutes before): `11:34:42 - 11:39:48`, nothing runs. Each time the question was cleared |
| `sync.ps1`, with the background process running, real clock | **A.** The main window; the switcher over it picks Thesis › Literature review; the script runs `cook toggle` while the switcher is open again. **B.** `cook switch`: the switcher on its own picks Webapp › Fix login. **C.** `dbtool idle 12`, then the real hotkey (Ctrl+Alt+Shift+F9 through SendInput), then a real `Enter` only if the popup is in front | **A.** The trace has `ui_switcher_ran` → `bg_refresh` (to the background), then after the toggle `bg_refresh` → `ui_reloaded`, and the open switcher showed "No timer running" with Resume first (screenshot). **B.** `bg_spawned` → `ui_switcher_ran` → `bg_refresh` → `ui_exit`: it wrote, told the background and exited; no window process left. **C.** The background started `cook.exe --ui idle` (not the switcher), forwarded the hotkey, and the popup was the foreground window; `Enter` answered it (`ui_idle_answered` → `bg_refresh` → `ui_exit`), the question was cleared and a new entry ran from the return |
| `ram.ps1` (release, `tour` feature) | Memory on each screen, frames while nothing happens, and 50 switcher openings over the main window, on the 10-year database | See Measurements |

The click script (`COOK_TOUR_SWITCHER_CLICKS`), each step through `Ctrl+K` into the real second window, and what `dbtool entries 1` showed afterwards (`just-let-me-cook-target\step5\clicks-real-entries.txt`):

| Step | Expected | In the database |
|---|---|---|
| `web log`, `Enter` (Webapp › Fix login has run since 14:13) | Nothing written (Decision 3); the switcher closes | `14:13:00 - 15:00:00 Webapp > Fix login "staging repro"`: one entry, ended only by the next step |
| `thes lit`, `Enter` | Thesis › Literature review from 15:00 | `15:00:00 - 15:10:00 Thesis > Literature review` |
| `Tab`, `reading notes`, `Esc` | The note saved as the switcher closes | `"reading notes"` on that entry |
| clock +10 min; `Garden`, `Enter` | The project created, its timer from 15:10 (Decision 1) | `15:10:00 - 15:15:00 Garden`; `dbtool projects` lists Garden |
| clock +5; `Enter` (Stop is first) | Stopped at 15:15 | as above |
| clock +5; `Enter` (Resume Garden is first) | Garden again from 15:20 | (thrown away by the next step) |
| at once: `web log`, `Enter` | Garden's 0-second timer thrown away, said in the switcher, which stays open; Webapp › Fix login from 15:20 | no Garden entry at 15:20; `15:20:00 - 15:25:00 Webapp > Fix login` |
| `Esc`; clock +5; `read`, a click on Reading | Reading from 15:25 | `15:25:00 - running Reading` |

Not checked:
- **A person using it** (Open issues 5).
- **The click-outside rule by a real click**: covered by the focus handling in the sync check and by the click-script run that lost a step to it, not by a planned test.

## Measurements

On the step 0 machine (i5-8250U, Intel UHD 620, Windows 10 22H2, 7.9 GB), release build from `rel5`, data folders on F: (a spinning disk). Claude, Edge, Spotify and others were running: 410, 707 and 1,046 MB of RAM were free at the start of the three `measure.ps1` runs (step 4: 1.2–1.5 GB), and the CPU was 19% busy before the third. RAM is the private working set, as in steps 0–4.

### `scripts/measure.ps1`

`.\scripts\measure.ps1 -Exe <rel5 cook.exe> -Hotkey ctrl+alt+shift+f9 -SeedDb <10-year db> -TimerSeconds 0 -Soak 50`, on step 1's 10-year database (14,565 entries, 7.5 MB, a running timer); then two more runs of the cold switcher alone (`-LatencyOnly`). Raw output: `just-let-me-cook-target\rel5\step5-measurements.json` (and its `.trace.log`), `step5-latency-2.json`, `step5-latency-3.json`.

| | Step 5 | Step 4 |
|---|---|---|
| `cook.exe` | 5.28 MB (5,535,232 bytes) | 5.25 MB |
| Background RAM after start / after 60 s idle | 1.99 / 1.95 MB, 0 ms CPU, 4 context switches | 1.97 / 1.92 MB |
| **Hotkey → switcher on screen**, median (min–max), 10 runs each | **281.5 ms** (235–1,283); **346.2 ms** (222–597); **309.4 ms** (198–401). All 30: **303.1 ms**, quartiles 235 and 397 ms | 259.5 ms (245–376); 244.6 ms (227–327) |
| … the steps, medians of the three runs: spawn / process start / eframe and OpenGL / our first UI pass / paint and swap / compositor | 3.4–4.4 / 12.2–14.9 / 145–179 / **4.5–9.2** / 69–103 / 9–14 ms | 4 / 12 / 126–160 / 5 / 57–80 / 11–13 ms |
| … the switcher's data, read on a thread (Decision 4) | done 8–85 ms after the process started (median 10), always before OpenGL was ready; the first frame waited **0.1 ms** at most for it | (the dummy read nothing) |
| Switcher RAM (2 s after it appears) | **16.3 MB** (16.0–16.6; commit 29.7 MB); 15.9 MB at its first frame | 14.0 MB, step 0's dummy list |
| **Main window RAM**, 10 years of data | **15.9 MB** 4 s after opening (commit 29.2 MB); 17.2 MB after 10 s idle with the clock ticking | 17.6 MB; 18.9 MB |
| Tray click → main window on screen | 1,023 ms, of which 600 ms before the new process ran its first line (the OS starting it, with 410 MB free); from there 417 ms, reading the sidebar and the Day view 10 ms | 356 ms |
| Main window plus switcher, 5 openings | 19.5–25.4 MB (median 23.4) | 22.2–25.3 MB (24.2) |
| Hotkey → switcher while the main window is open | 59.1 ms median (45.8–202.5) | 58 ms |
| **The soak: 50 more openings** (25 by the hotkey, 25 by `Ctrl+K` with the main window in front), each closed with `Esc` | All 50 shown; **24.3–25.4 MB** open (median 24.9), 24.0–25.4 MB closed; first ten 24.9 MB, last ten 25.2 MB median; the main window 24.3 MB at the end | (5 openings: 22.2–25.3 MB) |
| Main window, 10 s idle, timer running | 47 ms CPU (0.47% of one core: the clock's frame a second) | 16 ms, no timer |
| Closing the main window → process gone | 225 ms | 196 ms |
| Second `cook`; Quit | handed over and exited; Quit in 164 ms, no process left | same |

**The latency.** The fast presses are as fast as ever (198–250 ms, step 4's fastest 227 ms). The slow ones lose time in three places, all before or outside our code: the OS starting the process (`ui_start` 113–360 ms after the hotkey instead of ~13 ms, in 5 of 30 presses), OpenGL's start (up to 703 ms; median 156 ms against step 4's 126–160) and the first paint (up to 173 ms). Our first UI pass, with the real list now, is 5.5 ms median over the 30, as in step 4. Reading the data on a thread (Decision 4) adds nothing: the read takes about 10 ms and the window needs 130+ ms before it can use it. So the code meets the budget on this PC when it isn't short of memory, as step 4 measured; this afternoon's PC, with half its free memory, didn't. SPEC.md 11's fallback for latency (keeping the switcher process started and hidden) would cost about 16 MB at all times. Recommended: re-measure on a quieter PC (Edge and Spotify closed) before considering it; step 9 measures the release numbers again anyway.

**The soak, with real input** (`-Soak 50`), agrees with the tour's: no growth over 50 openings. The working set moves within 1.1 MB as Windows trims and the driver reuses its buffers; the main window ends at 24.3 MB, 0.8 MB below where it was after the first five openings (25.1 MB).

### RAM on each screen, and the soak test

`ram.ps1`: the release build with the `tour` feature (`rel5\cook-tour.exe`) on copies of step 1's 10-year database (14,565 entries, a running timer), `COOK_TRACE` recording the private working set at each `tour_*` mark. The tour repaints every frame while it acts, so this is the high side of normal use. Raw output: `just-let-me-cook-target\step5\ram-results.txt` and `ram\*.trace.log`.

| Screen | Private working set | Step 4 |
|---|---|---|
| Main window, first screens (Day view after 1.5 s / two days back) | 20.0 / 24.2 MB | 21.2 / 24.4 MB |
| Project page, Log scrolled, Week view, the entry popup | 27.6–28.6 MB | 28.2–31.1 MB |
| **With the switcher open over it** (now with real data), and 5 s later | **31.1 / 31.0 MB** | 31.1 / 31.0 MB |
| Peak over all frames of the main window's tour | 31.1 MB | 31.2 MB |
| **The switcher on its own**, 1.5 s after opening, timer running | **19.9 MB** | |
| … after 5 s idle / `web` typed / scrolled through the list | 20.4 / 22.8 / **23.9 MB** | |
| … with no timer | 19.2 MB, 19.5 MB 5 s later | |
| **The idle popup on its own** | **13.4 MB**, 13.3 MB 5 s later | |
| The main window with the popup over it / after `Esc` | 21.1 / 23.5 MB | |

**The soak test** (SPEC.md 11; `COOK_TOUR_SOAK`): with the main window open on the Day view, the switcher opened with `Ctrl+K` 50 times, `web` typed into it, closed with `Esc`; the private working set 0.7 s after each opening and 0.5 s after each closing.

| | Private working set |
|---|---|
| Main window before the first opening | 20.5 MB |
| Openings 1–10 | 24.1, 24.7, 24.7, 24.8, 25.0, 25.2, **26.7**, 26.4, 26.4, 26.4 MB |
| Openings 11–50 | 25.2–26.1 MB; openings 41–50: 25.6–26.0 MB (median 25.8) |
| After each closing | 24.7–26.7 MB, following the openings |
| Highest over all 4,723 frames | **26.7 MB** (opening 7) |
| Main window at the end | 25.2 MB |

It **levels off**: up 3.6 MB over the first seven openings (the GPU driver warming up for a second window, as in step 3), then flat for the other 43, at most 26.7 MB against the 40 MB budget. The plan's fallback (a hidden switcher kept for reuse) isn't needed. Step 0 had seen 25.9 → 32.9 MB over five openings, most of it the font atlas being rebuilt every frame with two windows open, which step 3 fixed.

### Repaints while nothing happens

From the same traces: frames of the window itself between two tour marks 5 s apart, with the tour asking for none in between (its own steps and its wake-up at the end left out).

| Window | Frames in 4.8 s | |
|---|---|---|
| The switcher on its own, timer running | **4**, at 0.99, 1.99, 2.98, 3.99 s | one a second, for the clock |
| The switcher on its own, no timer | **0** | |
| The idle popup on its own | **0** | |

### Screen queries, 10 years of data

`ui/perf_tests.rs` in release on a copy of the 10-year database, 101 runs each (`just-let-me-cook-target\step5\perf-results.txt`):

| What | First run | Median | Max |
|---|---:|---:|---:|
| **The switcher: everything it reads** (`Data::load`: the sidebar's snapshot, 248 projects and open tasks with their time) | 8.22 ms | **4.75 ms** | 8.97 ms |
| **The switcher: the list for `web`** (each keystroke) | 0.01 ms | **0.01 ms** | 0.02 ms |
| Sidebar / Day view today / Week view this week | 1.25 / 2.58 / 0.41 ms | 0.23 / 0.73 / 0.22 ms | 1.71 / 3.37 / 0.50 ms |
| Project page, the biggest project | 12.89 ms | 7.39 ms | 13.72 ms |

Every median is under 10 ms. The other screens measured about twice step 4's numbers on the same code (step 4: project page 3.56 ms median): the PC was busier, and the database copy was cold. The project page's first run touched 13 ms, as its first, cold run did in step 3 (9.9 ms); it reads once per click, not per frame.

## Deviations from SPEC.md

1. **`Enter` answers the idle popup only once it has the keyboard** (4.3 says `Enter` chooses the default): Decision 5. It still does, after a click on the popup or the hotkey.
2. **While typing, Stop or Resume isn't the first row** (4.2: "The first item is Stop … or Resume"): it's first with nothing typed, and after the matching projects and tasks, or absent, while typing (Decision 9).
3. **The switcher stays open to show a refusal or a discarded timer** (4.2 says nothing about it; the plan's "Messages").
4. **The hotkey shows a waiting idle question instead of the switcher** (4.2 has the hotkey open the switcher; 4.3 says the popup waits for an answer): Decision 11.

## Decisions

As before: any you don't answer counts as accepted. 1–8 are the plan's, built as recommended; 9–14 came up while building.

1. **"Create project …" starts a timer on the new project.** Built as recommended.
2. **Running an item closes the switcher**, unless it has a message to show. Built as recommended.
3. **Picking what's already running** (the running task, or its project when the timer has no task) leaves it running; the row says "running". Built as recommended.
4. **The switcher on its own reads the database on a thread while the window starts.** Built as recommended: the read is done about 10 ms after the process starts, and the first frame waited 0.1 ms at most for it in 30 presses (see Measurements).
5. **The idle popup doesn't take the keyboard by itself**; a click, or the hotkey and then `Enter`, answers it. Built as recommended.
6. **`Esc` closes the idle popup without answering.** Built as recommended.
7. **The empty switcher lists everything**, about eight rows in sight. Built as recommended.
8. **Idle answers aren't undo steps.** Built as recommended.
9. **While typing, Stop and Resume are listed only if the words match them**, after the projects and tasks: `stop` finds Stop, `web` lists Webapp and its tasks and then "Resume Webapp › Fix login". Recommended: as built. Keeping Stop first while typing would make `web log` + `Enter` stop the timer instead of switching it; dropping it entirely would make "stop" offer to create a project called "stop".
10. **`Tab` goes between the search and the note; `Enter` in the note closes the switcher** (the note is saved). Recommended: as built; typing a note is usually the last thing done there.
11. **The hotkey goes to a waiting idle question first, everywhere**: on its own, over the main window, and from an open switcher; opening the main window gives the popup over it the keyboard too. `Ctrl+K` always opens the switcher. Recommended: as built (the plan asked it for the main window; doing it everywhere keeps one rule).
12. **On its own, the switcher hides, then writes and exits**, so it never lingers while the disk works; when the run will throw away a timer under a minute, it writes while showing, to say so without flickering. Recommended: as built.
13. **Each test data folder (`COOK_DATA_DIR`) gets its own pipe names.** Developer-only; it changes no real instance. Recommended: as built (see Other findings for why).
14. **The idle popup keeps a title bar** ("Just Let Me Cook!", movable, its × is the same as `Esc`); the switcher stays borderless. Recommended: as built; the popup can wait a long time, and a title bar says what it is when it's found later.

## Other findings

- **A test instance reached the instance you're trying Cook with.** A step 4 release `cook.exe` ran on `step4\try` as a `COOK_DATA_DIR` instance (started from your Terminal tab at 10:48). Every such instance used the same `-dev` pipe names, so the first run of the sync check (its `cook`, `cook toggle` and `cook switch`) went to that instance instead of starting its own: it **opened your main window at 11:46, stopped your Webapp › Fix login timer at 11:46:37** (the entry `11:19:01 - 11:46:37` in `step4\try`), and sent it a `cook switch`. Nothing else touched that folder. Fixed: test instances now get pipe names of their own folder (Decision 13). Two more hazards of the same kind were in `scripts/measure.ps1`: it began by force-stopping every `cook` process, and found "the" background by window class, so its tray clicks and Quit could have gone to another instance; it now finds its background by process ID and its window process as that background's child. And because a running exe can't be replaced, the release builds went to `just-let-me-cook-target\rel5`, leaving the `release\cook.exe` you run alone.
- **egui's second windows can't take screenshots** (eframe only handles screenshot requests for windows with their own event loop). The tour draws them inside the main window instead (`Context::set_embed_viewports`) when it needs a picture.
- **The switcher's read costs 4.75 ms on 10 years of data**, nearly all of it every open task's time spent (summed from its entries). On its own that runs on the thread during OpenGL's start; over the main window it's read when the switcher opens and after each write, on the UI thread, which is within a frame.

## Open issues

1. **Hotkey latency is borderline on a loaded PC**: 303 ms median over 30 presses (281.5 / 346.2 / 309.4 ms in three runs) with 0.4–1 GB of RAM free, against 245–260 ms in step 4 on the same path with 1.2–1.5 GB free. Our code's share didn't grow (see Measurements). Re-measure with Edge and Spotify closed before deciding anything; the fallback in SPEC.md 11 costs ~16 MB at all times.
2. **One `core` test fails on this PC's HDD**, as in steps 2–4: `shared_file::concurrent_writers_wait_for_each_other_and_keep_the_rules` ("database is locked"). The runs here used `cargo test -- --skip concurrent_writers`.
3. **The tour can't take a screenshot of a second window** (egui's immediate windows don't support it): the "over the main window" screens are drawn inside the main window (`embed on`), the same code in an egui window frame. The real second windows were checked by the click script and `dbtool`.
4. **Clicking outside closes the switcher**, also during a tour run if the PC is used meanwhile: one of three click-script runs lost a step that way. `COOK_TOUR_NO_FOCUS_CLOSE` turns it off for such runs.
5. **A person using it.** Everything above was played by scripts, apart from the real hotkey and `Enter` in the sync check. The feel of the keys, the popup appearing while typing in another program, and high-DPI / multi-monitor placement are worth a few minutes of real use.
6. **Carried over**: no scrolling while dragging near an edge in the Week view, short entries hard to grab, the popup's `Tab` not going into the search results (step 4); dragging in the sidebar doesn't scroll, mixed-DPI placement (step 3).

## SPEC.md changes (proposed, not made)

For your OK:
- 4.2, The list: "Typing filters loosely: `web log` matches **Webapp › Fix login**. Stop and Resume stay only if what's typed matches them." (Decision 9)
- 4.2, Keys: "`Enter` runs the selected item and closes the switcher; picking what's already running keeps it running. **Create project "…"** creates the project and starts its timer. A refused start, or a timer thrown away for being under a minute, is said in the switcher instead." (Decisions 1–3)
- 4.3: "The popup doesn't take the keyboard from the program you're typing in: click an answer, or press the hotkey, which gives it the keyboard while a question waits; then `Enter` chooses **Discard and continue**. `Esc` or closing it leaves the question waiting, and it comes back with the main window or the hotkey." (Decisions 5, 6, 11)
- The status line at the top: steps 0–5 are built.

## Using it daily

Everything on F:, nothing in `%APPDATA%` on C: (SPEC.md 7.3's portable mode).
Settings and start with Windows come in step 7; until then the hotkey is set
once with the developer tool, and Cook is started by hand.

1. **A folder for Cook** with the step 5 build and an empty `cook-data` folder next to it (Cook uses that folder because it exists, and never creates it itself):

   ```powershell
   New-Item -ItemType Directory -Force F:\Apps\JustLetMeCook\cook-data
   Copy-Item F:\Desktop\Programiranje\just-let-me-cook-target\rel5\release\cook.exe F:\Apps\JustLetMeCook\
   ```

2. **A free hotkey.** `Ctrl+Alt+Space` is taken by another program on this PC. Set another one once, with `COOK_DATA_DIR` pointing at the folder only for this command (dbtool creates `cook.db` there if it isn't there yet). Any combination of Ctrl, Alt, Shift, Win and a letter, digit, F1–F24 or Space works, written like `Ctrl+Alt+K`:

   ```powershell
   $env:COOK_DATA_DIR = 'F:\Apps\JustLetMeCook\cook-data'; & F:\Desktop\Programiranje\just-let-me-cook-target\debug\examples\dbtool.exe set hotkey Ctrl+Alt+K; Remove-Item Env:COOK_DATA_DIR
   ```

   (dbtool is built with `cargo build -p cook --example dbtool`.) If that one is taken too, Cook says so in a tray balloon when it starts, and the main window's hint says to use "+ New project"; pick another and run the command again (Quit Cook first).

3. **Start it** by double-clicking `F:\Apps\JustLetMeCook\cook.exe` (not from a shell that has `COOK_DATA_DIR` set: that makes a test instance). The pan appears in the tray and the main window opens; create your projects there or with the hotkey ("Garden" + `Enter` creates one and starts its timer). Closing the window keeps the timer running; **Quit** is in the tray icon's right-click menu.

4. **Each day**: the hotkey, a few letters, `Enter`. Backups go to `cook-data\backups` once a day (the newest 14 are kept). Until step 7, start `cook.exe` by hand after each restart; if Cook wasn't running while a timer ran, the "Cook wasn't running from … to …" popup asks about that time when it starts.

The step 4 instance you've been trying (`just-let-me-cook-target\release\cook.exe` on `step4\try`) is a separate test instance; quit it from its tray menu when you switch, so the two tray icons don't get mixed up.

## Reproducing

```powershell
. .\scripts\env-gnu.ps1
$env:TEMP = 'F:\Desktop\Programiranje\just-let-me-cook-target\tmp'; $env:TMP = $env:TEMP
cargo test -- --skip concurrent_writers; cargo clippy --all-targets; cargo clippy --all-targets --features tour; cargo clippy --release -p cook
cargo +stable-x86_64-pc-windows-msvc fmt --all --check     # after Remove-Item Env:RUSTUP_TOOLCHAIN
cargo build -p cook; cargo build -p cook --example dbtool
```

The release builds went to a separate target folder, because a step 4
`release\cook.exe` was running (a running exe can't be replaced):

```powershell
. .\scripts\env-gnu.ps1 -TargetDir F:\Desktop\Programiranje\just-let-me-cook-target\rel5
cargo build --release -p cook --features tour     # copied to rel5\cook-tour.exe, for ram.ps1
cargo build --release -p cook
$t = 'F:\Desktop\Programiranje\just-let-me-cook-target'
.\scripts\measure.ps1 -Exe "$t\rel5\release\cook.exe" -Hotkey ctrl+alt+shift+f9 -SeedDb "$t\step2\cook-10y.db" -TimerSeconds 0 -Soak 50 -OutFile "$t\rel5\step5-measurements.json"
$env:COOK_PERF_DB = "$t\step2\cook-10y.db"
cargo test --release -p cook screens_with_ten_years -- --ignored --nocapture
```

The tour runs (debug build, except `ram.ps1`), each a PowerShell script in
`just-let-me-cook-target\step5\` that copies `step4\cal-seed` (dbtool
`seed-calendar`) into a scratch data folder, runs the window process with a
tour and prints what `dbtool` finds afterwards: `screens.ps1 -Theme
dark|light`, `clicks.ps1`, `idle.ps1`, `sync.ps1` (starts its own background
process; part C presses the real hotkey, and `Enter` only if the popup is in
front), `ram.ps1`. The PNGs are stored-deflate (~3 MB); recompress them to
look at them.
