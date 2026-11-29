# Step 7 plan: settings, start with Windows, first launch, demo mode, the icon

Written on 2026-11-28, after step 5. This is step 7 from SPEC.md section
10: "Finishing: settings, start with OS, first launch, demo mode, and the
icon", Windows only (Ubuntu's share is step 8). It comes before step 6
(stats), as `docs/step5-plan.md` proposed: Settings and start with Windows
matter every day. After this step the hotkey is set in Settings instead of
with the developer tool, and Cook starts with Windows instead of by hand.

The rules come from SPEC.md 4.1 (the tray icon, start with Windows), 4.9
(settings), 4.11 (first launch), 4.13 (`cook --demo`), 4.14 (demo mode),
7.2 (`assets/`) and 7.4 (the `Run` key). Steps 3–5's decisions are
confirmed, or count as accepted; the plan assumes them.

## What gets built

### 1. The Settings screen (SPEC.md 4.9)
- **Where**: a **Settings** row at the bottom of the sidebar, under the projects (Decision 1). It opens in the main area, like Day, Week and Stats.
- **One row per setting**, in SPEC.md 4.9's order, each applied as soon as it's changed (Decision 4): no Save button.
  - **Hotkey**: the current one (`Ctrl+Alt+Space`) and **Change**. Change waits for a key combination, saves it, and the background process registers it on its next "changed"; `Esc` cancels (Decision 2). A combination another program owns is said in the row ("…is used by another program. Choose another."), from `app_state.hotkey_unavailable`, which the background process now tells the window about. Letters, digits and Space need two or more of Ctrl, Alt, Shift and Win; an F key can be used alone (Decision 3).
  - **Idle after** `15` minutes, 0 turns it off (0–999).
  - **Day starts at** `00:00`, typed like the entry popup's times (`4`, `4:30`, `430`, `4am`) and shown in the clock setting's format.
  - **Start with Windows**: a checkbox (see 2).
  - **Theme**: Dark, Light, System, applied at once to the open windows (Decision 5).
  - **Week starts on** Monday or Sunday; **Clock** 24-hour or 12-hour.
  - **Data folder**: its path, **Open data folder** (Explorer) and **Back up now** (today's backup, on a thread, Decision 10), with what happened ("Saved backups\cook-2026-11-28.db").
- A wrong value (`25:00`, `abc` minutes) is said under the field and not saved; the field goes back to the saved value with `Esc`.

### 2. Start with Windows (SPEC.md 4.1, 7.4)
- The setting is kept in line with a value in `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`: `JustLetMeCook` = `"F:\Apps\JustLetMeCook\cook.exe" --tray`. `--tray` starts the background process only (it exists since step 2).
- **The background process owns it** (Decision 6): at its start and whenever the setting changes, it writes the value (with its own exe's path, so a moved `cook.exe` is put right at its next start) or removes it. It removes only a value that points at its own exe, so a second copy of Cook with the setting off doesn't undo the first one's.
- A `COOK_DATA_DIR` test instance uses `JustLetMeCook-dev-<hash>` (its pipe tag), so tests never touch the real value; the test scripts remove it afterwards. Demo mode never touches the registry.

### 3. First launch (SPEC.md 4.11)
- Already mostly there: the background process creates the data folder and `cook.db`, and the main window opens with "Create your first project, or press Ctrl+Alt+Space anywhere".
- New: when the hotkey is taken (as `Ctrl+Alt+Space` is on this PC), the message says so and links to Settings: "Create your first project with + New project. Ctrl+Alt+Space is used by another program: choose another hotkey in **Settings**." (Decision 13). The tray balloon about it shows only when no window is open, since Settings and this message say it otherwise (Decision 14).
- Checked from an empty folder: folder, database and `backups\` created, the main window and the message, in both themes.

### 4. Demo mode (SPEC.md 4.13, 4.14)
- `cook --demo` runs an instance of its own: data folder `cook-demo\` next to `cook.exe` (Decision 7), pipe names with a `-demo` tag (as test instances have `-dev-<hash>`), window titles and the tray tooltip saying "demo", and **Quit demo** in the tray menu. A second `cook --demo` shows the running demo's window.
- It doesn't clash with a real instance: other pipes, other data, **no global hotkey** (it would take your real one's; `Ctrl+K` in its window opens the switcher), no backups, no start with Windows (Decision 8).
- **The data** (Decision 9): about 6 weeks of made-up work up to today, from a fixed pattern relative to today (the same every run): 6 projects and one archived, tasks with estimates (some done), Markdown notes, weekday work with breaks and the odd evening or weekend, notes on some entries, and a timer running on Webapp › Fix login for 47 minutes. It's generated in memory and written as one file (`VACUUM INTO`), because ~250 single writes would take seconds on this HDD.
- **Quitting deletes the folder**, after the window process has exited and the database is closed. A folder left by a crash or a shutdown is wiped at the next `cook --demo`; only a folder with Cook's marker file (`demo.txt`) is ever deleted.

### 5. The icon (SPEC.md 4.1, 7.2)
- **The frying pan**, drawn in code (`src/icon.rs`, plain pixels): a round pan seen from above with a darker rim and a light sheen, its handle to the top right, thicker at the grip, with a hanging hole at 32 px and up. The tray uses it as today, tinted with the running project's color and grey when nothing runs.
- **The exe's icon**: the same pan in the palette's orange (Decision 11), at 16, 20, 24, 32, 40, 48, 64 and 256 px, embedded as an icon resource by a build script: `build.rs` draws the images, writes the `.ico` and a COFF object with the resource section itself, and links it into `cook.exe`. No resource compiler and no crate needed (Decision 12).
- **The windows** (main window, the idle popup) get the same icon in the title bar, taskbar and Alt+Tab, loaded from the exe's resource (crisp at every size, nothing decoded). The switcher has no title bar or taskbar button and stays as it is.
- `assets/`: `cook.ico` and `cook.png` (256 px), written by `cargo run -p cook --example icon`, for the README and step 8 (Decision 12).

## How it's built

As in steps 3–5: plain data and rules without egui in tested modules, the
screens on top, writes through `Action` and `data::apply`, one "changed" to
the background after each write (`ui/notifier.rs`), timed repaints only via
`ui/repaint.rs`, fixed `TextEdit::id`s for fields whose position can shift.

| File | What |
|---|---|
| `src/hotkey.rs` (new) | A hotkey as data: parse `Ctrl+Alt+Space`, write it back the same way, whether it can be one (Decision 3), its virtual-key code. `platform::parse_hotkey` moves here |
| `src/ui/settings.rs` (new) | Pure part: the form's state, reading the typed minutes and time, the recorder's rule (an egui key event → a hotkey or why not). The egui part: the screen |
| `src/autostart.rs` (new) | The `Run` value's name and command, and what to do at startup (write, remove, leave alone): pure, tested. The registry calls go in `platform` |
| `src/demo.rs` (new) | The demo folder (marker, wipe, remove) and the made-up data |
| `src/icon.rs` (new) | The pan's pixels (moved from `tray.rs` and redrawn); shared with `build.rs` |
| `build.rs`, `build/res.rs` (new) | The `.ico` (BMP images, a deflate-compressed PNG for 256 px) and the COFF resource object |
| `examples/icon.rs` (new) | Writes `assets/cook.ico` and `assets/cook.png` |
| `src/paths.rs` | The demo folder and its `-demo` tag |
| `src/background.rs` | Start with Windows, the hotkey's state told to the window, the balloon only without a window, demo mode |
| `src/main.rs`, `platform/windows.rs` | `--demo`; the registry; window icons; demo cleanup on quit |
| `src/ui/main_window.rs`, `sidebar.rs`, `data.rs`, `style.rs` | `View::Settings`, the Settings row, `Action::SaveSettings`, the live theme, the first-launch message |
| `src/ui/tour.rs`, `examples/dbtool.rs` | Settings scripts and labels; `set` for every setting, `state` showing them all |

`core` needs no changes: `Settings` already has every field, and the demo
data goes through its public API on an in-memory database.

## Tests

Unit tests, on in-memory databases with a frozen clock in CET where data is involved:
- **Hotkeys**: parsing and writing back (`ctrl + alt + space` → `Ctrl+Alt+Space`), the virtual-key codes, which are allowed (`Ctrl+Alt+K`, `F9`, `Shift+F9` yes; `Ctrl+K`, `Shift+K`, `K` no), and the recorder: an egui key event with its modifiers → `Ctrl+Alt+Shift+K`, `Esc` cancels, a key that can't be one (an arrow) or too few modifiers explained.
- **The form**: minutes `0`/`15`/`999` yes, `-1`/`1000`/`abc` no; day starts at `4`, `4:30`, `430`, `4am` → 04:30-style values, `25:00` no; each change through `Action::SaveSettings` and back from `core`.
- **Start with Windows**: the value name (real, test instance), the command (`"F:\Apps\JustLetMeCook\cook.exe" --tray`, quoted), and the startup rule: setting on → write if missing or pointing elsewhere; off → remove only our own.
- **Demo**: the folder rule (create, reuse one with the marker, refuse one without), and the data: projects, tasks and notes there, entries on most weekdays of the last 6 weeks, none overlapping or in the future, a timer running for 47 minutes, the same data on two runs for the same day.
- **The icon**: every size has the pan's color in the middle, the handle at the top right and clear corners; the `.ico` and the resource object are well-formed (headers, offsets, one image per size).

By hand, with the developer tour and the background process (no screen capture):
- **Screens** in both themes: Settings (and with a taken hotkey, recording, a wrong value, after Back up now), first launch on an empty folder, the demo's main window.
- **A click script** through every setting, then `dbtool state`: hotkey, idle minutes, day start, start with Windows, theme, week start, clock.
- **Settings taking effect in the background**: a new hotkey registered (the real key press opens the switcher; the old one doesn't), a taken one reported in Settings; the idle threshold read (trace mark) and 0 stopping the background's wake-ups; the theme switching live; start with Windows writing and removing the test instance's `Run` value.
- **Demo**: `cook --demo` next to a test instance, both working, the test instance's data unchanged, the demo folder gone after Quit.

## Budgets to re-measure

On the release build (`rel5`):
- **`cook.exe` ≤ 10 MB** (5.28 MB now; the icon adds ~50 KB).
- **RAM with the window open ≤ 40 MB**, the Settings screen included (the per-screen RAM tour); **background RAM** (2 MB now).
- **No repaints while idle** on the Settings screen (only the sidebar's clock, once a second, while a timer runs).
- **Hotkey latency** (`scripts/measure.ps1`, two runs, on a quieter PC than step 5's, after asking you), since step 5's 303 ms median was borderline.
- The demo's start (seeding and writing its file).

## Decisions to settle (with recommendations)

As before, any you don't answer counts as accepted.

1. **Settings is a row at the bottom of the sidebar**, not a fourth link with Day, Week and Stats, and without a shortcut. Recommended: it's opened rarely, and SPEC.md 4.4's sidebar stays as drawn.
2. **The hotkey is recorded, not typed**: Change, then press the combination; `Esc` cancels. Recommended: no syntax to know. Two limits: a combination another program already owns never reaches the window (Windows hands it to that program), so it can't be recorded, which the screen says; and egui doesn't report the Win key, so Win combinations can't be recorded (they're mostly Windows' own anyway).
3. **Which hotkeys are allowed**: a letter, digit or Space with two or more of Ctrl, Alt, Shift and Win; an F key alone or with any. Recommended, so a hotkey can't swallow normal typing or common shortcuts (`Ctrl+K`, `Shift+K`). A setting outside this rule (typed into the database) is refused like an unknown one. Step 2's rule allowed `Win+K`; it now needs a second modifier.
4. **Every setting applies as soon as it's changed**; the two text fields on `Enter` or when they lose the keyboard. Recommended: no Save button to forget.
5. **Theme changes apply live** to the open windows (one `ctx.set_theme`); a window process started later reads the setting as today. Recommended.
6. **The background process keeps the `Run` value in line with the setting**, at its start and when the setting changes, with its own path; it removes only a value pointing at itself. Recommended: one owner, and a moved `cook.exe` heals itself.
7. **The demo's data folder is `cook-demo` next to `cook.exe`** (for you `F:\Apps\JustLetMeCook\cook-demo`, on F:), with a marker file; `%TEMP%` only if the exe's folder can't be written to. Recommended, given the never-C: rule; SPEC.md 4.14 says "a temporary data folder" without saying where.
8. **Demo mode registers no global hotkey, makes no backups and can't change start with Windows**; its title, tooltip and Quit say "demo". Recommended: a demo that grabbed the hotkey would take it from your real instance (or lose it to it).
9. **The demo's data is made fresh at each start**, from a fixed pattern relative to today, with a timer running for 47 minutes. Recommended: the README screenshots repeat, and every run shows "today" and a running timer.
10. **Back up now writes today's daily backup** (replacing one from earlier today, so the 14 kept are still 14 days), on a thread. Recommended.
11. **The exe's icon is the tray's pan in the palette's orange.** Recommended: one drawing everywhere, and orange reads as "cooking". The alternative is the accent blue.
12. **The icon's source is code** (`src/icon.rs`, which the tray needs anyway to draw each project's color), not an SVG: `assets/` gets the generated `cook.ico` and `cook.png`, and the build embeds the icon without a resource compiler. Recommended. SPEC.md 7.2 says "SVG source plus generated .ico/.png".
13. **When the hotkey is taken, the first-launch message points to Settings.** Recommended.
14. **The tray balloon about a taken hotkey shows only when no window is open.** Recommended: otherwise it pops up on top of the Settings screen that already says it.
15. **`cook --help` lists `cook --tray`** ("start in the tray only, as at sign-in"), since it shows up in the `Run` value. Recommended.

## Done looks like

- Everything in SPEC.md 4.9, 4.11 and 4.14 and the step's share of 4.1 (the icon, start with Windows) works end to end on a real database: unit tests for the logic outside egui, the tour for the screens (both themes) and a click script checked with `dbtool state`, settings taking effect in the background, and `cook --demo` next to a test instance without touching it, deleting its data on quit.
- `cargo test` passes (except the known HDD test), `cargo clippy --all-targets` is clean (also with `--features tour`, and `cargo clippy --release -p cook`), `cargo +stable-x86_64-pc-windows-msvc fmt --all --check` passes.
- Budgets re-measured as above.
- `docs/step7-results.md` in the same shape as step 5's, with an updated "Using it daily". SPEC.md not edited without your OK; nothing committed.

## Lessons from steps 4 and 5 that apply

- **Fixed `TextEdit::id`s** for the two text fields: messages under them come and go.
- **Shortcuts must not eat the recorder's keys**: the main window's `Ctrl+K`, `Ctrl+1…3` and `Ctrl+N` are consumed before the screen draws, so they're off while recording.
- **Timed repaints only through `repaint.rs`**; the Settings screen needs none of its own (Back up now's thread asks for one frame when it's done).
- **Never touch instances you didn't start**: test instances get their own pipes (step 5), and now their own `Run` value; the scripts find their background process by PID. Release builds go to `rel5`.
- **Writes take 12–45 ms on this HDD** (360 ms for the first one to a fresh copy): Back up now and the demo's data stay off the UI thread or out of single writes.
