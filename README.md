# Just Let Me Cook!

A small, private time tracker that lives in the tray: one hotkey starts a timer, and a calendar shows where the time went.

![The Week view: a week of work as blocks in each project's color, with a timer running](docs/screenshots/week.png)

A stopwatch shouldn't need 600 MB of RAM, an account and a subscription. Just Let Me Cook! is one 5.5 MB program. It uses 2 MB of memory while it waits in the tray, keeps your data in a single file on your own disk, and never connects to the internet.

## What it does

- **One hotkey**: `Ctrl+Alt+Space` anywhere opens the switcher. Type a few letters of a project or task (`web log` finds *Webapp › Fix login*), press `Enter`, and the timer runs. A name that matches nothing creates the project.
- **Lives in the tray**, in the running project's color. Closing the window never stops the timer.
- **A week calendar**: drag across empty time to add an entry, drag a block to move or resize it, and undo any of it.
- **Projects with notes and tasks**: a Markdown page, a checklist with estimates (`2h 10m / 3h`), and a log of every entry and its note, which makes a work diary by itself.
- **Stats** for a day, week, month, year or any range: totals, time per project and per day, a year's heatmap, and the top tasks.
- **Notices when you're away**: after idle time at the keyboard, or with the PC asleep, it asks whether to keep that time or drop it.
- **Your data stays yours**: one SQLite file, a backup every day, no account, no telemetry, no network access at all.
- **Try it first**: `cook --demo` opens it on six weeks of made-up work and deletes all of it when you quit.

<p>
  <img src="docs/screenshots/day.png" width="33%" alt="The Day view: a day's entries, a timeline, time per project and the tasks finished that day">
  <img src="docs/screenshots/stats.png" width="33%" alt="Stats for a month: totals, bars per day in project colors, time per project, the year's heatmap and the top tasks">
  <img src="docs/screenshots/switcher.png" width="29%" alt="The switcher: the running timer and its note, Stop, and projects with their tasks">
</p>

## Light, and measured

| | Measured | Budget |
|---|---|---|
| `cook.exe` | 5.5 MB | 10 MB (the release build fails above it) |
| Memory with the window closed | 2.0 MB | 10 MB |
| Memory with the window open | 16 MB (Day view) to 30 MB (Stats over ten years) | 40 MB |
| CPU while idle | 0 ms in a minute; with a timer running, one check a minute | none |
| Hotkey to switcher on screen | 227 ms median | 300 ms |
| Stats on ten years of data | 1–2 ms for any range up to a year; 10–12 ms for all ten years at once | 10 ms |

Measured on a laptop with an Intel i5-8250U, its UHD 620 graphics, 8 GB of RAM and a hard disk, on Windows 10, with the release build and ten years of made-up data (14,565 entries). Memory is Task Manager's "Memory (private working set)". The window is a process of its own that exits when you close it, which is how the background stays at 2 MB. [`scripts/measure.ps1`](scripts/measure.ps1) presses the hotkey 20 times and times each press up to the switcher's first frame on screen; the first press after the PC starts can take a second or two while the graphics driver loads.

## Download and first run

For Windows 10 and 11, 64-bit: download `cook.exe` from [Releases](../../releases/latest) and run it. There's nothing to install. The exe isn't signed, so the first time Windows says "Windows protected your PC": click **More info**, then **Run anyway**.

The frying pan appears in the tray and the main window opens. Press `Ctrl+Alt+Space` anywhere, or `Ctrl+K` in the window, to start a timer. If another program already uses that hotkey, the window says so, and **Settings** (at the bottom of the sidebar) takes a new one; it also has **Start with Windows**. Closing the window keeps Cook in the tray; **Quit** is in the tray icon's menu.

An Ubuntu version (GNOME on Wayland) is in the works.

## Building from source

With [Rust](https://rustup.rs) 1.94 or newer and Visual Studio's C++ build tools (rustup offers them; SQLite is compiled from C):

```
cargo build --release
```

That makes `target\release\cook.exe`. `cargo test` runs the tests.

## Your data

Everything is in `%APPDATA%\JustLetMeCook\`: `cook.db` and the `backups` folder. To keep it next to the program instead, for example on a USB stick, create an empty folder called `cook-data` beside `cook.exe`; Cook uses it whenever it's there. **Open data folder** in Settings opens whichever is in use.

**Backups**: once a day Cook copies the database to `backups\cook-YYYY-MM-DD.db` and keeps the newest 14. **Back up now** in Settings makes one at once. To restore one, quit Cook from the tray, then copy the backup into the data folder as `cook.db`, replacing the old one (and delete `cook.db-wal` if it's still there).

## Opinionated on purpose

Cook does a few things and tries to do them well, and every feature has to earn its place. Bug reports are very welcome. Feature requests are welcome too, but may be declined to keep it simple. The whole design is in [SPEC.md](SPEC.md).

MIT licensed: see [LICENSE](LICENSE).
