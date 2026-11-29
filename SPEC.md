# Just Let Me Cook! — Spec

Status: v1 design agreed on 2026-11-25. Steps 0–4 are built (`docs/step0-results.md` … `docs/step4-results.md`).

## 1. What it is

A free, open-source time tracker for one person. It lives in the tray, starts a timer from one hotkey, keeps notes and tasks per project, and shows where the time went in a calendar and in stats. There is no account, no cloud and no network access, and all data lives in one folder.

**Principles.** When two of these conflict, the earlier one wins:

1. **Simple.** Every feature has to earn its place. Opinionated defaults are preferred over options.
2. **Light.** A tiny executable, almost no memory in the background, and no CPU use when idle.
3. **Free and private.** MIT licensed, and it never connects to the internet.

**Platforms**

- Windows 10/11 is primary.
- Ubuntu is secondary: GNOME on Wayland, with other Linux desktops best effort.
- A phone version is a maybe-later. The data model and the core library are prepared for it, and nothing else is.

## 2. Names

| Where | Name |
|---|---|
| App, window title, README | **Just Let Me Cook!** |
| GitHub repo | `just-let-me-cook` |
| Executable and command | `cook` (`cook.exe` on Windows) |
| Data folder on Windows | `%APPDATA%\JustLetMeCook\` |
| Data folder on Ubuntu | `~/.local/share/just-let-me-cook/` |
| Portable data folder | `cook-data\` next to `cook.exe` (or `cook`), used instead whenever it exists |

License: MIT.

## 3. Concepts and rules

### Projects
- **Fields:** a name, a color, a Markdown notes page, and a place in the sidebar order that you set by dragging. A name can't be empty, but two projects may share one.
- **Color:** one of 12 fixed palette colors, assigned in rotation and changeable. There is no free color picker, so every color stays readable in both themes and distinct from the others.
- **Creating:** typing a name in the quick switcher that matches nothing offers to create the project on the spot.
- **Archiving:** hides the project from the switcher and the main sidebar list. It appears under a collapsed "Archived" group instead. Its time still counts in Stats, and it can be unarchived. Archiving stops a timer running on the project, under the 1-minute rule, and no timer can run on an archived project.
- **Deleting:** only possible once the project is archived, from the Archived list or its page, after a confirmation that states what goes, for example "This permanently deletes 47 entries (31 h)". The project's tasks and entries are deleted with it.

### Tasks
- A flat checklist inside a project. Each task has a title, an optional estimate, and a state of todo or done.
- No subtasks, due dates, priorities or labels.
- "In progress" is not a stored state. It just means the timer is running on that task.
- You order tasks by dragging. Done tasks collapse into a "Done" section that shows when each was finished and how long it took. A done task can be reopened.
- Time spent is the sum of the task's entries, shown against the estimate when there is one: `2h 10m / 3h`. Estimates can be typed as `90m`, `1h30m` or `1.5h`. A bare number means hours (`2`, `1.5`), and a comma works as the decimal point (`1,5h`).
- Deleting a task keeps its time entries. They lose the task link and stay in the project.

### Time entries
- **Fields:** a project (required), a task (optional), a start, an end (empty while running), and an optional one-line note.
- **One timer at a time.** Starting a new one stops the current one.
- **No overlaps.** No two entries can share any time. Dragging in the calendar stops at the neighboring entries, and a typed edit that would overlap is rejected with a message.
- **No accidental entries.** An entry shorter than 1 minute is thrown away when stopped, and a typed or dragged entry that short is rejected with a message.
- **No future entries.** An entry can't start or end after now.
- **Storage:** times are stored to the second in UTC and shown as h:mm in local time.
- **The running timer** is the one entry with no end. It is just a saved start time, so crashes and reboots never lose it.
- **Notes:** the running timer's note can be edited at any time, in the main window or the switcher, and afterwards on the entry. There is no prompt when you stop.

### Notes
- Each project has one Markdown page, edited as plain text with light highlighting for headings, lists and checkboxes.
- No preview mode, images or attachments.
- Notes save automatically about 1 s after you stop typing, and when the window closes. There is no save button.
- The project's **Log** tab lists all its entries and their notes, grouped by day. That works as an automatic work diary.

### Days and weeks
- Weeks start on Monday, with Sunday as a setting. Times use the 24-hour clock, with 12-hour as a setting.
- A "day starts at" setting (default 00:00) lets late-night work count toward the previous day.
- An entry that crosses the day boundary is stored as one entry. It is split only for display and for per-day totals.

## 4. Features (v1)

### 4.1 Background and tray
- Closing the window never stops the timer. The app keeps running in the tray, and you quit only from the tray menu.
- Only one copy runs at a time. Running `cook` again just shows the window.
- **Tray icon:** a frying pan seen from above, tinted with the running project's color, and grey when nothing is running.
- **Tooltip:** `Webapp · Fix login · 1:23`, or "No timer running".
- **Left-click** opens the window.
- **Right-click** menu:
  - the running timer, with **Stop**
  - the last 5 projects, so one click starts one
  - **Open**
  - **Quit**
- **Start with Windows/Ubuntu:** a setting. When on, the app starts in the tray only.

### 4.2 Quick switcher
- **Opening it:** the global hotkey `Ctrl+Alt+Space` (changeable), `Ctrl+K` in the main window, or `cook switch`.
- **Where it appears:** a borderless, always-on-top popup at the top center of whichever monitor the mouse is on.
- **Top line:** the current timer (project · task · elapsed) and its note field. `Tab` moves to the note field.
- **The list:**
  - The first item is **Stop** while a timer runs, or **Resume \<last project / task\>** when stopped.
  - Below that come projects and their open tasks, most recently used first.
  - Typing filters loosely: `web log` matches **Webapp › Fix login**.
- **Keys:** `↑` and `↓` move the selection. `Enter` runs the selected item. Text that matches nothing offers **Create project "…"**. `Esc` or clicking outside closes the popup.

### 4.3 Idle and away detection
- Detection runs only while a timer is running.
- **Idle:** no keyboard or mouse input for the threshold (default 15 min, set in settings, 0 turns it off). The idle time starts at your last input.
- **Away:** the PC slept, shut down, or Cook wasn't running. Cook detects this from a gap in its "last seen" time, which it saves once a minute while a timer runs, and from jumps in the clock between checks. The same threshold applies.
- **When you come back** (your first input after being idle, or a wake or startup after being away), a small popup shows "You were idle from 14:05 to 14:47 (42 min)" or "Cook wasn't running from 18:02 to 09:14", with three buttons:
  - **Discard and continue** is the default, chosen with `Enter`. The entry ends at the start of the idle time, and a new entry with the same project, task and note starts at the moment you came back.
  - **Discard and stop** ends the entry at the start of the idle time.
  - **Keep** changes nothing.
- The popup waits until you answer. Meanwhile the timer shows "idle since 14:05".
- There is no special case for meetings or videos. You click Keep, or fix it in the calendar afterwards.

### 4.4 Main window

```
┌───────────────┬──────────────────────────────────┐
│ ● Webapp      │  Webapp      12h week · 140h all │
│   Fix login   │  [Notes] [Tasks] [Log]           │
│   01:23:45 ■  │                                  │
│───────────────│                                  │
│ Day           │                                  │
│ Week          │                                  │
│ Stats         │                                  │
│───────────────│                                  │
│ ● Webapp  12h │                                  │
│ ● Thesis   6h │                                  │
│ + New project │                                  │
│ ▸ Archived    │                                  │
└───────────────┴──────────────────────────────────┘
```

- The sidebar shows the running timer, with its project, task, elapsed time and a stop button. Below that are the Day, Week and Stats links, then the projects with their hours this week, in the order you set.
- The window remembers its size and position.
- **Themes:** dark by default, plus a light theme and "follow system".

### 4.5 Day view
- Opens on today. `←` and `→` move to other days, and `T` jumps back to today.
- Shows a timeline strip for the day, the list of entries (time range, project, task, note, duration), the day total, totals per project, and the tasks finished that day.
- Clicking an entry edits it, using the same popup as the Week view.

### 4.6 Week view (calendar)
- **Layout:** seven columns, each running from "day starts at" for 24 hours and scrolled to the working hours on open. Each column shows its day total, and the header shows the week total. A day when the clocks change is 23 or 25 hours long and is drawn that much shorter or longer, with its working hours lined up with the other days and the change marked.
- **Entries** appear as blocks in the project's color, with the task and note shown when there is room.
- **Editing:**
  - Drag across empty space to create an entry. A popup asks for the project or task (same search as the switcher) and a note.
  - Drag a block to move it, or drag its top or bottom edge to resize it.
  - Times snap to 5 minutes. Hold `Alt` for exact times.
  - Typed times belong to the entry's day. An end before the start means the next day.
- **Click a block** to edit its project, task, note, start and end, or to delete it.
- **The running entry** appears as a growing block. Its start can be moved, but not its end.
- **Undo and redo** (`Ctrl+Z` / `Ctrl+Shift+Z` or `Ctrl+Y`) cover all entry edits, including deletes. An undo puts back what that edit changed; if the other process has changed the same thing since, it's refused. The undo history lasts while the window is open, which is a consequence of 7.1.

### 4.7 Project page
- **Header:** the name, color, hours this week and hours all time. A menu there offers rename, change color, archive and delete.
- **Tabs:** Notes, Tasks, and Log.

### 4.8 Stats
- **Time range:** Day, Week, Month, Year or Custom, with `←` and `→` to move between periods.
- **Totals:** total time and the daily average for the range. The average divides by the range's days up to today: days without time count, days still ahead don't.
- **Per project:** a bar for each project, with hours and percentage.
- **Per day:** daily bars split into project colors.
- **Heatmap:** one square per day for the year. Clicking a day opens it in Day view.
- **Top tasks:** the tasks with the most time in the range.
- Clicking a project narrows the whole screen to that project.

### 4.9 Settings
- Hotkey
- Idle threshold in minutes, where 0 turns it off
- Day starts at
- Start with Windows/Ubuntu
- Theme: dark, light or system
- Week starts on Monday or Sunday
- 24-hour or 12-hour clock
- **Open data folder** and **Back up now** buttons

The app is English only, so there's no language setting.

### 4.10 Backups
- Once a day, the background process copies the database to `backups/cook-YYYY-MM-DD.db` using SQLite's `VACUUM INTO`, which is safe while the app is running. It keeps the newest 14.
- To restore, you quit Cook and copy a backup over `cook.db`. The README explains this.

### 4.11 First launch
- There is no setup wizard. The app creates the data folder and opens the main window, empty except for the message "Create your first project, or press `Ctrl+Alt+Space` anywhere".
- On Ubuntu versions without hotkey support through the portal, the message is a tip instead: add a custom shortcut in Settings → Keyboard that runs `cook switch`, with a copy button for the command.

### 4.12 Keyboard shortcuts (main window)

| Key | Action |
|---|---|
| `Ctrl+K` | Open the switcher |
| `Ctrl+1` / `Ctrl+2` / `Ctrl+3` | Day / Week / Stats |
| `←` / `→` | Previous or next day, week or range |
| `T` | Jump to today |
| `Ctrl+N` | New project (on the Tasks tab: new task) |
| `Ctrl+Z` / `Ctrl+Shift+Z` or `Ctrl+Y` | Undo / redo |
| `Delete` | Delete the selected entry (undoable) |
| `Esc` | Close the popup or switcher |

Single-key shortcuts do nothing while you're typing in a text field.

### 4.13 Command line

| Command | What it does |
|---|---|
| `cook` | Starts the background process if it isn't running, then opens the main window |
| `cook switch` | Opens the quick switcher (on Ubuntu, bind this to a shortcut when the portal isn't available) |
| `cook toggle` | Stops the running timer, or resumes the last one |
| `cook --demo` | Demo mode (4.14) |
| `cook --install` / `cook --uninstall` | Ubuntu only: adds or removes the app menu entry and icon |

### 4.14 Demo mode
`cook --demo` runs a separate instance with a temporary data folder. It never touches your real data and doesn't clash with a real instance that's already running. The data is made up: projects, tasks, notes and about 6 weeks of realistic entries. Everything is deleted when you quit. It's used for the README screenshots and for testing by hand.

## 5. Not in v1

**Later**
- Weekly goals per project, with a progress bar
- Streaks, and "when do you usually work" stats such as average start and finish times and session lengths
- CSV/JSON export
- A notification when a timer has been running for 4+ hours
- A reminder when you're using the computer but no timer is running
- Sync between machines, and a phone app. The schema is ready for both (7.3).

**Dropped**
- The one-line quick-add syntax. Dragging in the calendar covers adding past time.
- Importing from Toggl.

**Not planned**
- Accounts, cloud, teams, clients, tags, billing and invoicing, integrations
- Telemetry, update checks, or any network access
- Automatic tracking of the active window, Pomodoro, languages other than English
- Installers, auto-updaters, and .deb/Snap/Flatpak packages

## 6. Performance budgets

These numbers are measured, not guessed, and they go into the README along with how they were measured.

| What | Budget |
|---|---|
| `cook.exe` size | ≤ 10 MB. The release build fails above this. |
| RAM with the window closed (background only) | ≤ 10 MB, aiming for about 5 MB |
| RAM with the window open | ≤ 40 MB |
| CPU when idle | ~0%. No wake-ups while no timer runs, and at most one check every 30 s while one does. |
| Hotkey to switcher visible | ≤ 300 ms median (integrated GPU, warm file cache). The first press after boot can take 1–2 s while the GPU driver loads. |
| Any screen with 10 years of data | No visible delay (queries under 10 ms) |

RAM means private memory: the "Memory (private working set)" column in Task Manager on Windows, and private resident memory (USS) on Linux.

## 7. Architecture

### 7.1 Two processes, one executable

1. **Background process** (`cook`). It's always running and owns the tray icon, the global hotkey, idle and away detection, the "last seen" heartbeat, backups, the single-instance lock and the local message channel (IPC) to the other process. It uses no GUI toolkit and no GPU, and spends its time waiting on OS events.
2. **Window process** (`cook --ui`). The background process starts it on demand for the main window, the switcher or the idle popup. It's built with egui. At most one exists at a time; if it's already running, the background process forwards new requests to it. **It exits when its last window closes**, so all of its memory goes back to the OS. Exiting the process is the only reliable way to free the memory a GPU driver holds.

How the two processes cooperate:
- Both open the same SQLite database, with write-ahead logging (WAL) and a busy timeout so they can share it.
- Either process can change the data: the tray menu writes from the background process, the switcher from the window process. Each one writes in a transaction and then tells the other process "data changed".
- The IPC runs over a named pipe on Windows and a Unix socket in `$XDG_RUNTIME_DIR` on Linux. It carries only small commands: show window, open switcher, data changed, quit. **The database is the single source of truth.**
- The window repaints only on input, or once a second while a running timer is on screen.

### 7.2 Repository layout

```
just-let-me-cook/
├─ Cargo.toml             workspace
├─ crates/
│  ├─ core/               data model, rules, stats, migrations: no UI, no OS code
│  └─ cook/               the executable: background, window process, platform glue
│     └─ src/platform/    windows.rs, linux.rs
├─ assets/                icon (SVG source plus generated .ico/.png)
├─ docs/screenshots/
├─ .github/workflows/     ci.yml, release.yml
├─ README.md  SPEC.md  LICENSE
```

`core` is the part that a future sync feature or phone app would reuse.

### 7.3 Data storage

All data lives in one SQLite file, `cook.db`, in the data folder, plus `backups/`. The data folder is the one from section 2. To run Cook portably, for example from another drive, create an empty `cook-data` folder next to `cook.exe`: Cook then keeps everything there. Cook never creates that folder itself, so a copy of `cook.exe` without one uses the usual folder. The schema is sync-ready from day one:
- IDs are UUIDv7.
- Every row has an `updated_at` time in milliseconds.
- Deleted rows stay as tombstones with `deleted_at` set and their content cleared.

Schema upgrades are numbered migrations, tracked with `PRAGMA user_version`.

```sql
CREATE TABLE projects (
  id          TEXT PRIMARY KEY,         -- UUIDv7
  name        TEXT NOT NULL,
  color       INTEGER NOT NULL,         -- index into the 12-color palette
  notes       TEXT NOT NULL DEFAULT '', -- Markdown
  sort_order  INTEGER NOT NULL,         -- sidebar position
  archived_at INTEGER,                  -- NULL = active
  created_at  INTEGER NOT NULL,         -- Unix seconds, UTC
  updated_at  INTEGER NOT NULL,         -- Unix milliseconds
  deleted_at  INTEGER                   -- tombstone
);

CREATE TABLE tasks (
  id            TEXT PRIMARY KEY,
  project_id    TEXT NOT NULL REFERENCES projects(id),
  title         TEXT NOT NULL,
  estimate_secs INTEGER,
  sort_order    INTEGER NOT NULL,
  done_at       INTEGER,                -- NULL = todo
  created_at    INTEGER NOT NULL,
  updated_at    INTEGER NOT NULL,
  deleted_at    INTEGER
);
CREATE INDEX tasks_by_project ON tasks(project_id);

CREATE TABLE entries (
  id         TEXT PRIMARY KEY,
  project_id TEXT NOT NULL REFERENCES projects(id),
  task_id    TEXT REFERENCES tasks(id),
  started_at INTEGER NOT NULL,          -- Unix seconds, UTC
  ended_at   INTEGER,                   -- NULL = running
  note       TEXT NOT NULL DEFAULT '',
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  deleted_at INTEGER
);
-- At most one running entry.
CREATE UNIQUE INDEX one_running ON entries((ended_at IS NULL))
  WHERE ended_at IS NULL AND deleted_at IS NULL;
-- These cover everything the screens read and skip tombstones, so a query
-- never touches the table rows. That keeps 10 years of entries under 10 ms
-- (section 6).
CREATE INDEX entries_by_time ON entries(started_at, ended_at, project_id, task_id)
  WHERE deleted_at IS NULL;
CREATE INDEX entries_by_project ON entries(project_id, started_at, ended_at, task_id)
  WHERE deleted_at IS NULL;
CREATE INDEX entries_by_task ON entries(task_id, started_at, ended_at)
  WHERE deleted_at IS NULL;

CREATE TABLE settings  (key TEXT PRIMARY KEY, value TEXT NOT NULL); -- user settings
CREATE TABLE app_state (key TEXT PRIMARY KEY, value TEXT NOT NULL); -- last_seen, last_backup, idle_question, hotkey_unavailable, main_window (window position): local, never synced
```

Rules that the schema can't enforce, such as no overlaps and the 1-minute minimum, live in `core` and are covered by tests.

### 7.4 Platform integration

| | Windows | Ubuntu (GNOME, Wayland) |
|---|---|---|
| Tray icon | `Shell_NotifyIcon` | StatusNotifierItem over D-Bus. Ubuntu's AppIndicator extension is on by default. |
| Global hotkey | `RegisterHotKey` | XDG GlobalShortcuts portal where supported (newer GNOME). Otherwise a custom shortcut that runs `cook switch`. |
| Idle time | `GetLastInputInfo` | GNOME's idle monitor over D-Bus (`org.gnome.Mutter.IdleMonitor`) |
| Sleep and shutdown | gap in the heartbeat, plus clock jumps | same |
| Single instance and IPC | named pipe | Unix socket in `$XDG_RUNTIME_DIR` |
| Start with OS | `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` | `~/.config/autostart/just-let-me-cook.desktop` |
| App menu entry | none (portable `.exe`) | `cook --install` writes a `.desktop` file and the icon |

### 7.5 Crates to try (confirmed during the build; fewer is better)

- `eframe` / `egui` with the **glow** (OpenGL) backend, which is lighter than wgpu
- `rusqlite`, with SQLite bundled and built without the extensions Cook doesn't use (full-text search, R-tree, JSON, extension loading and others; see `.cargo/config.toml`)
- `uuid` (v7)
- `jiff` for time zones, chosen over `chrono` in step 1: it resolves daylight saving gaps and repeated hours itself
- `windows`, for the Win32 calls listed above
- `zbus` for D-Bus on Linux (tray, idle, portal), or `ksni` / `ashpd` if they save real work

The interface uses the system's UI font (Segoe UI on Windows, Ubuntu on Ubuntu), memory-mapped from the OS, instead of egui's default font set, to keep the size under control.

The release build profile: `opt-level = "s"`, `lto = "fat"`, `codegen-units = 1`, `panic = "abort"`, `strip = true`.

## 8. Distribution and the README

### Releases
- **On every push:** GitHub Actions checks formatting, runs clippy (the Rust linter) and runs the tests, on both Windows and Ubuntu.
- **On a version tag** (`v*`): it builds `cook.exe` and a Linux binary, checks the `cook.exe` size limit, and attaches both to a GitHub Release. The Linux binary is built on an older Ubuntu runner so it also runs on older Ubuntu versions.
- The Windows `.exe` isn't signed, so Windows shows "Windows protected your PC" on first run. The README explains clicking *More info → Run anyway*.

### The README
It stays roughly one screen and doesn't name other products. In order:
1. Name, a one-line pitch, and the hero screenshot (Week view)
2. A short paragraph on the frustration: a stopwatch shouldn't need 600 MB of RAM, an account and a subscription
3. About 8 feature bullets, plus screenshots of the Day view, Stats and the switcher (dark theme, taken from demo mode)
4. The measured numbers from section 6, and how they were measured
5. Download and first run: the Windows warning, and setting up the hotkey on Ubuntu
6. Building from source, where the data lives, and backup and restore
7. A closing note: opinionated on purpose. Bug reports are welcome, and feature requests may be declined to keep it simple.

## 9. Testing

- `core` gets automated tests for:
  - the overlap rules
  - the 1-minute minimum
  - splitting off idle and away time
  - day boundaries, including the "day starts at" setting and daylight saving changes
  - the stats math
  - schema upgrades between versions
- The interface is tested by hand in demo mode.
- CI runs the tests on Windows and Ubuntu on every push.
- The release build fails if `cook.exe` is over 10 MB.

## 10. Build order

0. **Feasibility test on Windows.** A tray process with a hotkey starts an empty egui window process. Measure RAM with the window closed and open, and the time from hotkey to visible window, against the budgets in section 6. This confirms the design before anything else gets built on it.
1. **Core:** schema, migrations, entry rules, idle and away splitting, day-boundary splitting, stats queries, and tests.
2. **Background process on Windows:** single instance, IPC, tray icon and menu, hotkey, idle and away detection, heartbeat, backups, and the command line.
3. **Window process:** the main window, sidebar, projects, tasks, notes, and the Day view.
4. **Week calendar** with editing, plus undo and redo.
5. **Quick switcher and idle popup.**
6. **Stats and heatmaps.**
7. **Finishing:** settings, start with OS, first launch, demo mode, and the icon.
8. **Ubuntu:** tray icon, hotkey through the portal plus the fallback, GNOME idle time, and `--install`.
9. **Release:** CI workflows, the size check, measured numbers, screenshots, and the README.

**v1 is done** when everything in section 4 works on Windows and Ubuntu, the budgets in section 6 are met and measured, and the README with screenshots is ready to publish.

## 11. Risks and open points

- **RAM with the window open (≤ 40 MB)** depends on how much memory the OpenGL driver takes. Step 0 measured 15–21 MB on an Intel UHD 620: about 10 MB of that is the driver, and capping egui's font atlas at 2048 px saves about 5 MB (`docs/step0-results.md`). A window process that keeps the main window open while the switcher opens many times over it still needs a soak test in step 5. Step 0 saw it grow to about 33 MB over five openings.
- **Hotkey to switcher** includes starting a process and creating a window. Step 0 measured about 250 ms median on an Intel UHD 620, most of it the OpenGL driver starting, so the budget was relaxed from 200 ms to 300 ms median (`docs/step0-results.md`). The fallback is still keeping the switcher started and hidden, which costs memory.
- **The Ubuntu hotkey** depends on the GNOME version, and your Ubuntu version isn't known yet, so both paths get built and the fallback is documented.
- **Undo history** is lost when the window closes. That's an accepted consequence of creating the window on demand.
