# Step 9 results: CI workflows, the size check, measured numbers, screenshots, the README

Built on 2026-11-29. This is step 9 from SPEC.md section 10, Windows side
only; Ubuntu (step 8) comes later and finishes it (see "For step 8"). The
plan was `docs/step9-plan.md`. Its 18 decisions are built as recommended,
and four more came up while building (see Decisions).

Every command in the workflows was first run here on this PC's GNU
toolchain. Then, at your word, the folder became a git repository and was
pushed to a private GitHub repository, `matejmaricIA/just-let-me-cook`
(commit `cc640f6`, with your GitHub noreply address). The first CI run
passed on both runners (see "The first CI run"). Then the version became
0.9.0 and `v0.9.0` was tagged: the release workflow made a draft release
with the MSVC `cook.exe`, which measures the same as the README's numbers
here (see "The first release"). On 29 November, at your word, the
repository was made public and v0.9.0 published as its latest release.

## Verdict

| | Measured | Verdict |
|---|---|---|
| `ci.yml`, `release.yml` (SPEC.md 8, 9) | Written and read through. Every command in them run here: fmt, the three clippy runs with `-D warnings`, the tests, the debug build and `check-exe.ps1`, the tag check with four tags, the release notes. On GitHub, `ci.yml`'s first run passed: Windows (MSVC) in 6.5 minutes, Ubuntu in 1; `release.yml` at `v0.9.0` passed and made the draft release | **Met** |
| The size check (SPEC.md 6, 9) | `scripts/check-exe.ps1` in `release.yml`: `cook.exe` **5.47 MB** (5,735,424 bytes) of 10 MB, its icon (8 images) and no Visual C++ runtime DLL. It rejects a 209 MB debug exe, an exe without the icon and one that needs the runtime. The released MSVC `cook.exe` (v0.9.0): **5.45 MB** (5,715,456 bytes), the icon, no runtime DLL | **Met** |
| Screenshots (SPEC.md 8) | `docs/screenshots/`: Week, Day, Stats and the switcher, dark theme, from `cook --demo` with the tour (`scripts/screenshots.ps1`), **236 KB** together; taken twice, the same both times apart from the running timer's seconds | **Met** |
| README (SPEC.md 8) | The seven parts in SPEC.md 8's order; no other products named; 67 lines of text; the numbers from this step's re-measure | **Met** |
| The numbers (SPEC.md 6) re-measured on a quiet PC, two runs each | Hotkey to switcher **227.0 ms** median over 20 presses; background **2.0 MB** and **0 ms** CPU idle; main window **16 MB**; Stats on ten years **29.7 MB** (peak **34.4 MB**); every Stats range up to a year **0.7–2.2 ms**, all ten years **9.9 / 11.8 ms** (see Measurements) | **Met**, all ten years at the budget's edge |
| Tests | `cook` **120 pass** (1 ignored: the perf test); `core` **82 of 83**, with the known HDD test skipped; clippy clean three ways with `-D warnings`; `cargo fmt --all --check` passes | **Met, except that one known test** |

## What was built

### `.github/workflows/ci.yml`: on every push
- **When**: a push to any branch, a pull request, and when `release.yml` calls it. Tags don't trigger it, so a release doesn't run it twice. A newer push to the same branch cancels the older run. Read-only permissions.
- **Rust**: the workspace's `rust-version` (1.94, so 1.94.1), read from `Cargo.toml` and installed with the runners' own `rustup` (Decision 1). The version is parsed so that a CRLF checkout on Windows leaves no `\r` in it. Every cargo command has `--locked`.
- **Ubuntu** (`ubuntu-latest`): `cargo fmt --all --check`, then clippy and the tests for `core` only (Decision 4: `cook` can't compile on Linux before step 8).
- **Windows** (`windows-latest`, MSVC, Decision 2): clippy `--workspace --all-targets`, `-p cook --all-targets --features tour`, and `-p cook --release`, each with `-D warnings` (Decision 5); `cargo test --workspace` with every test (Decision 6); `cargo build -p cook --bin cook` and `check-exe.ps1 -IconOnly` on it, the icon resource's first link by MSVC's linker (Decision 3).
- **Caching** with `Swatinem/rust-cache@v2` (Decision 7), the only third-party action. Checkout is `actions/checkout@v5`.

### `.github/workflows/release.yml`: on a `v*` tag
- **`tag`**: fails at once unless the tag is `v` + `Cargo.toml`'s version (Decision 9).
- **`checks`**: calls `ci.yml` (Decision 8).
- **`cook.exe`** (`windows-latest`, `contents: write` for this job only): `cargo build --release -p cook --locked`; `check-exe.ps1` (size, icon, runtime); then `gh release create` with `--draft`, the exe attached as `cook.exe` (Decision 11), the title "Just Let Me Cook! v…", and notes from a file: Windows 10/11 64-bit, nothing to install, the "Windows protected your PC" steps, and a table with the size and SHA-256. A tag with a hyphen (`v0.9.0-beta.1`) adds `--prerelease`.
- **No Linux job yet** (Decision 10); a comment at the top says what step 8 adds.

### `scripts/check-exe.ps1`
- Prints `cook.exe: 5,735,424 bytes (5.47 MB), within the limit of 10,485,760 bytes`, `icon: 8 images, 16 px, …, 256 px` and `runtime: no Visual C++ runtime DLLs needed`; exits 1 with a GitHub error annotation (on CI) if the exe is over 10 MB (`-MaxBytes`; skipped with `-IconOnly`), has no icon group 1 (or one naming a missing image), or names `vcruntime140` or `msvcp140` (Decision 19). The icon is read back with `LoadLibraryEx` and `FindResource`, as Windows reads it.

### `scripts/screenshots.ps1` and `docs/screenshots/`
- Starts `cook --demo` from a build with the tour (default: the debug `cook.exe` in `CARGO_TARGET_DIR`), with a tour script in the demo's window process, waits for its `ui_exit`, then sends Quit demo to that process's hidden window, which deletes the demo's folder. It refuses to start while any demo runs (all demos share one pipe name), and puts back the environment variables it changes. 20 seconds here.
- **The pictures** (Decisions 12, 21): `week.png` (this week, 84 KB), `day.png` (Tuesday 17 November, with "Release v2.3" finished, 57 KB), `stats.png` (November, 79 KB), all 1100 × 720; `switcher.png` (546 × 406, 21 KB).
- **The switcher** is drawn inside the main window by the tour (`embed on`, `Ctrl+K`) and cut out along its frame: the top left where the picture first differs from the same screen without it, the right and bottom edges where the frame's color runs 40 pixels along them (so its shadow and the text it darkens are left out), and the corners outside its 8-pixel radius transparent, their edge pixels in the frame's color (Decision 20). Checked on white and on a dark page: no trace of the window behind.
- **Encoding**: lossless PNG written by the script (.NET's deflate, no Python or other tools): RGB, or RGBA for the switcher. It tries the rows unfiltered and filtered row by row and keeps the smaller; for these flat interface colors unfiltered wins (82 KB against 98 KB for the Week view at the same level). `-Reuse` cuts the last run's raw pictures again.

### `README.md`
- In SPEC.md 8's order: the name, the pitch ("A small, private time tracker that lives in the tray: one hotkey starts a timer, and a calendar shows where the time went.") and the Week view; the frustration paragraph; eight feature bullets, then Day, Stats and the switcher in a row (33%, 33% and 29% wide, so they're the same height); the numbers as a table of measured against budget, with how they were measured; download and first run (the SmartScreen steps, the hotkey and what to do when it's taken, Settings, Start with Windows, Quit from the tray; Ubuntu "in the works", Decision 14); building from source; the data folder, the portable `cook-data` folder, backups and restoring one; the closing note and the license.
- It links only to `SPEC.md`, `LICENSE`, `scripts/measure.ps1` and the repository's Releases page (`../../releases/latest`, which works without knowing the owner's name).

### Smaller files
- `LICENSE`: MIT, "Copyright (c) 2026 the Just Let Me Cook! authors" (Decision 16).
- `.gitignore`: `/target/` and `/check/` (Decision 17).
- `.cargo/config.toml`: `+crt-static` for `x86_64-pc-windows-msvc` only (Decision 2); this PC's GNU builds are unchanged.

No code in `crates/` changed.

## How it was checked

| What | How | Result |
|---|---|---|
| The CI commands | Run here with the GNU toolchain (`step9\ci-local.log`): `cargo clippy --workspace --all-targets --locked -- -D warnings`, the same with `-p cook --features tour` and `-p cook --release`, `cargo test --workspace --locked -- --skip concurrent_writers`, `cargo build -p cook --bin cook --locked`, `cargo fmt --all --check`, `check-exe.ps1 -IconOnly` on the debug exe | All exit 0; 120 + 15 + 66 + 1 tests pass, the HDD test skipped; the debug exe has its icon |
| `check-exe.ps1` | The release `cook.exe`; with `-MaxBytes 5MB`; the 209 MB debug `cook.exe`; `dbtool.exe` (no icon); an installed Office tool that imports `vcruntime140.dll` and `msvcp140.dll` | Passes; fails over the limit; fails over 10 MB (passes with `-IconOnly`); fails "no icon"; fails "needs the Visual C++ runtime". Exit codes 0 and 1 as expected, also after an earlier failure (it ends with `exit 0`, since GitHub's PowerShell steps pass on `$LASTEXITCODE`) |
| The tag check | The `tag` job's shell lines with `v0.0.0`, `v0.0.1`, `0.0.0`, `v0.0.0-beta.1` against `version = "0.0.0"`, and the version parsing on `Cargo.toml` converted to CRLF | Only `v0.0.0` passes; the others name the expected tag. No `\r` in either version |
| The release notes | The step's PowerShell on the GNU `cook.exe`, tag `v0.9.0-beta.1` | The notes file as intended (size `5.47 MB (5,735,424 bytes)`, the SHA-256), `--prerelease` added |
| The workflows' YAML | Read through (no YAML parser on this PC): indentation, no tabs, `workflow_call`, `needs` on a called workflow, permissions per job, `shell: bash` where the steps are Bash on Windows | No problems found; both then ran as written (below) |
| `screenshots.ps1` | Two full runs, plus `-Reuse` while tuning the cut | See What was built; between the runs only the running timer's block and seconds differ (`week`: 1,317 pixels, `stats`: 106, `switcher`: 74, `day`: none). No `cook.exe` left running, the demo's folder gone both times |

### The first CI run

Pushed to the private `matejmaricIA/just-let-me-cook` on 29 November at
your word; `ci.yml`'s run 46273048039 on `cc640f6` **passed**, with no
warnings and no annotations. What it was to show, and what it showed:
1. **MSVC's linker takes the icon object** (step 7 open issue 4): the "Tests" step linked `cook`'s test executable with it, and "Build cook.exe and check its icon" printed `icon: 8 images, 16 px, … 256 px` for MSVC's debug `cook.exe` (32.7 MB; GNU's is 209 MB). The `rc.exe` fallback isn't needed. **Closed.**
2. **`+crt-static`** built with the proc-macro crates and SQLite's C code: `runtime: no Visual C++ runtime DLLs needed`.
3. **The Ubuntu job**: `cargo fmt --all --check` clean; `core` built with the runner's GCC; clippy clean; its tests 15 + 67 + 1 pass.
4. **`concurrent_writers` passes** on both runners (it fails only on this PC's HDD).
5. **Windows**: rustc 1.94.1 from `Cargo.toml`'s `rust-version`; the three clippy runs clean with `-D warnings`; `cook` 120 pass (1 ignored), `core` 15 + 67 + 1. 6.5 minutes without a cache; Ubuntu 1 minute.
6. **The runner images**: `windows-latest` is now `windows-2025-vs2026`, `ubuntu-latest` is `ubuntu-26.04`. For step 8's Linux release job on `ubuntu-22.04` (SPEC.md 8's "older Ubuntu runner"), check that GitHub still offers that image then.

### The first release (v0.9.0)

At your word: `version = "0.9.0"` in `Cargo.toml` (and the two workspace
entries in `Cargo.lock`; commit `5a79042`), then the annotated tag `v0.9.0`
pushed. `release.yml`'s run 46274229530 **passed** in 9 minutes: the `tag`
job ("Releasing 0.9.0"), the checks called from `ci.yml` (both green), and
the build job (fat LTO; 6.8 minutes in all). `check-exe.ps1` on the release `cook.exe`:
**5,715,456 bytes (5.45 MB)**, 20 KB smaller than this PC's GNU build, the
icon with 8 images, no Visual C++ runtime DLL. The draft "Just Let Me Cook!
v0.9.0" (not a pre-release) has `cook.exe` and the notes with its SHA-256
`837ebc7ed30bbabd384691dc8e9cfe9f2cd209cb0eaef33ed4cdae03cfe80c14`.

**The release exe, measured here** (Open issues 2): downloaded from the draft
with `gh release download` into `just-let-me-cook-target\step9\release-v0.9.0`
(SHA-256 as above, no mark of the web), then `measure.ps1` as in
Measurements, twice, and once more right after this PC's GNU build, to tell
the build from the PC's load:

| | Release (MSVC) runs 1 / 2 / 3 | GNU, just before run 3 | README (GNU, earlier) |
|---|---|---|---|
| PC during the run | 16–26% CPU, 950–1,200 MB free / the same / **1% CPU, 2 GB free** | 72% CPU, 250 MB free by its end | 5–8% CPU, 1.1–1.3 GB free |
| Hotkey → switcher, median (min–max) | 243.9 (208–670) / 269.4 (244–391) / **226.0 ms** (204–556) | 269.8 ms (255–425) | 227.0 ms |
| … our first UI pass, median | 3.9 / 4.2 / 3.9 ms | 4.6 ms | 3.9 ms |
| Switcher / main window RAM | 16.1 / 15.7–16.1 MB | 16.2 / 16.3 MB | 16.3–16.6 / 15.9–16.1 MB |
| Background after start / after 60 s, CPU | 2.05–2.10 / 2.00–2.05 MB, 0 ms | 2.05 / 2.00 MB, 0 ms | 2.0 MB, 0 ms |

Each build is as fast as the PC lets it be: on a quiet PC the release exe's
median is 226 ms, the README's 227; under load either build is 245–270 ms.
Our own part of a press and the memory are the same in both. So the README's
numbers stand for the release as they are, and its "5.5 MB" covers both
5.45 and 5.47 MB.

## Measurements

On the step 0 machine (i5-8250U, Intel UHD 620, Windows 10 22H2, 7.9 GB,
data on a spinning disk), after you said the PC was free, 15:06–15:14 on
29 November: `just-let-me-cook-target\step9\measure-all.ps1`, two runs of
each part. The release build is `rel5\release\cook.exe` (GNU, 5,735,424
bytes, unchanged since step 6; no code changed in this step) and
`rel5\cook-tour.exe` for the RAM tour, on copies of step 1's 10-year
database (14,565 entries, 53 projects, a running timer). 1,152 MB of RAM
was free at the start with the CPU 26% busy, then 1.1–1.3 GB free and
5–8% busy between the parts; 830–930 MB free during the query runs. RAM is
the private working set, as in steps 0–7. Raw output in `step9\`:
`measure-1|2.json` (and `.txt`, `.trace.log`), `ram-1|2.txt` and
`ram\run1|2\`, `perf-1|2.txt`, `measure-all.log`.

The README's table takes: 5.5 MB; 2.0 MB; 16 MB (the main window on the
Day view) to 30 MB (Stats over all ten years); 0 ms CPU idle; 227 ms; 1–2 ms
up to a year and 10–12 ms for all ten years. The line about a running
timer (one check and one heartbeat a minute) is step 7's `bg-ram.ps1`:
`measure.ps1` ran without its timer phase, as in step 7, and nothing on
that path changed.

### `scripts/measure.ps1`: hotkey latency, the switcher and the main window

`.\scripts\measure.ps1 -Exe rel5\release\cook.exe -Hotkey ctrl+alt+shift+f9
-SeedDb step2\cook-10y.db -TimerSeconds 0`, twice.

| | Run 1 | Run 2 | Step 7 |
|---|---|---|---|
| **Hotkey → switcher on screen** (composed), median (min–max), 10 presses | 251.4 ms (224.7–455.6) | **211.2 ms** (204.7–229.2) | 231.2 / 221.8 ms |
| … all 20 presses | **227.0 ms** median; 205–335 ms apart from run 1's first press (456 ms) | | 224.0 ms |
| … the steps, medians: spawn / process start / eframe and OpenGL / our first UI pass / paint and swap / compositor | 4.0 / 13.3 / 139.4 / **3.9** / 77.1 / 12.5 ms | 3.3 / 11.2 / 120.6 / **3.9** / 63.1 / 7.8 ms | 3.8–4.3 / 12.0–13.2 / 121–133 / 4.4–5.0 / 60–62 / 9–13 ms |
| Hotkey → switcher with the main window open, median | 61.4 ms | 52.4 ms | 57.6–68.7 ms |
| Switcher RAM, 2 s after it appears, median | 16.6 MB | 16.3 MB | 16.3 MB |
| Main window RAM (the Day view, 10 years of data) | 16.1 MB | 15.9 MB | 15.9 MB |
| Main window plus switcher, 5 openings, median (min–max) | 21.6 MB (19.5–23.7) | 21.7 MB (19.8–23.7) | 22.5, 23.0 MB |
| Background after start / after 60 s idle | 2.09 / 2.04 MB | 2.04 / 1.99 MB | 2.05 / 2.00 MB |
| … CPU in those 60 s; context switches | **0 ms**; 5 | **0 ms**; 4 | 15.6 and 0 ms |

Run 1 started with the CPU 26% busy, and its first press (456 ms) was the
first switcher after the PC had sat idle, as step 7's 904 ms first press;
SPEC.md 6 allows 1–2 s for the first after boot. Our own part of a press
(the first UI pass) is 3.9 ms; the rest is starting a process and OpenGL.

### RAM on the heaviest screen: Stats on ten years

`step9\ram.ps1` (step 6's tour, which repaints every frame while it acts,
so the high side of normal use), twice:

| Screen | Run 1 | Run 2 | Step 6 |
|---|---|---|---|
| Main window, the Day view after 1.5 s | 21.1 MB | 20.8 MB | 20.1–20.7 MB |
| Stats, this week / Month / Year | 26.2 / 26.3 / 26.0 MB | 26.0 / 26.3 / 25.8 MB | 25.9–27.7 MB |
| … hovering, narrowed | 26.0–27.3 MB | 26.1–27.4 MB | 25.9–28.4 MB |
| … **Custom over all ten years**, and 5 s later | **29.6 / 29.5 MB** | **29.6 / 29.7 MB** | 28.4–29.4 MB |
| … the light theme (switched live) / the Week view / Stats again | 32.8 / 32.7 / 32.6 MB | 32.3 / 33.1 / 33.2 MB | 30.5–34.1 MB |
| **Peak over all frames** | **33.1 MB** | **34.4 MB** | 33.3–34.1 MB |
| Stats with no timer | 25.7–26.3 MB | 25.5–26.3 MB | 25.8–26.5 MB |
| The window's own frames in 5 s on Stats: timer running / none | 5, 5 / 0, 0 | 5, 5 / 0, 0 | 5 / 0 |

No label was missed; no jump like step 6's before its Decision 20.

### Queries on ten years of data

`ui::perf_tests::screens_with_ten_years` in release, 101 runs of each,
twice (`COOK_PERF_DB` = the 10-year database):

| What | Run 1 median (min–max) | Run 2 median (min–max) | Step 6 (busy PC) |
|---|---|---|---|
| Stats: Day / Week / Month | 0.67 / 0.81 / 0.89 ms | 0.79 / 2.20 / 1.66 ms | 2.15 / 2.95 / 3.48 ms |
| Stats: Year / 8 years back / narrowed | 1.08 / 1.11 / 1.29 ms | 1.60 / 1.56 / 1.39 ms | 4.11 / 4.28 / 4.98 ms |
| **Stats: Custom, all ten years** | **9.89 ms** (9.50–13.81) | **11.80 ms** (9.83–27.62) | 34.13 ms (21.87–62.35) |
| … narrowed, from scratch / by a click on the screen | 18.88 / 6.27 ms | 18.55 / 5.01 ms | 36.98 / 14.22 ms |
| *its part:* `core`'s `Db::stats`, all ten years | 9.77 ms | 10.79 ms | 31.16 ms |
| Each frame, all ten years | 0.03 ms | 0.08 ms | 0.09 ms |
| The other screens: sidebar / Day view / project page / switcher | 0.19 / 0.51 / 3.74 / 1.77 ms | 0.19 / 0.51 / 3.95 / 1.93 ms | 0.51 / 1.54 / 13.79 / 6.36 ms |

**Step 6's 34 ms for all ten years came from its busy PC**, which ran
every query about three times as slow that afternoon (the sidebar, the Day
view and the project page here are 3–4 times faster on the same code). On
a quiet PC the whole history reads in **10–12 ms**, at the edge of the
10 ms budget, as step 1 measured (9–11 ms); every range up to a year is
0.7–2.2 ms. That changes the size of the question in step 6's Decision 16
(see Other findings).

## Deviations from SPEC.md

1. **CI's Ubuntu job checks only `core` until step 8** (Decision 4); SPEC.md 8 and 9 say the checks and tests run on both.
2. **The release has no Linux binary until step 8** (Decision 10).
3. **The release is a draft, and the tag must match `Cargo.toml`'s version** (Decisions 8, 9); SPEC.md 8 says the release is made on a `v*` tag.
4. **The README says Ubuntu is in the works** (Decision 14) instead of explaining its hotkey setup.
5. **SPEC.md 7.2's layout gains `scripts/`** (`env-gnu.ps1`, `measure.ps1`, `check-exe.ps1`, `screenshots.ps1`) and `.gitignore`.

## Decisions

As before: any you don't answer counts as accepted. 1–18 are the plan's, built as recommended; 19–22 came up while building.

1. **CI uses the workspace's `rust-version`** (1.94, so 1.94.1), from `Cargo.toml`, installed with the runners' `rustup`. Built as recommended.
2. **CI and the release build with MSVC, with the C runtime linked in.** Built as recommended (`.cargo/config.toml`), and checked by `check-exe.ps1` (Decision 19).
3. **The icon object stays as it is for MSVC**, and CI checks it's in the exe. Built as recommended; the first run will tell.
4. **Until step 8, the Ubuntu job checks formatting and only `core`.** Built as recommended.
5. **Clippy warnings fail CI.** Built as recommended.
6. **CI runs every test**, the HDD one included; the perf test stays ignored. Built as recommended.
7. **CI caches with `Swatinem/rust-cache`.** Built as recommended.
8. **A tag runs the checks, then makes a draft release with `gh`.** Built as recommended.
9. **The tag must match `Cargo.toml`'s version.** Built as recommended. You chose 0.9.0 for the first tag (`v0.9.0`, Windows only; 1.0.0 comes after step 8).
10. **No Linux binary until step 8.** Built as recommended.
11. **The download is called `cook.exe`.** Built as recommended.
12. **The README's pictures**: the Week view as the hero, Day, Stats and the switcher in a row. Built as recommended.
13. **The screenshot script is in the repository.** Built as recommended.
14. **The README is about Windows; Ubuntu gets one line.** Built as recommended; step 8's lines are drafted below.
15. **The README's numbers are this laptop's**, with how each was measured, Stats over all ten years as measured. Built as recommended.
16. **`LICENSE` says "the Just Let Me Cook! authors".** Built as recommended; tell me if you'd like your name or GitHub handle there.
17. **`.gitignore` has `/target/` and `/check/`.** Built as recommended; `check/` is still there (3 MB of staged GNU tools), not deleted.
18. **`docs/step*.md` belong in the repository.** Nothing to build; your call when the repository is made.
19. **`check-exe.ps1` also fails when `cook.exe` needs the Visual C++ runtime** (names `vcruntime140` or `msvcp140`). Recommended: as built. It's what Decision 2's static runtime is for, and without the check a lost `+crt-static` (a `RUSTFLAGS` set on CI overrides `.cargo/config.toml`) would only show on a PC without the redistributable.
20. **The switcher's picture is cut along its frame, with transparent corners**, instead of showing it over the main window. Recommended: as built. It shows the popup as it looks on the desktop, on its own; the alternative (the main window with the switcher over it) shows less of the switcher at the README's small size.
21. **Which days the pictures show adapts to the day they're taken**: the Week view shows last week on a Monday or Tuesday; the Day view is the first of 12, 9, 16 and 20 days back that's a Monday to Thursday (the days the demo finishes a task); Stats shows last month before the 15th. Recommended: as built, so a retake on any day shows a full week, a full day with a finished task and a full month. Taken in the evening or early morning, the running timer's block can fall outside the Week view's hours, so take them in the daytime (the script says so).
22. **CI doesn't make a release build on every push**: the 10 MB check runs on tags only, as SPEC.md 9 says. Recommended: a fat-LTO release build adds about five minutes to every push, and the size moves slowly (5.28 → 5.47 MB over steps 5–7). The alternative is the release build and `check-exe.ps1` in `ci.yml` too.

## Other findings

- **Unfiltered PNG rows compress best for this interface**: its flat colors and long runs suit deflate as they are, while PNG's per-row filters turn them into noise. 82 KB unfiltered against 98 KB with the usual adaptive filter for the Week view, at the same deflate level; `recompress.py`'s level 9 gave 74 KB. The script keeps whichever of the two is smaller.
- **The switcher's corners are 8 pixels round**, and its 1-pixel frame is `(44, 44, 49)` in the dark theme; its shadow falls about 16 pixels to the right and below only.
- **On a quiet PC, Stats over all ten years is 10–12 ms, not 34 ms** (Measurements): step 6's number, behind its Decision 16, came from an afternoon when everything ran about three times as slow. So the whole-history read is at the budget's edge rather than three times over it, and the cheap options there (step 6's two `core` changes, about 12%) would likely bring it under. Accepting it as it is (Decision 16's recommendation) costs less than it looked.
- **Free memory still moves the hotkey's numbers**: run 1, started with the CPU 26% busy, had a 251 ms median, run 2 211 ms, on the same build minutes apart.
- **`measure-all.ps1`'s first try stopped at the query runs**: Windows PowerShell turns cargo's progress on stderr into errors, which `$ErrorActionPreference = 'Stop'` ends the script on. The driver now sets `Continue` there; the query runs were made right after, with nothing else between.
- **The tour's trace lines have four fields** (process, event, ticks, private working set), as `ram.ps1` reads them.
- **`check/` at the repository root** holds `as.exe`, `dlltool.exe` and `libwinpthread-1.dll` from 28 November: `env-gnu.ps1` run with `-TargetDir .\check`, it seems.

## Open issues

1. **Closed: the repository is public and v0.9.0 is published** (29 November) at github.com/matejmaricIA/just-let-me-cook. Checked without signing in: the page, the README's `releases/latest` link (to v0.9.0), `releases/latest/download/cook.exe` and the screenshots.
2. **Closed: the release exe matches the README's numbers** (see "The first release"): 5.45 MB, 226 ms median on a quiet PC, the same memory.
3. **Stats over all ten years is at the 10 ms budget's edge**: 9.9 and 11.8 ms medians on a quiet PC (step 6's 34 ms was a busy one). The README gives "10–12 ms"; step 6's Decision 16 is still yours.
4. **The pictures are dated**: the Week view says "23 – 29 Nov 2026". Retaking them is `scripts\screenshots.ps1` (about 20 s).
5. **Carried over**: the HDD test (`concurrent_writers`); from step 7, the Win key not recordable; from step 6, the heatmap's small squares and a person using Stats; from step 5, a person using the switcher and the popup; from steps 3–4, scrolling while dragging near an edge, short entries hard to grab, mixed-DPI placement.

## SPEC.md changes (proposed, not made)

For your OK, besides steps 5, 6 and 7's still waiting:
- 7.2, the layout: a line `├─ scripts/   measure.ps1 (section 6), screenshots.ps1 (the README's pictures), check-exe.ps1 (the size check), env-gnu.ps1`, and `.gitignore` with `README.md`. (Deviation 5)
- 8, Releases, second bullet: "**On a version tag** (`v*`, the version in `Cargo.toml`): it runs the checks, builds `cook.exe` (MSVC, with the C runtime linked in) and a Linux binary, checks the `cook.exe` size limit, and attaches both to a draft GitHub Release, which is published by hand. The Linux binary is built on an older Ubuntu runner so it also runs on older Ubuntu versions." (Decisions 2, 8, 9)
- The status line at the top: steps 0–7 and step 9's Windows side are built.

## For step 8

- **`ci.yml`**: the Ubuntu job's clippy and tests become `--workspace` (and `--features tour -p cook`), with whatever system packages eframe's Linux backend needs installed first (`apt-get install` in a step).
- **`release.yml`**: a job on `ubuntu-22.04`, `needs: checks`, building `cook` and attaching it with `gh release upload "$GITHUB_REF_NAME" target/release/cook` after the Windows job has made the draft (`needs: windows`, or the draft made by a job of its own that both upload to).
- **README**, replacing "An Ubuntu version (GNOME on Wayland) is in the works.", once it's built:
  > **Ubuntu** (GNOME on Wayland; other desktops as far as they go): download `cook` from Releases, make it executable (`chmod +x cook`) and run `./cook --install`, which adds it to the app menu (`cook --uninstall` takes it out). On GNOME versions with global shortcuts, Cook asks for `Ctrl+Alt+Space` the first time; on older ones, add a shortcut in Settings → Keyboard → Keyboard Shortcuts → Custom Shortcuts that runs `cook switch`, and the main window shows the command to copy. Data: `~/.local/share/just-let-me-cook/`.
- The README's numbers table gets Linux's where they differ (memory there is USS, SPEC.md 6).

## Reproducing

```powershell
. .\scripts\env-gnu.ps1
$env:TEMP = 'F:\Desktop\Programiranje\just-let-me-cook-target\tmp'; $env:TMP = $env:TEMP
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo clippy -p cook --all-targets --features tour --locked -- -D warnings
cargo clippy -p cook --release --locked -- -D warnings
cargo test --workspace --locked -- --skip concurrent_writers
cargo build -p cook --bin cook --locked; .\scripts\check-exe.ps1 $env:CARGO_TARGET_DIR\debug\cook.exe -IconOnly
cargo +stable-x86_64-pc-windows-msvc fmt --all --check     # after Remove-Item Env:RUSTUP_TOOLCHAIN
.\scripts\check-exe.ps1 F:\Desktop\Programiranje\just-let-me-cook-target\rel5\release\cook.exe
.\scripts\screenshots.ps1     # the debug build's cook.exe; writes docs\screenshots
```

The measurements: `just-let-me-cook-target\step9\measure-all.ps1` (after
`cargo test --release -p cook --locked --no-run` in the `rel5` environment),
with `step9\ram.ps1`, a copy of step 6's writing to `step9\ram\<run>`.
