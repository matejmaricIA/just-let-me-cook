# Step 4 results: the week calendar, editing, and undo

Built on 2026-11-26. This is step 4 from SPEC.md section 10: the Week view
(SPEC.md 4.6) in place of step 3's placeholder, editing entries by
dragging, one entry popup shared by the Week view and the Day view's
click-to-edit (SPEC.md 4.5), `Delete` for the selected entry, and undo and
redo for every entry edit. The plan was `docs/step4-plan.md`; its seven
decisions are built as recommended (see Decisions). The real
switcher and idle popup are still step 5's, stats step 6's.

## Verdict

| | Measured | Verdict |
|---|---|---|
| RAM with the window open ≤ 40 MB | **17.6 MB** for the main window on 10 years of data; **29.1 MB** on the Week view and **at most 31.2 MB** on any screen (with the entry popup open); **24.2 MB** median with the switcher open over it | **Met** |
| Hotkey to switcher ≤ 300 ms median | **259.5 ms median** (245–376), and **244.6 ms** (227–327) in a second run; step 3 had 212 ms on the same, unchanged path, on a less busy evening | **Met** |
| `cook.exe` ≤ 10 MB | **5.25 MB** (5,505,536 bytes), 112 KB more than step 3 | **Met** |
| Screens with 10 years of data, queries under 10 ms | **Week view 0.10 ms median** (this week, 114 entries), 0.04 ms eight years back; every screen's median under 4 ms | **Met** |
| A drag's CPU, and nothing repainting after it | Our code **0.8 ms** of a drag frame, at most 60 frames a second (vsync); the process takes about one core while the pointer moves, the same as moving it over the window without dragging (the GPU driver). After the drag: 10 frames in 0.2 s (egui's scroll bar fading), then **none** | **As expected**; see Measurements |
| Tests | `cook` **70 pass** (30 new; 1 more is the ignored perf test, run separately in release); `core` **82 of 83 pass**, with the known HDD test skipped (see Open issues). `cargo clippy --all-targets` is clean, also with `--features tour` and for a release build without it; `cargo fmt --all --check` passes | **Met, except that one known test** |

## What was built

All in `crates/cook/src/ui/`. As in step 3, the rules are plain data
without egui in tested modules (`week.rs`, `history.rs`, `search.rs`,
`timeparse.rs`, the form logic of `entry_popup.rs`), the screens draw on
top, and every write goes through `Action` and `data::apply`, then one
re-read and one "changed" to the background on the notifier thread.
`core` needed no changes.

### The Week view (`week_view.rs`, `week.rs`; SPEC.md 4.6)
- **Header**: ‹ ›, the week (`23 – 29 Nov 2026`, `30 Nov – 6 Dec 2026`), **This week** when it isn't, and the week's total. Each column heading has its date (today's in the accent color), its day total, and `23 h` or `25 h` on a day the clocks change.
- **Seven columns**, Monday or Sunday first, each one logical day from "day starts at". The hours run down the left side in the 24- or 12-hour clock (`08:00` / `8 AM`), one hour is 44 px (Decision 6), and time ahead of now is shaded.
- **Opening**: scrolled to an hour before the week's earliest start, on the hour, or 08:00 for an empty week; a late session continuing from the day before doesn't count, or a week with one would open at midnight. Moving between weeks keeps the same hours in sight.
- **Blocks** in the project's color with dark text: the task (or the project, without a task), then the note, as many lines as fit, cut with "…". Hovering shows the whole entry: `Thesis › Chapter 3 draft`, `Tue 24 22:40 – Wed 25 00:30 (1h 50m)`, the note. An entry across the day boundary is a block in each column; dragged, the pieces move together.
- **The running entry** grows with the clock (the 1 Hz repaint that was there), with a red "now" line in today's column. A timer started just now still gets a thin block, so its start can be grabbed.
- **Daylight saving** (Decision 1): a 23- or 25-hour day is a shorter or longer column, so every hour on screen is an hour of time. The column is lined up so the day's middle sits at its clock time: the daytime hours line up with the hours at the side, and the column is shorter or longer at the night end where the clocks change. A dashed line marks the change, labelled `02:00 → 03:00` (spring) or `03:00 → 02:00` (autumn). In an autumn week the grid starts an hour earlier (`23:00`) to make room.
- **Keys**: `←` / `→` previous or next week, `T` this week, `Ctrl+2` opens it.

### Editing by dragging (`week.rs`, `week_view.rs`)
- **Drag across empty space** to make an entry; on release, the entry popup asks what it was. The new entry is drawn (with its times) while the popup is open.
- **Drag a block** to move it with its length, or **its top or bottom edge** to resize it. While dragging, the block shows the times it would get (`09:30 – 10:15`). `Esc` drops the drag.
- **Snapping**: to 5 minutes; with `Alt` held, to the minute. An edge pressed against a neighbour sits exactly at the neighbour's time, seconds included.
- **Limits** mirror `core`'s rules, so a drag that looks allowed is allowed: a block stops at its neighbours (it can't jump over another entry), at now, and at the week's edges; an entry that already crosses the week's edge keeps that edge but can't go further out. A new entry under a minute isn't offered, and a resize stops a minute from the other edge. A drag can't start ahead of now (a press there does nothing), and the running timer's body doesn't move: only its start does, up to now. `core` still checks every write.
- **Click a block** to select it and open the popup (Decision 3). `Delete` deletes the selected entry while no text field has the keyboard.

### The entry popup (`entry_popup.rs`, `search.rs`, `timeparse.rs`; SPEC.md 4.5 and 4.6)
One popup for a new entry (dragged out), a Week view block, and a Day view entry:
- **Project or task**: what's picked (dot, `Webapp › Fix login`) and a search field under it with the switcher's loose search (`search.rs`, ready for step 5): every word typed must appear in `Project › Task`, so `web log` finds Webapp › Fix login. The list is the active projects, each followed by its open tasks, most recently used first; up to 6 rows, `↑`/`↓` and `Enter` or a click to pick. Picking a task picks its project; picking a project clears the task. Text that matches nothing offers **Create project "…"** (Decision 5).
- **Note** (one line), **Start** and **End** as typed times: `9:30`, `930`, `0930`, `9.30`, `9`, `21:05`, `9pm`, `9:30 pm`, `12am`. A field left alone keeps its exact time, to the second. Times are read on the entry's logical day (with "day starts at" 04:00, `01:30` is the night after the date), and an end at or before the start is the next day (Decision 2: `22:30 – 01:15`). The length shows as you type. For the running timer, End reads "now" and can't be edited.
- **Save**, **Cancel**, and **Delete** for an existing entry. `Enter` saves, `Esc` or a click outside closes without saving. A refused save shows `core`'s message ("That overlaps another entry.") in the popup and keeps it open.
- It opens beside what was clicked rather than over it, and if the other process changes the entry meanwhile, the fields the user hasn't touched follow; if it's deleted, the popup closes and says so.

### Undo and redo (`history.rs`, `data.rs`; SPEC.md 4.6)
- `Ctrl+Z` undoes; `Ctrl+Shift+Z` and `Ctrl+Y` redo (Decision 4). One history for the window, for every entry edit from the Week view, the Day view and the popup, deletes included (Decision 7). It lasts while the window is open (SPEC.md 11), up to 200 steps. Not while typing (a text field has its own undo) or in the middle of a drag.
- Each step keeps the entry before and after and goes through `core`: an added entry is undone with `delete_entry` and redone with `restore_entry`; a change is undone and redone with `restore_entry`; a delete is undone with `restore_entry` and redone with `delete_entry`.
- **Edits from elsewhere** (Decision 8): undoing a change puts back only the fields that change touched. Undoing a moved start of a timer the tray has stopped since keeps the stop. If the other process changed one of those same fields, or the entry is gone, the step is refused with a message ("Can't undo: that entry was changed elsewhere in the meantime.") and dropped, rather than overwriting. Putting an entry back follows the usual rules, so an undo into time that's been taken since is refused too ("Can't undo: that overlaps another entry.").
- An undo or redo selects the entry and shows its week or day, if it's in another one.
- Timer start and stop, and the sidebar's note, aren't steps.

### The Day view (`day_view.rs`)
- Clicking an entry, in the list or on the strip, selects it (highlighted) and opens the entry popup; `Delete` deletes the selected entry. This was deferred from step 3 (its Decision 5).

### Other changes
- `data.rs`: the actions `AddEntry`, `UpdateEntry`, `DeleteEntry`, `Undo`, `Redo`; `apply` records entry edits in the history.
- `main_window.rs`: `View::Week(first day)`, the selection, the popup, the history, the new keys.
- `examples/dbtool.rs`: `seed-calendar` (fixed weeks around Wed 25 Nov 2026: this week with a running timer and a late session across midnight, the week before, both clock change weeks of 2026, and an empty week), and `entries [days]` now prints local times, tasks and notes.
- `ui/tour.rs`: Week scripts that aim at times in the Week view instead of pixels (`ClickAt` / `DragAt` a spot, resolved from where the grid was drawn), drags with modifiers held, an `Idle` step that asks for no frames, and `COOK_TOUR_NOW` to freeze the window's clock. New: `COOK_TOUR_WEEK`, `COOK_TOUR_WEEK_CLICKS`, `COOK_TOUR_WEEK_SYNC`, `COOK_TOUR_WEEK_DRAG`; `COOK_TOUR_RAM` now visits the Week view and the popup too.
- `ui/perf_tests.rs`: the week.

## How it was checked

**Unit tests** for everything outside egui, on in-memory databases with a frozen clock in a fixed CET zone with daylight saving:
- **Layout** (`week.rs`): an entry across midnight in two columns, with the running entry growing and the day and week totals; "day starts at" 04:00 putting 01:00 in the day before; the 23-hour spring day (09:00 still 9 hours down, the change found at 03:00, `02:00 → 03:00`) and the 25-hour autumn day (the grid an hour taller, a 3.5-hour entry across midnight and the change); the week starting on Sunday; where the week opens; a timer started just now still having a block; the side labels in both clocks.
- **Snapping and drag limits** (`week.rs`): 5 minutes and `Alt`'s minute; creating stops at neighbours, at now (with and without a timer running) and at the week's start, and isn't offered under a minute or ahead of now or inside an entry; moving keeps the length to the second and stops at neighbours, the week's edge and the running entry; resizing never gets under a minute; the running entry's start moves up to now and its end and body don't; an entry across the week's edge keeps its outer edge.
- **Typed times** (`timeparse.rs`): every accepted form, 20 refused ones (`24:00`, `9:60`, `9:5`, `13pm`, `0am`, `1.5`, …), both clocks reading back what they show, the logical day with "day starts at" 04:00, a time skipped in spring, untouched fields keeping their seconds, an early end meaning the next day, and the messages.
- **Undo and redo** (`history.rs`, `data.rs`): each row of the table against `core`, a chain of five edits undone and redone in order, a redo dropped by a new edit, an unchanged edit not being a step, a moved start undone after the tray stopped the timer (the stop is kept), refusals after the same field changed elsewhere and after a delete elsewhere, a field the step didn't touch changing elsewhere (undo still works), putting back into time taken since (refused), a deleted running timer coming back running, and the actions through `data::apply`.
- **Search** (`search.rs`): `web log` → Webapp › Fix login, case and spacing, most recently used first, no archived projects or done tasks, "Create project".
- **The popup's form** (`entry_popup.rs`): a new entry needs a project, picking a task picks its project, an edit keeps untouched times exact, the running entry has no end, and fields the user didn't touch follow the database while ones they typed in don't.

**By hand, without screen capture**, with the developer tour (debug build), on `COOK_DATA_DIR` folders on F:. The Week scripts run on `dbtool seed-calendar` with the window's clock frozen at Wed 25 Nov 2026 15:00 (`COOK_TOUR_NOW`), and aim at times in the Week view, so they don't depend on pixels or on when they run. The screenshots (recompressed) are in `just-let-me-cook-target\step4\view-dark`, `view-light`, `view-clicks` and `view-sync`.

| Run | What it did | Result |
|---|---|---|
| `COOK_TOUR_WEEK`, dark and light | This week (running timer, now line), the week before, the autumn and spring change weeks scrolled to the night of the change, an empty week, the popup for the late session across midnight, a new entry dragged out and its popup with and without typing, the running timer's popup, and the Day view's popup | As described above in both themes. Found four things, fixed: the change marker was hidden under a block across it; moving between weeks drifted the scroll by an hour when the new week's grid started an hour earlier; the popup opened over the block it was about; search results for a task whose project row wasn't listed showed no project name |
| `COOK_TOUR_WEEK_CLICKS` | The click script below, then `dbtool entries 14` | Every step left what it should (table below). Found a bug, fixed: picking with `Enter` lost the keyboard focus, so the note typed next went nowhere (egui's automatic widget ids changed when the results list closed; the popup's fields now have fixed ids) |
| `COOK_TOUR_WEEK_SYNC`, with the background running | `cook` started the background and the window on `seed-week`, real clock. The tour dragged the running timer's start 30 minutes earlier; the script ran `cook toggle` (the tray's stop) while the Week view showed it; the tour pressed `Ctrl+Z`; the script ran `cook toggle` again (resume) | Start 21:07:25 → 20:35:00 by the drag; stopped at 21:54:34 by the background; `Ctrl+Z` put the start back to 21:07:25 and kept the stop; resumed at 21:54:40. The trace has `bg_refresh` after the window's drag and undo, and `bg_refresh` → `ui_reloaded` after each toggle: "changed" works both ways |
| `COOK_TOUR_WEEK_DRAG` (release, `tour` feature) | With the timer stopped: four drags of a block, 30 pointer moves each, then 5 s with no input and no frames asked for by the tour | See Measurements |
| `COOK_TOUR_RAM` (release, `tour` feature) | Step 3's screens plus this week, the week before scrolled, and the popup, on the 10-year database | See Measurements |

The click script (`COOK_TOUR_WEEK_CLICKS`) and what `dbtool entries 14` showed afterwards:

| Step | Expected | In the database |
|---|---|---|
| Drag out Mon 16 07:15–08:45, type `thesis lit`, `Enter`, type `reading notes`, `Enter` | A new entry, Thesis › Literature review, with the note | `Mon 16 Nov 07:15:00 - 08:45:00  Thesis > Literature review "reading notes"` |
| Move Tue 17's 08:30–10:15, grabbed at 09:00, to 07:30 | 07:00–08:45, same length | `Tue 17 Nov 07:00:00 - 08:45:00` |
| Wed 18's 09:15–11:45: top edge to 08:00; bottom edge with `Alt` to 12:07 | 08:00–12:07 (12:07 only with `Alt`) | `Wed 18 Nov 08:00:00 - 12:07:00` |
| Drag Mon 16's 10:30–12:00 up over 09:00–10:00 | Stops against it: 10:00–11:30 | `Mon 16 Nov 10:00:00 - 11:30:00` |
| This week: drag across Thursday (ahead of now) | Nothing | No entry on Thursday |
| The running timer's top edge (14:13) dragged to 17:00 | Stops at now: 15:00 | (redone at the end, below) |
| Day view, Tue 24: the popup for 14:30–16:00, `Tab` `Tab` `Ctrl+A`, type `17:30`, `Enter` | 14:30–17:30 | (undone below) |
| Week before: click Fri 20's Reading block, `Esc`, `Delete` | Deleted | (undone below) |
| `Ctrl+Z` ×3 | The delete, the Day view's end and the running start undone; each shows its week | `Fri 20 Nov 10:00:00 - 12:00:00 Reading "DDIA ch. 5"` back with its note; `Tue 24 Nov 14:30:00 - 16:00:00`; the timer's start back at 14:13 (in the screenshot) |
| `Ctrl+Shift+Z` | The running start moved to now again | `Wed 25 Nov 15:00:00 - running` |

Not checked:
- **A person using it.** All of the above was played by scripts or looked at in screenshots. How dragging feels with a real mouse, the cursor shapes, `Alt` on a real keyboard (Windows can take a lone `Alt` press for the window menu), and the hover tooltips are worth a few minutes of real use.
- **High-DPI and multi-monitor**: this PC has one 1920×1080 screen at 100%.
- **A week starting on Sunday and the 12-hour clock** on screen: covered by unit tests only.

## Measurements

On the step 0 machine (i5-8250U, Intel UHD 620, Windows 10 22H2, 7.9 GB, Claude, Edge and others running), release build, data folders on F: (a spinning disk). RAM is the private working set, as in steps 0, 2 and 3.

Raw output: `just-let-me-cook-target\release\step4-measurements.json` and `step4-latency-2.json`.

### `scripts/measure.ps1`

`.\scripts\measure.ps1 -Exe <release cook.exe> -Hotkey ctrl+alt+shift+f9 -SeedDb <10-year db> -TimerSeconds 0`, on step 1's 10-year database (14,565 entries, 7.5 MB, a running timer); the main window opens on today's Day view. This evening the PC had 1.5 GB of memory free at the start (2.0 GB in step 3), and 1.2 GB for the second latency run.

| | Step 4 | Step 3 |
|---|---|---|
| `cook.exe` | 5.25 MB (5,505,536 bytes) | 5.14 MB |
| Background RAM after start / after 60 s idle | 1.97 / 1.92 MB, 0 ms CPU, 5 context switches | 2.04 / 2.04 MB |
| **Hotkey → switcher on screen**, median (min–max), 10 runs | **259.5 ms** (245–376); a second run of 10: **244.6 ms** (227–327) | 212 ms (203–250) |
| … the steps: spawn / process start / eframe and OpenGL / our first UI pass / paint and swap / compositor | 4 / 12 / 160 / 5 / 63 / 11 ms (second run: 4 / 12 / 126 / 5 / 80 / 12) | 4 / 11 / 124 / 4 / 57 / 13 ms |
| Switcher RAM | 14.0 MB (commit 27.9) | 13.9 MB |
| **Main window RAM**, 10 years of data | **17.6 MB** 4 s after opening (commit 29.7 MB); 18.9 MB after 10 s idle | 16.0 MB; 17.1 MB |
| Tray click → main window on screen | 356 ms, of which reading the sidebar and the Day view took 4.7 ms | 322 ms |
| Main window plus switcher, 5 openings | 22.2–25.3 MB (median 24.2) | 19.0–23.9 MB (median 21.7) |
| Hotkey → switcher while the main window is open | 58 ms median (56–83) | 67 ms |
| Main window, 10 s idle, no timer | 16 ms CPU (0.16% of one core) | |
| Closing the main window → process gone | 196 ms | 230 ms |
| Second `cook`; Quit | handed over and exited; Quit in 251 ms, no process left | same |

The switcher's path is the same code as in step 3 (it doesn't read the database), and the difference is in starting eframe and OpenGL and in the first paint, the parts the GPU driver does, which vary with how busy the PC is: both runs are within the 300 ms budget, with one slow first run each. The main window measured 1.6 MB more than in step 3 here, while the tour's first frame (below) measured 1.8 MB less: at this size the driver's share varies from run to run, and both are far inside 40 MB.

### RAM on each screen

With the `tour` feature (`COOK_TOUR_RAM`: the screens without screenshots, 1.5 s on each, with `COOK_TRACE` recording the private working set) on the 10-year database. The tour repaints every frame, so this is on the high side of normal use.

| Screen | Private working set | Step 3 |
|---|---|---|
| First frame (Day view) | 13.6 MB | 15.4 MB |
| Day view, after 1.5 s | 21.2 MB | 20.8 MB |
| Day view, two days back | 24.4 MB | 24.2 MB |
| Project page: Tasks / Notes / Log | 28.7 / 28.8 / 28.9 MB | 28.7 / 28.4 / 28.7 MB |
| Log, scrolled through several pages | 29.0 MB | 29.1 MB |
| **Week view**, this week | **29.1 MB** | |
| Week view, the week before | 29.1 MB | |
| … scrolled up and down | 28.2 MB | |
| … with the entry popup open | **31.1 MB** | |
| Back on the Day view | 30.8 MB | 28.0 MB |
| With the switcher open over it | 31.1 MB, 31.0 MB 5 s later | 28.3 MB, 27.1 MB |
| **Peak over all 1,409 frames** | **31.2 MB** | 29.1 MB |

The Week view itself adds nothing measurable over the project page; the popup (a modal window with its own layer) adds about 2 MB, which stays once the window has shown it.

### A drag's CPU, and what repaints after it

`COOK_TOUR_WEEK_DRAG` (release, `tour` feature, `seed-calendar` data, the timer stopped first): the pointer moving over the week with no button held, then four drags of a block with 30 pointer moves each, then 5 s in which the tour asks for no frames. CPU is the window process's processor time, sampled every 50 ms; "our UI code" is `ui_frame` → `ui_frame_ui` in the trace.

| | Frames | Our UI code per frame | Process CPU |
|---|---|---|---|
| Pointer moving, no button (2.4 s) | 133 (56 a second) | median 0.39 ms, max 1.4 ms | 106% of one core |
| Dragging (3.3 s) | 141 (43 a second) | median 0.76 ms; on each release 363, 45 and 12 ms | 73% of one core |
| After the drags (5.0 s) | 10 in the first 0.2 s, then none | | 3% of one core |

- **A drag costs what any pointer movement over the window costs**: a frame per move, capped by vsync at 60 a second. Our code is under 1 ms of each frame; the rest, about 18 ms of CPU a frame on this PC, is egui painting and Intel's OpenGL driver presenting the frame (its vsync wait appears to spin). Every pointer move over an egui window repaints it (step 3's Other findings), so this is what moving the mouse over any of Cook's screens costs on this driver, not something the Week view adds.
- **The writes on release** take that frame: 363 ms for the first write to the freshly copied database on this HDD (SQLite creating its write-ahead log and syncing), then 45 and 12 ms. Writes stay on the UI thread, as in step 3; on an SSD they're a few ms.
- **Nothing keeps repainting**: after the last drag, the trace's repaint causes show 9 frames from egui's floating scroll bar fading out and the tour's own, all within 0.2 s, then no frames until the tour's own wake-up 5 s later.

### Screen queries, 10 years of data

`ui/perf_tests.rs`, now with the week, in release on a copy of the 10-year database: 101 runs each (21 for the Log pages). 53 projects; the biggest has 5,969 entries; this week has 114.

| Screen | First run | Median | Max |
|---|---:|---:|---:|
| Sidebar | 0.83 ms | 0.19 ms | 0.83 ms |
| Day view, today | 2.00 ms | 0.52 ms | 2.00 ms |
| Day view, 8 years back | 0.73 ms | 0.59 ms | 0.73 ms |
| Project page: header totals and tasks | 4.65 ms | 3.56 ms | 4.65 ms |
| Log: first page / next page | 0.54 / 0.69 ms | 0.32 / 0.56 ms | 0.62 / 0.73 ms |
| **Week view, this week** | 0.22 ms | **0.10 ms** | 0.22 ms |
| **Week view, 8 years back** | 0.14 ms | **0.04 ms** | 0.14 ms |
| Week view: pieces and totals, on each repaint (no database) | 0.04 ms | 0.00 ms | 0.04 ms |

Every screen's median is under 4 ms (step 3: 4.2 ms the slowest); the numbers are a little lower than step 3's across the board, from a warmer disk cache. The week reads one indexed range (`entries_between`), as step 1 measured (0.05 ms).

## Deviations from SPEC.md

1. **Redo also on `Ctrl+Y`** (4.6 and 4.12 name only `Ctrl+Shift+Z`). Decision 4.
2. **One "project or task" field** in the popup instead of a project field plus an optional task (4.6 "asks for the project … and an optional task"): picking a task picks its project, picking a project leaves the task empty. Decision 10.
3. **Daylight saving days** are drawn as described in Decision 1; SPEC.md 4.6 says each column runs "for 24 hours".
4. **Undo merges** with edits from elsewhere instead of only being refused (Decision 8); SPEC.md says nothing either way, the plan said "can be refused".

## Decisions

All twelve confirmed by the user on 2026-11-27, as recommended. 1–7 are the plan's; 8–12 came up while building.

1. **DST days in the Week view**: a 23- or 25-hour column, so every hour on screen is an hour of time. Built so the day's middle lines up with the clock at the side: the working hours line up, and the night end, where the clocks change, is the short or long one (spring: the column starts an hour lower; autumn: an hour higher, and the grid grows an hour at the top). The night hours before the change are drawn an hour off the side's clock, with a dashed `02:00 → 03:00` line where it changes. Recommended: as built. Alternatives: a plain 24-hour grid by the clock (the spring hour is an empty gap, the autumn hour's two halves overlap), or the column lined up at its top (every hour after a night change is an hour off all day).
2. **A typed end at or before the start is the next day** (`22:30 – 01:15`), which keeps an edit under 24 hours. Recommended: as built.
3. **Clicking a block selects it and opens the popup**; `Esc` closes the popup and the block stays selected for `Delete`. A drag selects without opening it. Recommended: as built.
4. **Redo on `Ctrl+Shift+Z` and `Ctrl+Y`.** Recommended: as built.
5. **"Create project …" in the popup.** The project is created when it's picked, as the switcher will, so it stays if the popup is then cancelled; creating a project isn't an undo step. Recommended: as built.
6. **No zoom**: 44 px an hour. Recommended: as built.
7. **Undo covers the Day view's edits** too. Recommended: as built.
8. **Undo puts back only what the step changed.** If the other process changed the same entry meanwhile, undo still works when it changed other fields (the tray stopped a timer whose start you'd moved: the start goes back, the stop stays), and is refused with a message, the step dropped, only when it changed the same fields or deleted the entry. Recommended: as built; the alternative is refusing whenever the entry changed at all, which would refuse the common case above.
9. **Typed times are read on the entry's logical day**: with "day starts at" 04:00, `01:30` on Tuesday's entry is the early morning of Wednesday. A field left alone keeps its exact time to the second, so opening an entry made by the timer and saving a new note doesn't round its times. Recommended: as built.
10. **One "project or task" search field** in the popup (see Deviations 2), the same search the switcher will use. Recommended: as built; the alternative is a project search plus a task dropdown.
11. **The running timer in the Week view**: its top edge moves its start (up to now, since `core` allows a start of now); its body and end don't move. Clicking it opens the popup, where End reads "now". Recommended: as built.
12. **Where the Week view opens**: an hour before the week's earliest start, or 08:00 for an empty week, each time it's opened from another view; moving between weeks keeps the hours in sight, and an undo that touches another week goes to that week. Recommended: as built.

## Open issues

1. **One `core` test fails on this PC's HDD**, as in steps 2 and 3: `shared_file::concurrent_writers_wait_for_each_other_and_keep_the_rules` ("database is locked"). The runs here used `cargo test -- --skip concurrent_writers`.
2. **No scrolling while dragging near the top or bottom edge** of the hours in sight. The mouse wheel scrolls during a drag, but a drag doesn't scroll by itself.
3. **Very short entries are hard to grab**: a block is at least 3 px tall, but one under about 15 minutes has no text and small edges. The popup (from the Day view) edits them.
4. **The now line moves only on repaints**: once a second while a timer runs, otherwise on input (SPEC.md 7.1). Without a timer it can be a few minutes behind until the mouse moves; drags use the real time either way.
5. **The popup's keyboard**: `Tab` goes field to field, but not into the search results (`↑`/`↓` pick there).
6. **A drag's CPU is mostly the GPU driver's** (see Measurements): the same as any pointer movement over the window.
7. **Carried over from step 3**: dragging a project or task doesn't scroll the sidebar; mixed-DPI placement.

## SPEC.md changes

Made on 2026-11-27 with the user's OK:
- 4.6 and 4.12: "Undo and redo (`Ctrl+Z` / `Ctrl+Shift+Z` or `Ctrl+Y`)" (Decision 4).
- 4.6, Layout: "A day when the clocks change is 23 or 25 hours long and is drawn that much shorter or longer, with its working hours lined up with the other days and the change marked" (Decision 1).
- 4.6, Editing: "A popup asks for the project or task (same search as the switcher) and a note" (Decision 10), and "Typed times belong to the entry's day. An end before the start means the next day" (Decisions 2 and 9).
- 4.6, Undo: "An undo puts back what that edit changed; if the other process has changed the same thing since, it's refused" (Decision 8).
- The status line at the top: steps 0–4 are built.

## Reproducing

```powershell
. .\scripts\env-gnu.ps1
$env:TEMP = 'F:\Desktop\Programiranje\just-let-me-cook-target\tmp'; $env:TMP = $env:TEMP
cargo test -- --skip concurrent_writers; cargo clippy --all-targets; cargo clippy --all-targets --features tour
cargo +stable-x86_64-pc-windows-msvc fmt --all --check     # after Remove-Item Env:RUSTUP_TOOLCHAIN
cargo build --release
$t = $env:CARGO_TARGET_DIR
.\scripts\measure.ps1 -Hotkey ctrl+alt+shift+f9 -SeedDb "$t\step2\cook-10y.db" -TimerSeconds 0 -OutFile "$t\release\step4-measurements.json"
$env:COOK_PERF_DB = "$t\step2\cook-10y.db"
cargo test --release -p cook screens_with_ten_years -- --ignored --nocapture
```

The Week view's screens and click script, on a scratch data folder with the clock frozen:

```powershell
cargo build -p cook --example dbtool; cargo build -p cook
$env:COOK_DATA_DIR = "$t\step4\cal"; & "$t\debug\examples\dbtool.exe" seed-calendar   # set theme light for the light run
$env:COOK_TOUR_NOW = '2026-11-25T15:00'
$env:COOK_TOUR_WEEK = "$t\step4\shots"; & "$t\debug\cook.exe" --ui main         # or COOK_TOUR_WEEK_CLICKS on a fresh copy
& "$t\debug\examples\dbtool.exe" entries 14
```

`COOK_TOUR_WEEK_SYNC` needs the background running and the real clock (no `COOK_TOUR_NOW`), on `dbtool seed-week` data: start `cook` with the variable set, run `cook toggle` once the tour has saved `y1-moved-start.png` and again after `y3-undone.png`. `COOK_TOUR_WEEK_DRAG` and `COOK_TOUR_RAM` are for a release build with `--features tour` and `COOK_TRACE` set. The PNGs are stored-deflate (~3 MB); recompress them to look at them.
