# Step 9 plan: CI workflows, the size check, measured numbers, screenshots, the README

Written on 2026-11-29, after steps 0–7. This is step 9 from SPEC.md
section 10: "Release: CI workflows, the size check, measured numbers,
screenshots, and the README", Windows side only. Ubuntu (step 8) comes
later. Step 8 then widens the Ubuntu CI job, adds the Linux release build
and fills in the README's Ubuntu lines.

As before, **any decision you don't answer counts as accepted** (see
Decisions at the end).

The rules come from SPEC.md 6 (the budgets and how RAM is counted), 7.2
(`.github/workflows/`, `docs/screenshots/`, `README.md`, `LICENSE`), 8
(releases and the README's contents, in order), 9 (CI runs the tests on
Windows and Ubuntu, and the release fails above 10 MB) and 11. The
decisions of steps 5–7 are assumed as recommended.

The folder isn't a git repository yet, so the workflows can't run in this
step. They're written and checked as far as possible here, and their first
real run comes when you make the repository and push.

## What gets built

### 1. `.github/workflows/ci.yml`: on every push (SPEC.md 8, 9)
- **When**: a push to any branch, a pull request, and when `release.yml` calls it (`workflow_call`). Tags don't trigger it directly, so a release doesn't run it twice. A newer push to the same branch cancels the older run.
- **Rust 1.94** (today 1.94.1, its latest patch) on both runners: the workspace's `rust-version`, read from `Cargo.toml` and installed with the `rustup` that GitHub's runners already have (Decision 1). Every cargo command uses `--locked`, so CI builds exactly `Cargo.lock`.
- **Ubuntu job** (`ubuntu-latest`): `cargo fmt --all --check` for the whole workspace, then clippy and the tests for `core` only (Decision 4). `cook` doesn't build on Linux before step 8: `platform/` has only `windows.rs`, and eframe has no Linux window backend turned on.
- **Windows job** (`windows-latest`, MSVC, Decision 2):
  - Clippy three ways, as in steps 5–7: `--all-targets`; `--all-targets --features tour -p cook`; `--release -p cook` (the tour is compiled only in debug builds, so release code is checked on its own). Warnings fail the job (Decision 5).
  - `cargo test --workspace`: every test, including `concurrent_writers`, which fails only on this PC's HDD (Decision 6).
  - `cargo build -p cook`, then `scripts/check-exe.ps1` on the debug `cook.exe`: the icon resource is in it. That's the icon resource's first link by MSVC's linker (step 7 open issue 4, Decision 3).
- **Caching** of cargo's downloads and build folder between runs (Decision 7).

### 2. `.github/workflows/release.yml`: on a `v*` tag (SPEC.md 8, 9)
- **First the checks**: it calls `ci.yml`, so a tag on a commit that fails them releases nothing (Decision 8).
- **The tag must match the version** in `Cargo.toml` (`v0.1.0` for `version = "0.1.0"`), or the job fails before building (Decision 9).
- **Builds `cook.exe`** with `cargo build --release -p cook --locked` on `windows-latest` (MSVC, the C runtime linked in, Decision 2).
- **The size check**: `scripts/check-exe.ps1` fails the job if `cook.exe` is over 10 MB (10,485,760 bytes: "MB" as everywhere in `docs/` and in Explorer) or has no icon. It prints the size either way.
- **A draft GitHub Release** for the tag, with `cook.exe` attached under that name and its size and SHA-256 in the notes, made with the `gh` command the runner already has and the workflow's own token. You publish the draft after a look (Decisions 8, 11).
- **No Linux binary yet** (Decision 10): step 8 adds a job on `ubuntu-22.04` (the oldest Ubuntu runner GitHub still offers, so the binary runs on older Ubuntu, SPEC.md 8) and attaches its `cook` to the same draft.

### 3. `scripts/check-exe.ps1` (new)
- Takes the path of a `cook.exe`, prints its size, and fails above 10 MB or when the exe has no icon group resource (read back with `LoadLibraryEx` and `FindResource`, so it checks what Windows will see). Used by both workflows, and runs here on the GNU build too.
- Added while building: it also fails when the exe names a Visual C++ runtime DLL (`vcruntime140`, `msvcp140`), which checks Decision 2's static runtime on the real MSVC build.

### 4. Screenshots: `docs/screenshots/` and `scripts/screenshots.ps1` (new)
- **From demo mode, dark theme** (SPEC.md 8): `cook --demo` from a build with the tour (debug, or release with `--features tour`), the tour script in the demo's window process, and Quit demo at the end, so the demo's folder is deleted. The script finds the demo's background process by its PID and touches nothing else (Decision 13).
- **Four pictures** (Decision 12), all of the 1100 × 720 main window at 100% scale, on the day they're taken:
  - `week.png`, the hero: this week, the running timer in it.
  - `day.png`: a full weekday with a finished task (the demo finishes tasks 9, 12, 16 and 20 days back; the script picks the first of those that falls on Monday–Thursday).
  - `stats.png`: this month (per-day bars, projects, the year's heatmap, top tasks).
  - `switcher.png`: the switcher as it opens (the timer, its note, **Stop**, projects and tasks), drawn inside the main window by the tour (`embed on`) and cut out of it, so it shows on its own.
- **Saved as lossless PNG**, recompressed (the tour writes them uncompressed, about 3 MB each).

### 5. `README.md` (new; SPEC.md 8's seven parts in order, about one screen of text)
1. **Just Let Me Cook!**, the one-line pitch and the Week view.
2. **The frustration**: a stopwatch shouldn't need 600 MB of RAM, an account and a subscription.
3. **About eight feature bullets** (the hotkey and switcher, tray, the calendar with dragging and undo, notes, tasks and the log, Stats, idle and away detection, backups, private and offline, `cook --demo`), then Day, Stats and the switcher side by side (Decision 12).
4. **The numbers** from SPEC.md 6, measured, with one line on how (Decision 15).
5. **Download and first run**: the release's `cook.exe`, "Windows protected your PC" → *More info* → *Run anyway* (the exe isn't signed), the hotkey and what to do when another program has it, start with Windows, the portable `cook-data` folder. Ubuntu: one line saying it's in the works (Decision 14).
6. **Building from source** (`cargo build --release`; Rust 1.94 and the Visual Studio C++ build tools), **where the data lives** and **backup and restore** (quit Cook, copy a backup over `cook.db`).
7. **The closing note**: opinionated on purpose; bug reports welcome; feature requests may be declined to keep it simple. MIT license.
- No other products are named. Links only to files that will be in the repository (`SPEC.md`, `scripts/`, `LICENSE`).

### 6. Smaller files
- **`LICENSE`**: the MIT license (Decision 16).
- **`.gitignore`**: `/target/` (cargo's default folder, as on CI and for anyone else) and `/check/` (a copy of the GNU build tools a step 7 run staged at the repository root) (Decision 17).
- **`.cargo/config.toml`**: the C runtime linked statically for the MSVC target only (Decision 2). This PC's GNU builds don't change.

## How it's built

| File | What |
|---|---|
| `.github/workflows/ci.yml` (new) | fmt, clippy and tests on Ubuntu (`core`) and Windows (all), the icon check |
| `.github/workflows/release.yml` (new) | on `v*`: the checks, the tag and version, the build, the size and icon check, a draft release |
| `scripts/check-exe.ps1` (new) | size ≤ 10 MB and the icon resource, for one `cook.exe` |
| `scripts/screenshots.ps1` (new) | `cook --demo` with the tour, then cropping and saving `docs/screenshots/*.png` (PowerShell and .NET's imaging, no Python) |
| `docs/screenshots/*.png` (new) | the four pictures |
| `README.md`, `LICENSE`, `.gitignore` (new) | |
| `.cargo/config.toml` | `+crt-static` for `x86_64-pc-windows-msvc` |

No code changes in `crates/`: everything the screenshots need (the tour's
`embed`, `hover`, labels for the sidebar and Stats) exists since steps 5–7.

## Checks

The workflows can't run here (no repository yet):
- **Read through** against GitHub's syntax: triggers, `workflow_call`, permissions (`contents: read` for the checks, `contents: write` only for the release job), the `windows-latest` default shell (PowerShell 7).
- **Every command in them run here** where the toolchain allows: fmt, the three clippy runs and the tests on this PC's GNU build, `check-exe.ps1` on the GNU `cook.exe` (and on an exe without an icon, which it must reject), the tag-and-version check with a few tags.
- **What can't be checked here**: anything MSVC (no MSVC linker on this PC), the Ubuntu job, `gh release create`. Those are the first run's job, and the results doc lists what to look at.

The screenshots: looked at one by one, and taken twice to see that the
script repeats.

## Budgets to re-measure

On the release build (`rel5`, GNU), on a quiet PC, after asking you
(`measure.ps1` types the hotkey with SendInput and opens windows):
- **`cook.exe` ≤ 10 MB**: from the build (5.47 MB after step 6).
- **Hotkey → switcher ≤ 300 ms median**, switcher and main window RAM, background RAM and idle CPU: `scripts/measure.ps1`, two runs of 10 presses on 10 years of data (step 7: 224 ms median).
- **RAM with the window open ≤ 40 MB** on the heaviest screen: step 6's `ram.ps1` (Stats on 10 years, peak 34 MB).
- **Queries under 10 ms**: `ui/perf_tests.rs` on 10 years in release (step 6: 2–5 ms up to a year, 34 ms for all ten years on a busy PC).

## Decisions to settle (with recommendations)

Any you don't answer counts as accepted.

1. **CI uses the workspace's `rust-version`** (1.94, so 1.94.1), read from `Cargo.toml` and installed with the runners' own `rustup`. Recommended: the same compiler as this PC, so clippy's lints don't change under you when a new Rust comes out; moving on is the one line in `Cargo.toml`. No third-party action to install Rust.
2. **CI and the release build with MSVC** (the runners' default), with the C runtime linked into `cook.exe` (`+crt-static`), not with the GNU toolchain this PC uses. Recommended: it's what anyone building from source on Windows has, and the static runtime means `cook.exe` needs no Visual C++ redistributable. The cost: the README's numbers are measured on this PC's GNU build, so the first release's `cook.exe` is checked against them once (size from the release job, RAM and latency with `measure.ps1`). The alternative is building the release with GNU on the runner, as measured, with more setup there (a mingw-w64 GCC for SQLite, `dlltool`).
3. **The icon resource stays as it is for MSVC** (`build.rs`'s own COFF object), and CI checks that it's in the exe. Recommended: the object is the format resource compilers produce, which MSVC's linker takes, and the check catches it if not. The fallback, if MSVC refuses it: `build.rs` runs `rc.exe` (on every runner with Visual Studio) for the MSVC target only.
4. **Until step 8, the Ubuntu job checks formatting and only `core`** (clippy and tests); `cook` is built and tested on Windows only. Recommended: `cook` can't compile on Linux before step 8, and `core` is the part SPEC.md 9's tests cover. Step 8 changes the job to the whole workspace.
5. **Clippy warnings fail CI**, in all three runs. Recommended: clippy is clean today, and a warning that's allowed to stay is never fixed.
6. **CI runs every test**, `concurrent_writers` included (it fails only on this PC's HDD); the 10-year perf test stays `#[ignore]` (it needs a 10-year database). Recommended.
7. **CI caches** cargo's downloads and build folder with `Swatinem/rust-cache`, the one third-party action used. Recommended: it saves several minutes per push (SQLite, eframe and the `windows` crate rebuilt from scratch otherwise). The alternative is no cache: slower runs, nothing from outside GitHub.
8. **A tag first runs the checks, then makes a draft release** with `gh`. Recommended: a tag on a broken commit releases nothing, and a draft lets you look at the notes and the exe before anyone can download it. The alternative is publishing at once.
9. **The tag must match `Cargo.toml`'s version** (`v0.1.0` and `0.1.0`). Recommended: `cook.exe` then carries the version it's released as. `Cargo.toml` stays at `0.0.0` in this step; you choose the first version when you tag (`v1.0.0` after step 8, per SPEC.md 10, or a Windows-only `v0.9.0` before it).
10. **The release has no Linux binary until step 8.** Recommended: nothing to build yet. Step 8 adds the `ubuntu-22.04` job.
11. **The download is called `cook.exe`**, not `cook-0.1.0-windows.exe`. Recommended: it's the command's name, it's what the README and the `Run` value say, and the release's title carries the version.
12. **The README's pictures**: the main window at 1100 × 720 at 100% scale, dark theme, demo data on the day they're taken; the Week view at full width as the hero, then Day, Stats (this month) and the switcher in a row of three, each opening full size on a click. Recommended: four full-width pictures would make the README four screens long. Stats on this month shows the most (bars of every color, the heatmap, top tasks); the switcher as it opens shows the timer line, the note and Stop.
13. **The screenshot script is in the repository** (`scripts/screenshots.ps1`), so the pictures can be taken again after a change to the interface. Recommended: SPEC.md 4.14 says demo mode is for the README's pictures, and the tour is in the code already. It needs a build with the tour (debug, or `--features tour`).
14. **The README is about Windows; Ubuntu gets one line** ("Ubuntu (GNOME on Wayland) is in the works"). Recommended: it describes what's built. Step 8 adds the Ubuntu download, `cook --install` and the hotkey setup (drafted in `docs/step9-results.md` so step 8 has the words).
15. **The README's numbers are this laptop's** (i5-8250U, Intel UHD 620, 8 GB, a hard disk, Windows 10), with one line on how each was measured and a link to `scripts/measure.ps1`. Where a number depends on the screen it's given as a range (RAM with the window open: the Day view to Stats on ten years), and Stats over all ten years at once is given as measured (about 25–35 ms, over the 10 ms budget; step 6's Decision 16). Recommended: SPEC.md 6 says measured, not guessed.
16. **`LICENSE` says "Copyright (c) 2026 the Just Let Me Cook! authors".** Recommended unless you'd like your name or GitHub handle there instead (tell me which); it's what MIT needs either way.
17. **`.gitignore`** has `/target/` and `/check/`. Recommended. `check/` (3 MB: `as.exe`, `dlltool.exe`, `libwinpthread-1.dll`) was staged at the repository root by a step 7 run; it can also just be deleted (I haven't).
18. **`docs/step*.md` belong in the repository** with SPEC.md. Recommended: SPEC.md cites them (`docs/step0-results.md` in 11), and they're the record of why each choice was made; they hold this PC's folder names and nothing secret. The README doesn't link to them, so it reads the same either way.

## Done looks like

- `ci.yml` and `release.yml` written and read through, every command in them run here where this PC allows; `check-exe.ps1` passing on the GNU build and rejecting an exe without an icon.
- `README.md` (about one screen of text), `LICENSE`, `.gitignore`, `docs/screenshots/` with the four pictures, the numbers re-measured on a quiet PC (after you say so).
- `cargo test` passes (except the known HDD test), the three clippy runs are clean, `cargo fmt --all --check` passes.
- `docs/step9-results.md` in the same shape as step 7's: what the first CI run must show, the proposed SPEC.md wording. SPEC.md not edited without your OK; nothing committed, no `git init`, nothing pushed (I'll ask first).

## Lessons from earlier steps that apply

- **Measure on a quiet PC, two runs each** (steps 5–7): this PC's numbers move by up to 2× with free memory.
- **Never touch instances you didn't start**: the screenshot script finds its demo by PID and quits only that; release builds go to `rel5`; the demo has its own pipes and no hotkey, so it can run next to your daily instance.
- **The tour's PNGs are uncompressed** (about 3 MB each) and must be recompressed before they're kept.
- **Fixed labels, not pixels**: the tour clicks the sidebar and Stats by label (`click Week`, `click range Month`), so the script survives layout changes.
