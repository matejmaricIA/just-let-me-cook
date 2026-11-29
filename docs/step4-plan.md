# Step 4 plan: the week calendar, editing, and undo

Written on 2026-11-26, after step 3. This is step 4 from SPEC.md section 10:
"Week calendar with editing, plus undo and redo". It's the step that lets you
fix and add past time, which step 3 can't do yet.

The rules come from SPEC.md 3 (Time entries) and 4.6 (Week view), the keys
from 4.12. Step 3's 12 decisions (`docs/step3-results.md`) count as accepted
unless the user answers otherwise; the plan assumes them.

## What gets built

### 1. The Week view (SPEC.md 4.6), replacing the placeholder
- **Seven columns**, Monday or Sunday first (the setting), each one logical day from "day starts at".
- **Header**: ‹ › and the week ("23 – 29 Nov 2026"), **This week** when it isn't, the week total. Each column header has its date and its day total.
- **Hours down the side** in the 24- or 12-hour clock. Opens scrolled to the working hours: an hour before the week's earliest start, or 08:00 for an empty week.
- **Entries as blocks** in the project's color, with dark text: the task, then the note, as much as fits; hover shows everything. An entry across the day boundary is two blocks, one per column, that move together.
- **The running entry** grows with the clock (the 1 Hz repaint is already there) and has a "now" line.
- **Keys**: `←`/`→` previous or next week, `T` this week, `Ctrl+2` opens it.

### 2. Editing in the calendar
- **Drag across empty space** to make an entry. On release, the entry popup (3) asks for the project, an optional task and a note.
- **Drag a block** to move it (same length), or **its top or bottom edge** to resize it. The running entry's start moves; its end doesn't.
- **Snapping**: times snap to 5 minutes; holding `Alt` gives exact minutes.
- **Limits while dragging**: a block stops at its neighbours, at now (no future), and at the week's edges. Under 1 minute isn't offered. This mirrors `core`'s rules, so a drag that looks allowed is allowed; `core` still checks every write.
- **Click a block** to select it and open the popup. **`Delete`** deletes the selected entry.

### 3. The entry popup (SPEC.md 4.5 and 4.6)
One popup for new entries, the Week view's blocks, and the Day view's entries (deferred from step 3).
- **Project**: the switcher's loose search ("web log" finds Webapp › Fix login), so picking a task picks its project too. Text that matches nothing offers **Create project "…"**, like the switcher.
- **Task** (optional), **note** (one line), **start** and **end** as typed times.
- **Delete** for an existing entry.
- `Enter` saves, `Esc` closes without saving. A refused save (overlap, under a minute, in the future, end before start) shows `core`'s message in the popup and keeps it open.

### 4. Undo and redo (SPEC.md 4.6)
- `Ctrl+Z` undoes, `Ctrl+Shift+Z` (and `Ctrl+Y`, the Windows habit) redoes. One history for the window, covering every entry edit in the Week view, the Day view and the popup, deletes included. It lasts while the window is open (SPEC.md 11).
- Each step records the entry before and after. `core` already has what's needed: `add_entry`, `update_entry`, `delete_entry`, and `restore_entry`, which puts a deleted or edited entry back under the same rules as any edit.

  | Edit | Undo | Redo |
  |---|---|---|
  | Added | `delete_entry` | `restore_entry(added)` |
  | Changed | `restore_entry(before)` | `restore_entry(after)` |
  | Deleted | `restore_entry(deleted)` | `delete_entry` |

- If the other process changed the same entry meanwhile (the tray stopped the timer, an idle answer cut it), the undo can be refused. Then the window says so and drops that history item, rather than overwriting.
- Timer start and stop aren't in the history: they aren't calendar edits, and the tray and switcher do them too.

## How it's built

Same shape as step 3: plain data and rules without egui in a module with unit tests, the screens on top, and every write through `Action` and `data::apply` with one "changed" after it.

| File | What |
|---|---|
| `ui/week.rs` | Pure: the week's columns, entry pieces per column, time ↔ y mapping, snapping, drag limits (the free range around an entry), the drag state machine |
| `ui/week_view.rs` | The egui screen: grid, blocks, drags, selection |
| `ui/entry_popup.rs` | The popup, used by both views |
| `ui/search.rs` | The loose project/task matcher, shared with step 5's switcher |
| `ui/history.rs` | The undo/redo stack and how each step is undone and redone through `core` |
| `ui/timeparse.rs` (or in `week.rs`) | Typed times: `9:30`, `930`, `9.30`, `9`, and `9:30 pm` / `9pm` with the 12-hour clock |
| `ui/data.rs` | New actions: `AddEntry`, `UpdateEntry`, `DeleteEntry`, `Undo`, `Redo` |

`core` should need no changes: `entries_between`, the `Calendar` (`week`, `day_range`, `split`) and the entry functions cover it. If a test shows the Week view's drag limits need the neighbours outside the week, add a small `Db::neighbours(entry)` query to `core` with tests.

## Tests

Unit tests, on in-memory databases with a frozen clock and a fixed zone (CET with DST), as in step 3:
- **Layout**: an entry across midnight in two columns; "day starts at" 04:00; the 23- and 25-hour DST days; the week starting on Sunday.
- **Snapping and drag limits**: 5-minute snap and `Alt`; stops at neighbours, at now and at the week's edges; never under a minute; the running entry's end fixed.
- **Typed times**: every accepted form and the refused ones, both clocks; an end before the start on an existing entry.
- **Undo and redo**: each row of the table above against `core`, a chain of edits undone and redone in order, a redo dropped by a new edit, an undo refused after the other process changed the entry.
- **Search**: "web log" → Webapp › Fix login, order by last used, no archived projects, "Create project".

By hand, with step 3's developer tour (no screen capture):
- **Screens** in both themes: an ordinary week, a week with an entry across midnight and a running timer, the DST week in March or October, an empty week, the popup.
- **A click script** on `dbtool seed-week` data: drag-create an entry and pick a project by typing; move a block; resize both edges; try to drag over a neighbour and into the future; open the popup from the Day view and change the end; delete with `Delete`; `Ctrl+Z` three times, `Ctrl+Shift+Z` once. Then check the database with `dbtool entries`.
- **Sync**: with the background running, stop the timer from the tray while the Week view shows it; undo an edit the tray changed.

## Budgets to re-measure

With `scripts/measure.ps1 -Hotkey ctrl+alt+shift+f9 -SeedDb <10-year db>` and step 3's per-screen RAM tour, on the release build:
- **RAM with the Week view open ≤ 40 MB.** Step 3's peak was 29.1 MB. Watch the text on the blocks; laying it out each frame is fine, but keep galleys cached by egui rather than rebuilt by hand.
- **Week view queries under 10 ms**: add the week to `ui/perf_tests.rs`. Step 1 measured 0.05 ms for the week's entries.
- **CPU while dragging**: a drag repaints on every mouse move (vsync caps it at 60 frames a second). Check one frame's cost with the `ui_frame` trace marks, and that nothing keeps repainting after the drag.
- **`cook.exe` ≤ 10 MB** (5.14 MB now) and **hotkey ≤ 300 ms median** (212 ms now): unchanged code paths, measured anyway.

## Decisions to settle (with recommendations)

1. **DST days in the Week view**: a 23- or 25-hour day drawn as a shorter or longer column, so every hour on screen is an hour of time. Recommended. (The alternative, a 24-hour grid by local clock, hides one hour in autumn and shows a missing one in spring.)
2. **A typed end earlier than the start** means the next day, as long as the entry stays under 24 hours. Recommended: "22:30 – 01:15" is how a late session is written.
3. **Clicking a block** both selects it and opens the popup; `Delete` deletes the selected entry while no text field has the keyboard. Recommended.
4. **Redo** on `Ctrl+Shift+Z` and `Ctrl+Y`. Recommended (SPEC.md 4.12 lists only the first).
5. **The popup can create a project** ("Create project …"), like the switcher. Recommended, so making an entry for a new project doesn't mean leaving the calendar.
6. **No zoom** in the Week view: a fixed hour height (about 44 px, as in step 0's dummy). Recommended, for simplicity.
7. **Undo also covers the Day view**, since it uses the same popup. Recommended.

## Done looks like

- The Week view, the popup, the Day view's click-to-edit, `Delete`, and undo/redo work end to end on a real database, checked by unit tests and the tour as above.
- `cargo test` passes (except the known HDD test), `cargo clippy --all-targets` is clean, `cargo fmt --all --check` passes.
- Budgets re-measured as above.
- `docs/step4-results.md` in the same shape as steps 1–3: verdict table, what was built, how it was checked, measurements, deviations from SPEC.md, numbered decisions with recommendations, open issues, reproducing.
- SPEC.md not edited without the user's OK; nothing committed unless asked.

## Lessons from step 3 that apply

- The 2048 px font-atlas cap is applied to every window by an egui plugin (`style::TextureCap`). Don't set it per window again: egui rebuilds the whole atlas whenever two windows disagree.
- `request_repaint_after` starts frames one predicted frame time early; `main_window::schedule_repaint` adds it back. Any new timed repaint (the running block, a message) goes through that function.
- Writes go through `Action` and `data::apply`, then one re-read and one "changed" on the notifier thread, never a blocking send on the UI thread.
- The click script's positions are fixed points of a 1100×720 window at 100% scale: take a screenshot after each step that changes the layout, and expect to adjust coordinates once.
