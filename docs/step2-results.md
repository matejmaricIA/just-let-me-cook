# Step 2 results: the background process on Windows

Built on 2026-11-25. This is step 2 from SPEC.md section 10: single instance,
IPC, the tray icon and menu, the hotkey, idle and away detection, the
heartbeat, backups and the command line. `crates/cook` now uses `core`.
There's no real UI yet: the main window and the switcher still show step 0's
dummy data, and the idle popup is a bare placeholder so the feature can be
tried end to end (step 5 builds the real one).

## Verdict

| Budget (SPEC.md 6) | Measured (release build) | Verdict |
|---|---|---|
| `cook.exe` ≤ 10 MB | **5.24 MB** (5,491,712 bytes, 5,492,224 with the later portable folder): +1.21 MB over step 0's 4.03 MB, nearly all of it `core` | **Met** |
| Background RAM ≤ 10 MB, aim ~5 | **1.4 MB** with a fresh database, **2.0 MB** with 10 years of data (7.5 MB file), private working set. At most **2.5 MB** committed | **Met** |
| No wake-ups while no timer runs | **0 ms CPU, 0 wake-ups** in 60 s and in 120 s. One run had 2 in the first seconds after start: one-time messages, not a timer | **Met** |
| At most one check every 30 s while a timer runs | **One check a minute** (the heartbeat): 5 checks in 300 s, 0 ms CPU. With the user away past the threshold: **one check, then none** until the next input | **Met** |
| Tests | `cook` **21 pass**; `core` **82 of 83 pass** (step 1's 82 plus a backup test): one step 1 test fails on this PC's spinning disk (see Open issues). `cargo clippy --all-targets` is clean; `cook-core` and `cook` are rustfmt-clean | **Met, except that one test** |

## What was built

### Data folder and database
- `%APPDATA%\JustLetMeCook\` with `cook.db` and `backups/`, created on first run (`src/paths.rs`).
- **Portable:** if a `cook-data` folder exists next to `cook.exe`, Cook uses it instead (added after step 2 at the user's request, SPEC.md 2 and 7.3). Cook never creates it; a copy of `cook.exe` without one uses `%APPDATA%`. The name is specific so an unrelated `data` folder next to a downloaded exe is left alone.
- The background process opens it with `Db::open` and keeps one connection. If the folder or file can't be opened (a newer schema, or a full disk), it shows an error box and exits.
- `COOK_DATA_DIR` points an instance at another folder, for testing. That instance's pipe names get a `-dev` tag, so it never talks to a real one. Demo mode (step 7) can reuse this.

### Single instance and IPC (`src/ipc.rs`, `src/platform/windows.rs`)
The named pipe from step 0, unchanged in how it works: owning its first instance is the lock, a client writes one word and reads a one-byte reply. The commands:

| Command | From → to | Meaning |
|---|---|---|
| `main` | `cook`, tray → background → window | Show the main window |
| `switcher` | `cook switch`, hotkey → background → window | Open the switcher |
| `toggle` | `cook toggle` → background | Stop, or resume the last entry |
| `idle` | background → window | An idle question can be answered: show the popup |
| `changed` | either way | The sender wrote to the database: re-read it |
| `quit` | background → window | The app quits |

Every write is one `core` transaction. The background process sends `changed` to the window process after each of its writes (tray menu, toggle, idle state); the window process sends it to the background after its own (so far only the idle popup's answer). The background then re-reads settings, the running timer and the idle question, and brings the tray, the hotkey and idle detection in line. It keeps no state the database doesn't have.

### Tray (SPEC.md 4.1)
- **Tooltip:** `Webapp · Fix login · 1:23`, `Webapp · 1:23`, or "No timer running", with `core::format_clock`. While an idle question waits: `Webapp · Fix login · idle since 14:05`. Names over 40 characters are cut with "…". The text is refreshed when the mouse is over the icon, so the clock is current without a timer waking the process every minute.
- **Left-click** opens the main window (and the idle popup over it, if a question waits).
- **Right-click menu**, checked item by item with `MN_GETHMENU`:
  ```
  Webapp · Fix login · 0:00   (greyed)
  Stop
  ─────
  Admin
  R&D
  Reading
  Infra
  Client site
  ─────
  Open
  Quit
  ```
  The projects are the last 5 used, not archived, without the one already running; with fewer than 5 ever used, unused ones fill in, in sidebar order. One click starts a timer on the project (no task). With nothing running the top line is "No timer running" and Stop is gone. `&` in names is escaped.
- **Icon:** a placeholder pan seen from above with its handle to the top right, drawn in code at the small-icon size (`tray::icon_pixels`, 4×4 supersampled). It's in the running project's palette color, or grey with no timer. The real frying pan is step 7. A unit test builds the real `HICON` and checks it's 32-bit at `SM_CXSMICON`. The icon is added again after Explorer restarts.
- **Notifications** (tray balloons) for what has no window to show in: a taken hotkey, a failed backup, a refused tray action.
- The palette moved from `ui/style.rs` to `src/palette.rs`, so the background shares it without egui.

### Hotkey
- Registered from `settings().hotkey` (default `Ctrl+Alt+Space`), parsed as any of Ctrl, Alt, Shift and Win plus Space, a letter, a digit or F1–F24. `COOK_HOTKEY` still overrides it for testing.
- **A failed `RegisterHotKey` is reported:** a tray notification ("Ctrl+Alt+Space is already used by another program, so it can't open the quick switcher. You can still run "cook switch".") and `app_state.hotkey_unavailable = "Ctrl+Alt+Space"`, for the first-launch message (4.11) and Settings (step 7) to show. A hotkey that doesn't parse is reported the same way.
- Changing the setting re-registers it on the next `changed`. Checked: `Ctrl+Alt+Shift+F10` registered (`hotkey_unavailable` cleared), `Ctrl+Hyper+X` reported as invalid, `Ctrl+Alt+Space` reported as taken.

### Idle and away detection (SPEC.md 4.3; `src/idle.rs`, `src/background.rs`)
Only while a timer runs and the threshold (`settings().idle_minutes`) isn't 0. Three states:

| State | What wakes the process | Leaves it when |
|---|---|---|
| **Watching** | A timer, when the heartbeat is due (once a minute) or just after the threshold would be reached since the last input, but never twice within 30 s | A check finds no input for the threshold (`GetLastInputInfo`) |
| **Away** | Nothing. The question is saved with no "back" time; raw keyboard and mouse input is delivered to the hidden window (`RegisterRawInputDevices`, `RIDEV_INPUTSINK`), never read | The first input, or any user action (tray, hotkey, `cook`) |
| **Asking** | The heartbeat only | The window process applies the answer and sends `changed` |

- **Idle starts at the last input**, never before the entry's start.
- **Sleep:** the OS idle time keeps counting during sleep and hibernation, so after a wake the check finds the user idle since the last input before the PC slept. A resume message (`PBT_APMRESUMEAUTOMATIC`) runs a check at once and marks it as away time instead of idle time. So the wall clock jumping (a manual change, a DST switch, a sync) can't create idle time.
- **Cook wasn't running:** at startup, a running timer whose heartbeat is older than the threshold gives an away question from the heartbeat (or the entry's start, if later) to the start, asked straight away. A question still waiting from before is asked first; the away time behind it comes next.

**The request to the window process** (the popup UI is step 5):
- The question is saved in `app_state.idle_question` as `idle|away <entry id> <from> <back or ->`, in Unix seconds. The IPC command `idle` only says "show it". This keeps IPC data-free (SPEC.md 7.1), the question survives the window process closing, and both processes show the same thing.
- The window process shows the popup when it starts as the main window or as `--ui idle` with an answerable question, and on `idle`. The answer goes through `Db::resolve_idle`, then the question is cleared and the background gets `changed`. The placeholder popup's sentence comes from `Question::describe`: "You were idle from 14:05 to 14:47 (42 min)" or "Cook wasn't running from 18:02 to 09:14". Enter picks Discard and continue.
- Closing the popup without an answer leaves the question waiting; it comes back with the main window.

**What the timer shows meanwhile:** "idle since 14:05" (`idle::idle_since`, 24- or 12-hour clock from the settings) in place of the elapsed time, from the moment the threshold is reached until the answer. Now in the tray tooltip and menu; steps 3 and 5 use the same function for the sidebar and the switcher.

### Heartbeat
`Db::set_last_seen` once a minute while a timer runs and detection is on: at each Watching check, and when a timer starts. It pauses while the user is away, since the saved question already says when the absence began. It's also saved at Quit, on `PBT_APMSUSPEND` and on `WM_ENDSESSION`; the last two run inside the window procedure, on a connection of their own, because Windows may stop the process as soon as they return. Checked: both messages moved `last_seen` from 1,000 s ago to now.

### Backups (SPEC.md 4.10; `src/backup.rs`)
- `VACUUM INTO backups/cook-YYYY-MM-DD.db` once a day. It's written under a `.partial` name and then renamed, so a crash never leaves a broken file that looks like a backup. The newest 14 are kept; only files named exactly like a backup are ever deleted. `last_backup` (the date) is in `app_state`.
- There's no backup timer: it happens on the first wake of each day (startup, a data change, or a timer check). A day with no events also has no changes.
- A failure shows one notification and is retried an hour later, not on every wake.
- `core` gained `Db::backup_to(path)`: the connection is private to `core`, and the page cache is freed afterwards (`PRAGMA shrink_memory`), since a copy reads every page.

### Command line (SPEC.md 4.13; `src/main.rs`)
| Command | If the background isn't running | If it is |
|---|---|---|
| `cook` | becomes it, opens the main window | sends `main`, exits |
| `cook switch` | becomes it, opens the switcher | sends `switcher` |
| `cook toggle` | becomes it, toggles (no window) | sends `toggle` |
| `cook --tray` | becomes it, tray only (for start with Windows, step 7) | exits |
| `cook --help` | prints the usage to stdout if redirected, else to the terminal it came from, else a message box | |

**Toggle** stops the running timer, or resumes `Db::last_entry()` with its project, task and note (without the task if that was deleted since). Checked: stop kept the 5-minute entry, resume started Webapp › Fix login again. Unknown arguments print the usage and exit with 2. `--demo` and `--install` are steps 7 and 8.

### Developer tools
- `crates/cook/examples/dbtool.rs`: seeds, starts and stops timers, changes settings, back-dates the heartbeat or the running entry, answers the idle question the way the popup does, prints the state, and sends `changed` to a `COOK_DATA_DIR` instance. It's how the checks below drive the background before any window can edit data.
- `scripts/measure.ps1`: starts `cook --tray` on a scratch data folder (`-SeedDb` copies a database in), and adds the timer phase (`-TimerSeconds`, `-SimulateActiveUser`), heartbeat and check counts from the trace, and per-thread wake-ups.

## How it was checked

Unit tests cover the rules: the idle and away decisions and check timing, the question's storage and wording, backup retention, the tooltip and menu content, the hotkey parser, the command line, the IPC words and the icon. Then, by script against a `COOK_DATA_DIR` instance on this PC (the user was away, so the idle times were real). The one-off scripts are in `just-let-me-cook-target\step2\`, outside the repo; they drive `dbtool`, post the tray's window messages and read the menu with `MN_GETHMENU`.

| What | Result |
|---|---|
| First start | Folder, `cook.db` and today's backup created; `hotkey_unavailable = "Ctrl+Alt+Space"` |
| Restarts the same day | No second backup |
| Tray icon | Present (`Shell_NotifyIconGetRect`) |
| Timer started from outside + `changed` | Heartbeat saved at once |
| `cook toggle` twice | Stopped, then resumed with project and task |
| Idle, threshold 1 min | Question saved with no "back", input listening on; a zero-pixel mouse move set "back", listening off, `cook --ui idle` started; closing it kept the question; "Discard and continue" cut the entry and started a new one at the return |
| Cook not running for 12 min (threshold 10) | At start: an away question from the entry's start to the start, popup started; answered |
| Quit and restart while a question waited | The old question again, then the new away question (3 min) after it was answered |
| Suspend and shutdown messages | Heartbeat saved at once |
| Hotkey setting changes | Re-registered, reported when taken or invalid |
| Menu content | As shown above, with and without a timer |
| Release build: a free hotkey (`Ctrl+Alt+Shift+F9`), then `cook switch` and `cook` as second instances | Switcher, switcher and main window opened; Quit left no process |

Not checked by hand:
- **How the icon, tooltip, menu and notifications look.** Screen access wasn't granted for this session; the content was checked through the Win32 calls above. Worth one look.
- **Clicking menu items.** The actions are the same `core` calls as `toggle`, which were checked.
- **A real sleep and wake.** I didn't put the PC to sleep. The decision logic is unit-tested; the resume and suspend messages were sent by hand.
- **Explorer restarting** (the icon is added again on `TaskbarCreated`, as in step 0).

## Measurements

`scripts/measure.ps1 -BackgroundOnly` against the release build, on the step 0 machine (i5-8250U, Windows 10 22H2, 7.9 GB). The data folders were on F:, a spinning disk, because C: is full (see Open issues). Raw output is in `just-let-me-cook-target\release\step2-background-*.json`.

| Run | Background RAM (private WS) | No timer, idle | Timer running |
|---|---|---|---|
| Fresh database (dbtool seed), user away | 1.43 MB after start, 1.38 MB after 60 s | 60 s: 0 ms CPU, **0 context switches** | 180 s with the user away 25 min: 1 check, which found idle and saved the question; then **no wake-ups**. 9 context switches, all in two Windows thread-pool threads |
| Fresh database, simulated active user | 1.40 MB after start, 1.44 MB after the timer phase; 2.1–2.2 MB committed | 60 s from 2 s after start: 0 ms CPU, 2 context switches of our thread, right after start (see notes) | 300 s: **5 checks, 5 heartbeats**, 0 ms CPU, 66 context switches: 50 in our thread, 16 in two thread-pool threads |
| 10 years of data (14,565 entries, 7.5 MB), simulated active user | **1.93 MB** after start (that includes the day's first backup, a 7.5 MB copy), 0.66 MB after 120 s idle (Windows trimmed it), 0.84 MB after the timer phase; **2.45–2.51 MB committed** | 120 s from 30 s after start: 0 ms CPU, **0 context switches** | 300 s: **5 checks, 5 heartbeats**, 0 ms CPU, 34 context switches, all in our thread (~7 per heartbeat) |

Notes:
- **RAM** is the private working set (`PROCESS_MEMORY_COUNTERS_EX2.PrivateWorkingSetSize`), as in step 0; private commit is next to it. Step 0's background was 1.17 MB, so the database, `core` and the tray content add about 0.25 MB with a small database and 0.8 MB with ten years of data. Windows trims an idle process's working set on this 8 GB machine, which is why it can read below 1 MB later; commit (2.5 MB at most) is the upper bound.
- **Startup**, launch to ready, was 0.5–0.7 s with a fresh database and 1.7 s with 10 years of data, most of it the day's first backup (1.2 s for the 7.5 MB copy on the HDD).
- **The 2 context switches right after start** in one run: that idle phase began 2 s after launch, while the hotkey notification was still up; the shell's messages about it reach the hidden window. When the phase starts 30 s after launch there are none. Nothing in the process wakes on a timer while no timer runs.
- **Per heartbeat**, our thread wakes about 7–10 times: once for the timer, the rest are waits inside the SQLite write and its fsync on the HDD. CPU stays under one 15.6 ms accounting step over 5 minutes.
- **Wake-ups** are context switches per thread (`Win32_PerfRawData_PerfProc_Thread`). A context switch is a thread waking. Our code has one thread. The two extra threads start in `ntdll!TppWorkerThread`: Windows' thread pool, used by system DLLs (shell32 loads `windows.storage.dll`); they wait without a timeout and exit when the pool trims them.
- **CPU** is the process's CPU time, which Windows counts in 15.6 ms steps: 0 means less than one step over the whole phase.
- **Simulated active user:** a mouse move by zero pixels every 15 s from the script, so the threshold is never reached. Without it, a user away for 15 minutes stops the checks, as the first row shows.

## Deviations from SPEC.md

1. **Two more IPC commands** than 7.1 lists: `toggle` and `idle`. Both carry no data.
2. **Sleep is detected from the OS idle time** plus the resume message, not from "jumps in the clock between checks" (4.3, 7.4). The wall clock only matters for the startup heartbeat.
3. **The popup after a sleep comes at the first input after the wake**, not at the wake itself.
4. **`cook --tray`** isn't in 4.13: it starts in the tray only, for start with Windows (step 7) and the measurements. Plain `cook` now opens the main window on first start, as 4.13 says (step 0 didn't).
5. **The tooltip's clock updates when the mouse is over the icon**, not every minute, so a running timer costs no extra wake-ups.
6. **`core` gained `Db::backup_to`**, with a test (the backup is a full, consistent copy taken while the other handle writes, and it never overwrites a file).
7. **Placeholders:** the tray icon (step 7) and the idle popup (step 5).

## Decisions to confirm

As before: any you don't answer counts as accepted.

1. **`cook toggle` resumes the last entry with its note**, like "Discard and continue". Recommended: keep the note. The alternative is starting it with an empty note.
2. **The tray menu's projects** leave out the running one (it's the top line, with Stop) and archived ones; unused projects fill in to 5, in sidebar order. With nothing running the top line says "No timer running". Recommended: as built. (A "Resume …" item like the switcher's would duplicate `cook toggle` and the project list.)
3. **A taken or invalid hotkey** gets a tray notification at each start and `app_state.hotkey_unavailable`. Recommended: as built; step 7 adds "change it in Settings" to the text, and 4.11's first-launch message reads `hotkey_unavailable`.
4. **IPC and app state** (deviation 1): the idle question lives in `app_state.idle_question`, and `toggle` and `idle` are IPC commands. Recommended: add both commands to SPEC 7.1, and `idle_question` and `hotkey_unavailable` to the `app_state` comment in 7.3.
5. **Sleep detection** (deviations 2 and 3). Recommended: reword 4.3 to "Cook detects this from the OS idle time, which keeps counting while the PC sleeps, and from a gap in its last-seen time at startup", and the 7.4 row to "OS idle time and resume messages, plus the heartbeat at startup". And the popup "at your first input after a wake or a startup".
6. **`cook --tray`** (deviation 4). Recommended: list it in SPEC 4.13 as internal (used by start with Windows), and leave it out of `cook --help`.
7. **Backups without a timer**: the first wake of each day, one notification on failure, retried hourly. Recommended: as built.
8. **The heartbeat pauses while the user is away** and is also saved at Quit, suspend and shutdown. Recommended: as built.
9. **`COOK_DATA_DIR` and `dbtool`** stay as developer tools (like `COOK_HOTKEY` and `COOK_TRACE`). Recommended: keep; demo mode builds on `COOK_DATA_DIR`'s separate pipe names.

## Open issues

1. **C: was full (0 bytes free) during step 2.** All checks here used `COOK_DATA_DIR` on F:, and builds pointed `TEMP`/`TMP` at F: (`$env:TEMP = 'F:\Desktop\Programiranje\just-let-me-cook-target\tmp'`). Afterwards the user chose to keep everything on F:: Cook's data goes in a portable `cook-data` folder next to `cook.exe`, and Claude Code's folder for this project moved to `F:\Desktop\Programiranje\just-let-me-cook-claude` (a junction stays at the old path on C:).
2. **One `core` test fails on this PC's HDD:** `shared_file::concurrent_writers_wait_for_each_other_and_keep_the_rules`, with "database is locked", 10 of 10 runs. It passed in step 1 with the temp folder on C: (an SSD). Two threads write 40 times each in a tight loop, each commit with an fsync; on a spinning disk one writer starves the other past SQLite's 5 s busy timeout. The app never writes like that (a heartbeat a minute, plus user actions). Recommended: rerun with `TEMP` on the SSD once C: has room; if it should pass on HDDs too, make the test sleep briefly between writes rather than raise the busy timeout.
3. **Focus for the idle popup (step 5).** When the first input after being away starts the popup, the background didn't receive that input as a click or hotkey, so Windows may not let the popup take keyboard focus: it appears on top, but Enter could go to the window the user is typing in. Step 5 should not act on Enter until the popup has focus.
4. **Startup on a spinning disk:** a fresh database took ~2.4 s to create and ~0.9 s to back up in the debug build on F:, mostly fsyncs. On C: (SSD) this should be a fraction of that. Not a budget item, but worth re-measuring on the SSD.

## Reproducing

```powershell
. .\scripts\env-gnu.ps1
$env:TEMP = 'F:\Desktop\Programiranje\just-let-me-cook-target\tmp'; $env:TMP = $env:TEMP   # while C: is full
cargo test; cargo clippy --all-targets
cargo build --release; cargo build -p cook --example dbtool
cargo run --release -p cook-core --example perf -- --keep        # a 10-year database
$t = $env:CARGO_TARGET_DIR
.\scripts\measure.ps1 -BackgroundOnly -DbTool "$t\debug\examples\dbtool.exe" -TimerSeconds 300 -SimulateActiveUser
.\scripts\measure.ps1 -BackgroundOnly -SeedDb <the perf .db> -DbTool "$t\debug\examples\dbtool.exe" -SettleMs 30000 -IdleSeconds 120 -TimerSeconds 300 -SimulateActiveUser
```

By hand, with a test instance:

```powershell
$env:COOK_DATA_DIR = 'F:\scratch\cook-data'
& "$t\release\cook.exe" --tray
& "$t\debug\examples\dbtool.exe" seed
& "$t\debug\examples\dbtool.exe" start Webapp "Fix login"
& "$t\debug\examples\dbtool.exe" set idle_minutes 1      # then leave the PC for a minute
& "$t\debug\examples\dbtool.exe" state
```
