# Step 1 results: core

Built on 2026-11-25. This is step 1 from SPEC.md section 10: the `core` crate
(`crates/core`, package `cook-core`) with the schema, migrations, entry
rules, idle and away splitting, day boundaries, stats queries and tests. It
has no UI and no OS code, and `crates/cook` doesn't use it yet (step 3).

## Verdict

| | Result |
|---|---|
| Tests (SPEC.md 9) | **82 pass**: 15 unit, 66 integration, 1 doc test. `cargo clippy --all-targets` is clean, and `cook-core` is rustfmt-clean. |
| 10 years of data, queries under 10 ms (SPEC.md 6) | **Met for every everyday screen**: Day 0.5 ms, Week 0.05 ms, Year stats with heatmap 1.5 ms, project page 4.2 ms, switcher 2 ms. A Custom range over **all ten years** takes **9–11 ms**, right at the budget. See Performance. |
| `cook.exe` ≤ 10 MB | **5.26 MB with `core` linked in** (5,517,824 bytes), up from 4.03 MB: **+1.23 MB**. See Exe size. |

## Decisions (agreed with the user on 2026-11-25)

1. **jiff, not chrono**, for time zones (see Crates).
2. **No entries in the future**: an entry can't start or end after now.
3. **Typed or dragged entries under 1 minute are refused** with a message, the same rule as stopping a timer.
4. **Archiving a project stops its running timer** (under the 1-minute rule). A timer can't run on an archived project.
5. **Project names** must be non-empty, but needn't be unique.
6. **Stats daily average** = total ÷ the days of the range up to today. Empty days count; days still ahead don't.
7. **Estimates**: a bare number means hours (`2` = 2h, `1.5` = 1h 30m), and `1,5h` works too.

## Crates

| Crate | Version | Why | Release size (measured with probes) |
|---|---|---|---|
| `rusqlite`, `bundled` | 0.43 (SQLite 3.54.1) | SPEC.md 7.5. Bundled, so there's no system SQLite to depend on. | ~0.7 MB. SQLite's unused extensions are compiled out (see below), which saved ~0.3 MB. |
| `uuid`, `v7` | 1.29 | SPEC.md 7.3 IDs. It was already in the tree through eframe. | a few KB |
| `jiff` | 0.2.46 | Days in local time with DST done right: it resolves gaps and folds itself ("compatible", as in RFC 5545). Tests can use fixed POSIX rules such as `CET-1CEST,M3.5.0,M10.5.0/3`, so they don't depend on the machine's zone. | ~0.5 MB: ~260 KB code and ~235 KB IANA tz data, bundled on Windows only (Linux reads `/usr/share/zoneinfo`) |

chrono was measured too: ~15 KB. But it would need hand-written gap and fold handling, and `chrono-tz` for DST tests.

**SQLite build options**: `.cargo/config.toml` sets `LIBSQLITE3_FLAGS` to drop:
- full-text search, R-tree, dbstat, STAT4, soundex, column metadata, JSON and extension loading
- deprecated APIs and the shared cache

A unit test checks this with `PRAGMA compile_options`. The setting applies to every build, CI included.

## Build environment on this PC

`rusqlite`'s `bundled` feature compiles C, and rustup's windows-gnu `gcc` only links. `C:\mingw64` already had a working **mingw-w64 GCC 8.1.0** (x86_64), so nothing was installed.

`scripts/env-gnu.ps1` now points the `cc` crate at it (`CC_`/`AR_x86_64_pc_windows_gnu`). It also sets `-D_WIN32_WINNT=0x0A00`, because GCC 8.1's headers default to Windows XP and hide `GetTickCount64`. The first SQLite compile takes about 4 minutes in debug.

rustfmt isn't installed for the GNU toolchain. Formatting used the MSVC toolchain's: `cargo +stable-x86_64-pc-windows-msvc fmt -p cook-core` (formatting doesn't link).

## Public API, in short

Everything goes through `Db`, one open `cook.db`:
- **Handle:** `Db::open(path)` or `open_in_memory()`. Reads take `&self`. Each write takes `&mut self` and runs as one `BEGIN IMMEDIATE` transaction. `set_clock` and `set_time_zone` exist for tests and demo mode.
- **Timer:** `start(project, task, note) -> Started { entry, stopped }`, `stop() -> Option<Stopped { entry, discarded }>`, `running()`, `last_entry()`, and `set_note`.
- **Entries:**
  - `add_entry`, `update_entry`, `delete_entry`, and `restore_entry` (for undo). They take an `EntryInput` and return `Error::{Overlap, TooShort, InFuture, EndBeforeStart, …}`, whose `Display` text is written for the user.
  - `entries_between(from, to)` for the Day and Week views.
  - `project_entries(project, before, limit)`: Log tab pages.
- **Idle:** `resolve_idle(entry, idle_from, back_at, IdleChoice::{DiscardAndContinue, DiscardAndStop, Keep}) -> IdleOutcome`. The same call covers away time, with `last_seen()`/`set_last_seen()` as the heartbeat.
- **Projects:** `projects()` includes the archived ones, with `last_used`. Also `create_project`, `rename_project`, `set_project_color`, `project_notes`, `set_project_notes`, `reorder_projects`, `archive_project`, `unarchive_project`, `project_delete_summary` and `delete_project`.
- **Tasks:** `tasks(project)` and `open_tasks()` (for the switcher) carry `spent_secs` and `last_used`. Also `tasks_done_between`, `create_task`, `rename_task`, `set_task_estimate`, `set_task_done`, `reorder_tasks` and `delete_task`.
- **Calendar:** `db.calendar()` returns a `Calendar` built from the time zone and settings. It provides `today`, `date_of`, `day_range`, `week`, `period_range` and `split(start, end)` for drawing. `Period::{day, month, year, custom}`, `cal.week(d)`, `.step(±n)` and `.elapsed_days(today)` define ranges.
- **Stats:** `stats(&cal, &period, project) -> Stats` holds the total, daily average, `by_project`, `by_task` (top tasks) and `days`, which are daily bars split by project. Also `daily_totals` (the heatmap) and `project_total(project, range)` (the project header).
- **Settings:** `settings()` and `save_settings()` (SPEC.md 4.9). `state()` and `set_state()` give app state that is never synced.
- **Helpers:** `parse_duration`, `format_hm` (`2h 10m`), `format_clock` (`1:23`), and `SCHEMA_VERSION`.

## Rules as built, including details the spec left open

- **One timer.** `start` stops the running entry, then starts the new one. If the clock went backwards, the new start moves to the newest entry's end instead of inside it. The `one_running` unique index enforces this too.
- **No overlaps.** A running entry counts as reaching into the future, so nothing can be added after its start. Entries may touch. An edit ignores the entry's own old time. Undo (`restore_entry`) re-checks every rule, so it's refused if the slot was taken in the meantime.
- **1-minute minimum.** It applies to `stop`, to starting another timer, to archiving, and to cutting an entry back for idle time. An entry thrown away becomes a tombstone, since the running row already existed, and that matters for sync.
- **Idle and away.**
  - The entry is cut back to `idle_from`, clamped to its own start and to now.
  - "Continue" starts the new entry at `back_at`, with the same project, task and note.
  - If the entry was stopped while the popup waited (from the tray, or by starting another timer), it's still cut back, but nothing is continued.
  - If it was deleted, nothing happens.
- **Day boundaries.** A day runs from "day starts at" to "day starts at" the next day, and is however long DST makes it.
  - A day start in a DST gap moves forward by the gap's length.
  - A day start in a fold uses its first occurrence.
  - Days tile time exactly. A test checks this for every instant of a year (every 37 minutes) in 4 zones, including both hemispheres and a zone whose midnight doesn't exist, with 5 day starts each.
- **Tombstones.** `deleted_at` is set and text content is cleared: project name and notes, task title and estimate, entry note. Deleting a task unlinks its entries (`task_id = NULL`). Deleting a project tombstones its tasks and entries.
- **Colors** rotate by the count of projects ever created.
- **Notes** on entries are one line: line breaks become spaces.
- **Shared file.**
  - WAL plus a 5 s busy timeout. Every write is `BEGIN IMMEDIATE`. Multi-query reads run in one read transaction, so they see one consistent snapshot.
  - When two processes create the file at the same moment, SQLite fails the switch to WAL at once instead of waiting. That one statement is retried within the busy timeout.
  - Migrations read `user_version` inside the write lock.
  - A file from a newer version is refused untouched (`Error::DatabaseTooNew`).

## Performance

Measured on the step 0 machine (i5-8250U, Windows 10, 7.9 GB, with Edge, Spotify and Task Manager running) with `crates/core/examples/perf.rs`, in a release build:

```powershell
cargo run --release -p cook-core --example perf            # realistic: ~6 entries per work day
cargo run --release -p cook-core --example perf -- --heavy # stress: ~15 entries per work day
```

**How it works:**
- **Data:** it generates 10 years of entries (Nov 2016 to Nov 2026, in the CET zone) into a new database file. The data has:
  - 2 long-running projects, one of which gets ~40% of the time
  - ~50 projects lasting 3–36 months, most of them archived
  - a task every few days per project, half of them with estimates
  - workdays at 88%, some weekends, and 6% evening sessions that cross midnight
  - notes on 60% of entries, and 2% of entries deleted
  - a running timer
- **Timing:** each query runs 101 times. It reports the first run, min, median and max.
  - The min is the code's own cost; the median includes whatever else the laptop was doing.
  - Runs varied by up to 2× on this busy machine.
- **Screen totals:** a screen's number is the sum of the medians of the queries it needs.

| Screen | Realistic: 14,565 entries, biggest project 5,868 | Heavy: 35,670 entries, biggest project 14,607 |
|---|---:|---:|
| Sidebar (projects, running timer, hours this week) | 0.13 ms | 0.16 ms |
| Day view (entries, totals, tasks finished) | 0.52 ms | 0.55 ms |
| Day view, 8 years back | 0.03 ms | 0.05 ms |
| Week view (entries, day totals) | 0.05 ms | 0.09 ms |
| Stats: Month, plus the year heatmap | 0.72 ms | 2.1 ms |
| Stats: Year, plus the heatmap | 1.5 ms | 6.1 ms |
| Stats: Year narrowed to the biggest project | 0.62 ms | 2.9 ms |
| **Stats: Custom = all ten years** | **10.6 ms** (min 9.3; 9.0–9.3 in a quieter run) | **37 ms** (min 26) |
| Project page (header totals, notes, tasks, first Log page) | 4.2 ms | 15 ms (min ~9) |
| Switcher (projects, open tasks, last entry) | 2.0 ms | 2.0 ms |
| Start a timer (a write with a disk sync) | 1.2 ms | 2.6 ms |
| Opening the file | 2.7 ms | 3.6 ms |

The database file is 7.5 MB with realistic data and 16.5 MB with heavy data.

Notes:
- **Whole-history ranges cost about 0.65 µs per entry in the range.** Of the ~9 ms for 14.5k entries:
  - SQLite reading the index: ~4 ms
  - day boundaries for 3,653 days: 0.6 ms
  - the rest is splitting and adding up

  Anything up to a year stays far below the budget even with heavy data.
- **The Log tab must load in pages.** 200 entries take 0.37 ms; all 5,868 entries of the biggest project at once take 13–26 ms. `project_entries(project, before, limit)` exists for this.
- **What got it there:** `entries_by_time` was made a covering, tombstone-free index, and task time is computed with one grouped pass per list. Project and task IDs are parsed once per distinct ID instead of per row. Before these changes the whole-history range took 30 ms and the project page 13 ms.

## Exe size

`crates/cook` doesn't use `core` yet, so the size was measured on a scratch copy of the workspace:
- `cook.exe` got a `--core-probe <file>` command that calls almost the whole `core` API.
- The copy was built with the release profile from SPEC.md 7.5, on the same toolchain.
- The probe command ran successfully in the built exe.

| | Bytes | MB |
|---|---:|---:|
| `cook.exe` from step 0 | 4,222,976 | 4.03 |
| `cook.exe` with `core` linked in and used | 5,517,824 | 5.26 |
| **Difference** | **1,294,848** | **1.23** |

Roughly, from the crate probes: SQLite and rusqlite ~0.67 MB, jiff ~0.47 MB (about half of it tz data), and `core`'s own code plus uuid ~0.1 MB. That leaves 4.7 MB of the 10 MB budget for steps 2–8. All sizes are 1024-based, as in step 0.

## Changes to SPEC.md

With the user's approval, SPEC.md now records what step 1 settled:
- **The 7 decisions:** in section 3 (Projects, Tasks, Time entries), section 4.8 (the daily average) and section 7.5 (jiff).
- **The indexes (7.3):** `entries_by_time` was `(started_at)`. It's now `(started_at, ended_at, project_id, task_id) WHERE deleted_at IS NULL`, and `entries_by_project`, `entries_by_task` and `tasks_by_project` were added. These are what bring the screens under 10 ms.
- **The trimmed SQLite build (7.5).**
- **The status line**, which said "No code yet".

What remains different from SPEC.md, by design:
- **`Entry::task_title`** is filled in from the task for display. It isn't stored on the entry.
- **The build** needs an extra C compiler on this PC (see Build environment).

## Open questions

1. **Whole-history Custom range: 9–11 ms with realistic data,** right at the 10 ms budget (37 ms with the heavy stress data). Options:
   - Accept it. Recommended: the cost is SQLite reading 14k index rows, and Day, Week, Month and Year are 5–100× under budget.
   - Pre-aggregate per-day totals in a cache table. That's more code, and it has to be invalidated on every edit and on settings changes.
2. **`crates/cook` (step 0 code) isn't rustfmt-clean.** CI's format check (SPEC.md 8) will fail on it. Recommended: run `cargo fmt` on it at the start of step 2 or 3.
