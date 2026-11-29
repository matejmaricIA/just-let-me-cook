# Step 5 plan: the quick switcher and the idle popup

Written on 2026-11-27, after step 4. This is step 5 from SPEC.md section
10: "Quick switcher and idle popup". The switcher is still step 0's dummy
(a search over made-up names that does nothing), and the idle popup is step
2's unstyled placeholder. After this step, Cook does everything needed to
track time day to day on Windows; see "After step 5" for the rest of the
way to using it.

The rules come from SPEC.md 4.2 (switcher), 4.3 (idle and away), 4.12
(`Ctrl+K`, `Esc`) and 11 (the soak test). Steps 3 and 4's decisions are
confirmed; the plan assumes them.

## What gets built

### 1. The quick switcher (SPEC.md 4.2)
- **Opening** is already wired: the hotkey and `cook switch` (through the background process, which starts a window process for it or forwards to the one running), and `Ctrl+K` in the main window (a second window over it). It appears at the top center of the monitor under the mouse.
- **Top line**: the running timer, `● Webapp · Fix login · 1:23:45` (or "idle since 14:05" while an idle question waits), and its note field. `Tab` moves to the note field; the note saves like the sidebar's (a second after typing stops, and on closing). With no timer: "No timer running".
- **The list**: first **Stop** while a timer runs, or **Resume Webapp › Fix login** when stopped (the last entry, if its project is active; the same as the sidebar and `cook toggle`). Then the active projects, each followed by its open tasks, most recently used first: `ui/search.rs` from step 4, as the entry popup uses it.
- **Typing** filters loosely (`web log` → Webapp › Fix login). Text that matches nothing offers **Create project "…"**.
- **Keys**: `↑`/`↓` move the selection, `Enter` runs the selected item, `Esc` or clicking outside closes. Running an item: a project starts a timer on it (no task), a task starts a timer on it (starting one stops the running one, under `core`'s 1-minute rule), Stop stops, Resume resumes, Create creates the project and starts its timer (Decision 1). The switcher then closes (Decision 2).
- **Messages**: a refused start ("That project is archived…") or a timer thrown away for being under a minute shows in the switcher, which then stays open.

### 2. The idle popup (SPEC.md 4.3)
- "You were idle from 14:05 to 14:47 (42 min)" or "Cook wasn't running from 18:02 to 09:14" (`idle::Question::describe`, built in step 2), with **Discard and continue** (the default), **Discard and stop** and **Keep**. The answers already go through `Db::resolve_idle`; this step makes it a real window: the project and task it's about, the three buttons, styled like the rest.
- **Focus** (step 2's open issue 3, and Decision 5): the popup appears on top without taking the keyboard from the program you're typing in, so a keystroke meant for your editor can't answer it. It answers to a click, or to `Enter` once it has the keyboard: the hotkey (or `cook switch`) gives it the keyboard while a question waits. That's already so when the popup is on its own; over the main window, the hotkey opens the switcher today, and this step makes it go to the waiting popup first.
- `Esc` (or closing it) leaves the question waiting: the timer keeps showing "idle since", and the popup comes back with the main window or the hotkey (Decision 6). It's on its own or over the main window, as in step 2.

### 3. The soak test (SPEC.md 11)
- The main window open while the switcher opens and closes over it many times (`Ctrl+K` and the hotkey): the window process's private working set must stay under 40 MB and level off. Step 3 measured 19.0 → 23.9 MB over 5 openings and step 4 22.2–25.3 MB; this step runs 50.
- If it keeps growing: keep the switcher's window and hide it instead of closing it while the main window is open (one window's worth of memory, no growth), and say so in the results.

## How it's built

As in steps 3 and 4: plain data and rules without egui in tested modules, the windows on top, writes through `Action` and `data::apply`, one "changed" to the background on a notifier thread.

| File | What |
|---|---|
| `ui/switcher.rs` | Rewritten. Pure part: the list (first item, then `search::items`), what running an item does (an `Action`), the top line's text. The egui part: the window, keys, note field |
| `ui/idle_popup.rs` | Rewritten on step 2's logic: the window, focus handling, the answers |
| `ui/notifier.rs` | `Notifier` moved out of `main_window.rs`, so the switcher and the popup use it when they're on their own: the window process exits right after, so it must deliver "changed" before exiting (`finish`) |
| `ui/mod.rs` | The switcher gets data in both roles. On its own: it opens the database on a thread at process start, while eframe and OpenGL start (125–160 ms), so the hotkey latency doesn't grow (Decision 4). Over the main window: its actions go to the main window, which applies them, re-reads and notifies |
| `ui/tour.rs` | The tour moves from the main window to `App`, so it can drive the switcher and the popup when they're the only window; switcher and popup scripts |
| `scripts/measure.ps1` | `-Soak <n>`: the switcher opened `n` times over the main window, with the RAM after each |
| `examples/dbtool.rs` | Whatever the scripts need (it already has `idle <minutes>`, `answer`, `state`, `entries`) |

`core` should need no changes.

## Tests

Unit tests, on in-memory databases with a frozen clock in CET:
- **The list**: Stop first while a timer runs; Resume with the last entry's project and task when stopped, none when that project is archived or there are no entries; projects and open tasks most recently used first; no archived projects or done tasks; the filter; Create only when nothing matches.
- **Running an item** through `core`: a project, a task (stopping the running timer, and throwing it away under a minute, with the message), Stop, Resume, Create (the project exists and its timer runs); picking the task that's already running leaves it running (Decision 3).
- **The top line**: project · task · elapsed, "idle since 14:05", "No timer running".
- **The note**: saves after typing stops and on closing; typing in it isn't lost when the timer changes elsewhere.
- **The idle popup**: the sentence for idle and away, `Enter` only once it has had the keyboard, each answer through `resolve_idle` (already tested in `core`).

By hand, with the developer tour (no screen capture):
- **Screens** in both themes: the switcher on its own (timer running, stopped, idle since, filtered, Create, a message) and over the main window; the idle popup for idle and away, on its own and over the main window.
- **A click script**: hotkey → type `web log` → `Enter` (timer on Webapp › Fix login); `Tab`, a note, `Esc` (note saved); `Garden` → `Enter` (project created, timer running); Stop; Resume. Then `dbtool state` and `dbtool entries`.
- **The idle popup**: `dbtool idle 12`, then each answer in turn, checked with `dbtool entries`; a keystroke into another window while it's up doesn't answer it.
- **The soak test** above.

## Budgets to re-measure

With `scripts/measure.ps1 -Exe <release cook.exe> -Hotkey ctrl+alt+shift+f9 -SeedDb <10-year db> -TimerSeconds 0` and the per-screen RAM tour, on the release build:
- **Hotkey to switcher ≤ 300 ms median**, now with real data (step 4: 245–260 ms). Reading the data on a thread during OpenGL's start should add nothing; check the `ui_*` trace marks.
- **Switcher RAM** (14 MB now), and **RAM with the main window open ≤ 40 MB** during the soak test.
- **Hotkey to switcher over the main window** (58 ms now).
- **CPU**: the switcher repaints once a second while a timer runs (its clock), through the same early-frame fix as the main window's (`schedule_repaint`), and not at all otherwise.
- **`cook.exe` ≤ 10 MB** (5.25 MB now).

## Decisions to settle (with recommendations)

1. **"Create project …" starts a timer on the new project**, since the switcher is for starting timers. Recommended. (In the entry popup it only picks the project.)
2. **Running an item closes the switcher.** Recommended: one keystroke to start and get back to work.
3. **Picking what's already running** (the running task, or its project with no task) leaves the timer running instead of restarting it. Recommended: restarting would split the entry for nothing.
4. **The switcher on its own reads the database on a thread while the window starts**, rather than before the first frame on the UI thread (+3 to 5 ms). Recommended, to keep the hotkey latency where it is.
5. **The idle popup doesn't take the keyboard by itself**; a click, or the hotkey and then `Enter`, answers it. Recommended: it appears the moment you touch the PC again, usually mid-keystroke in another program, and a stray `Enter` would answer it unseen. (SPEC.md 4.3 says `Enter` chooses the default; it still does, once the popup has the keyboard.)
6. **`Esc` closes the idle popup without answering**; the question waits, the timer shows "idle since", and the popup comes back with the main window or the hotkey. Recommended: as step 2 built it.
7. **The empty switcher lists everything** (Stop or Resume, then all projects and tasks), scrolling, with about 8 rows in sight. Recommended. The alternative, only the most recent few until you type, hides things to save nothing.
8. **Idle answers aren't undo steps** in the main window: they're answers, not calendar edits, and the calendar can still fix the result (undoably). Recommended.

## After step 5: using it daily

You want to start using Cook soon, and Ubuntu (step 8) can wait. After step 5 it tracks time on Windows end to end: tray, hotkey, switcher, idle popup, main window, calendar, undo. What's missing for daily use, and a proposed order:
- **The hotkey.** `Ctrl+Alt+Space` is taken by another program on this PC, and setting another one needs the Settings screen (step 7). Until then it can be set once with the developer tool: `dbtool set hotkey Ctrl+Alt+K` (or any free combination) with `COOK_DATA_DIR` pointing at the data folder.
- **Where your data lives.** SPEC.md 7.3's portable mode keeps everything on F:: put `cook.exe` in a folder there with an empty `cook-data` folder next to it. Nothing goes to `%APPDATA%` on C:.
- **Start with Windows** (step 7, through the registry's `Run` key, so no file on C:). Until then, start `cook.exe` by hand.
- **Proposed order**: step 5, then step 7 (settings, start with Windows, first launch, demo mode, the icon), then step 6 (stats), then step 9 (release: CI, README, screenshots). Step 8 (Ubuntu) after that, when you want it. Recommended: Settings and start-with-Windows matter every day; stats are nice to have once there's data to look at.

## Done looks like

- The switcher and the idle popup work end to end on a real database, on their own and over the main window: checked by unit tests and the tour as above, and with the background process running ("changed" both ways).
- `cargo test` passes (except the known HDD test), `cargo clippy --all-targets` is clean (also with `--features tour` and for a release build without it), `cargo +stable-x86_64-pc-windows-msvc fmt --all --check` passes.
- Budgets re-measured as above, the soak test included.
- `docs/step5-results.md` in the same shape as steps 3 and 4: verdict table, what was built, how it was checked, measurements, deviations from SPEC.md, numbered decisions with recommendations, open issues, proposed SPEC.md changes, reproducing.
- SPEC.md not edited without the user's OK; nothing committed unless asked.

## Lessons from step 4 that apply

- **Give a text field a fixed id** (`TextEdit::id`) whenever something above it can come and go. egui's automatic ids change with the layout, and the field silently loses the keyboard; step 4's popup lost the note typed after picking a task this way. The switcher's search and note fields have exactly this shape (the list and messages above and below them change).
- **Aim scripts at things, not pixels.** Step 4's tour resolves `Spot`s from where the Week view was drawn; the switcher's script can aim at list rows by their label the same way. `COOK_TOUR_NOW` freezes the window's clock, `Idle(ms)` waits without asking for frames (for "nothing repaints" checks), and `dbtool seed-calendar` is fixed data.
- **Writes happen on the UI thread**: 12–45 ms on this HDD, ~360 ms for the first write to a freshly copied database. The switcher on its own should hide its window first, then write, notify and exit, so it doesn't linger on screen.
- `egui`'s `consume_key` ignores extra `Shift`/`Alt`: check `Ctrl+Shift+…` before `Ctrl+…`. A tooltip stays open while the pointer rests on its widget, even under a modal: call `on_hover_text` only when `hovered()`.
- `scripts/measure.ps1` needs `-Exe <target>\release\cook.exe` when `CARGO_TARGET_DIR` isn't set in the shell. Hotkey latency varies with how busy the PC is (212 ms in step 3, 245–260 ms in step 4 on the same code): take two runs.
- Keep the 2048 px font-atlas plugin (`style::TextureCap`) for every window, and timed repaints through `schedule_repaint` (step 3's two bugs).
