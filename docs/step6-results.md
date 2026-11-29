# Step 6 results: stats and heatmaps

Built on 2026-11-28. This is step 6 from SPEC.md section 10, Windows only.
It replaces the main window's Stats placeholder with the screen of SPEC.md
4.8. The plan was `docs/step6-plan.md`. Its 16 decisions are built as
recommended, and four more came up while building (see Decisions). With
this step every screen of the main window is built; step 9 (release) is
next.

Two findings reach beyond Stats: the whole ten years in one range is over
the 10 ms query budget because of `core`'s read (Decision 16), and egui's
font atlas could add 16 MB at a time on a screen with many numbers, which
one line in `style.rs` stops for every screen (Decision 20).

## Verdict

| | Measured | Verdict |
|---|---|---|
| SPEC.md 4.8, and 4.12's `←`, `→`, `T`, `Ctrl+3` on Stats | Each part works on real data: unit tests for the rules, the tour's screens in both themes on demo data, seed-calendar data and 10 years of data, and a click script whose 16 reads all came out as expected (see How it was checked) | **Met** |
| Queries under 10 ms with 10 years of data | Every range up to a year **2.2–4.3 ms** median (narrowed 5.0 ms); a frame on Stats **0.1 ms** at most. **Custom over all ten years 34 ms** median (22 ms at best), nearly all of it `core`'s one read, on a PC running everything about twice as slow as in step 5 (step 1 measured that read at 9–11 ms) | **Met up to a year; not met for the whole ten years** (Decision 16) |
| RAM with the window open ≤ 40 MB | The Stats screen on 10 years of data **25.9–29.4 MB** with a timer running and **25.8–26.5 MB** without; **peak 33.3–34.1 MB** over every frame of a tour through all ranges, narrowed, hovering, the light theme and back (four runs). Before Decision 20's one-line change, 4 of 7 runs jumped by 16–30 MB (peaks 45–59 MB) | **Met**, after Decision 20 |
| No repaints while idle | On Stats: **5 frames in 5 s** with a timer running (the sidebar's clock), **0 without** in 7 of 8 five-second windows; the eighth had 9 frames in two bursts from outside (no timer, nothing asked for) | **Met** |
| `cook.exe` ≤ 10 MB | **5.47 MB** (5,735,424 bytes), 72 KB more than step 7 | **Met** |
| Tests | `cook` **120 pass** (16 new; 1 more is the ignored perf test, run separately in release); `core` **82 of 83 pass**, with the known HDD test skipped. `cargo clippy --all-targets` is clean, also with `--features tour`, and `cargo clippy --release -p cook`; `cargo fmt --all --check` passes | **Met, except that one known test** |

## What was built

As in steps 3–7: the rules are plain data without egui in a tested module
(`ui/stats.rs`), the screen draws on top (`ui/stats_view.rs`), and timed
repaints only go through `ui/repaint.rs`. Stats writes nothing (Decision
15): it reads when it's opened, when its range or narrowing changes, and
whenever the main window re-reads (its own writes, "changed" from the
background process, a Settings change, a new day). `core` needed no
changes; no new crates. Its text keeps to the sizes the Day view and the
sidebar use (11, 12, 13, 14, 15 and 21 points), so it adds no new sizes to
egui's font atlas.

### The range (SPEC.md 4.8, 4.12)
- **Day, Week, Month, Year, Custom** buttons at the top right, with ‹ › and `←`/`→` for the previous or next range (a Custom range moves by its own length). The heading says which: `Wednesday, 25 November`, `23 – 29 Nov 2026`, `November 2026`, `2026`, `1 Jan 2016 – 31 Dec 2026`. **Today** (and `T`) appears when the range doesn't hold today and goes back to the range of the same kind that does; a Custom range keeps its length and ends today (Decision 3).
- **Stats opens on this week** and keeps its range and narrowing while the window is open: `Ctrl+3` after a trip to the Day view comes back to it (Decision 1). Switching kind keeps your place: the new range holds today if the old one did, otherwise the old one's last day (Decision 2).
- **Custom** shows From and To fields filled with the range on screen, and how many days it has. They take `2026-11-01`, `1.11.2026`, `1.11.26`, `1.11.`, `1 Nov 2026`, `1 nov`, `Nov 1, 2026` and `today`, shown back as `1 Nov 2026`, on `Enter` or when the field loses the keyboard; `Esc` goes back (Decision 4). A wrong date is said in red under them ("Type a date, such as 1.11.2026, 2026-11-01 or 1 Nov 2026.") and changes nothing. From after To is swapped.
- Week ranges follow "week starts on", and every day is a logical day ("day starts at"). After a Settings change a Week range is fitted again: the new week with today in it, or with the old week's first day. At midnight a range holding yesterday moves on to today's, as the Day and Week views do (not a Custom one).
- In a narrow window (under 700 points for the screen) the kind buttons go on a line of their own under the heading.

### Totals
- **Total** and **Daily average**: the total divided by the range's days up to today (`Period::elapsed_days`, step 1's rule), with what it divided by under it: "over 3 days so far", "over 7 days", "none of its days yet" (with "–") for a range entirely ahead (Decision 12). A Day range shows only the total (Decision 18).

### Per project
- A row per project with time in the range, most first: its dot, name, time and percentage of the range's total (`<1%` under half a percent, Decision 14), and a bar of that share, as in the Day view. Archived projects are listed with the others, their names faded with "archived" after them (Decision 10).
- **Clicking a project narrows the whole screen to it** (Decision 9): the totals, the bars, the heatmap (in the project's color) and the top tasks show only that project. The list stays as it was, the project highlighted and the others faded; a chip by the heading (`● Webapp ×`) says what's shown. A click on the chip or on the project again shows all projects; a click on another switches. The narrowing stays when the range changes.

### Per day
- **Bars split into project colors**, stacked in the range's project order (most time at the bottom), scaled to the longest bar with up to four hour lines (`1h`, `2h`, `3h`, … `50h`, picked so they fit). Hovering a bar shades its column and says its days, total and each project's time.
- **One bar per day up to 62 days, per week up to 106 weeks (a Year shows 53), per month up to 12 years, then per year** (Decision 5); a Day range has none. The title says which ("Per day", "Per week", …). Labels under them: day numbers; for weeks the month a week starts (January as its year); for months their names, or only the years when there are more than 24; for years the years. Labels that would overlap are left out; today's is in the accent color.
- **Clicking a bar goes there** (Decision 6): a day's opens the Day view, a week's the Week view, a month's or a year's switches Stats to that month or year.

### The year heatmap
- **One square per day of the year**, a column per week (starting on the week-start setting) and a row per weekday, with month names above and Mon / Wed / Fri (or Sun / Tue / Thu) down the side. The year is the one the range ends in, up to today (Decision 7): a Week or Month shows its year, a Year that year, a Custom range running into next year this year. ‹ › on a Year moves it.
- **Shades** by the year's quartiles of the days with time (Decision 8), in the accent color or the narrowed project's, empty days faint, with a "Less ▫▫▫▫▫ More" legend. Today has a ring; the range's weeks are marked by a line above them, unless the range is the whole year (Decision 17).
- **Hovering a square** says `Wed 25 Nov 2026 · 5h 37m` (and the project when narrowed); **clicking it opens that day in the Day view**. A line under it says so.
- The heatmap's numbers come from the range's own read when the range holds the year up to today (a Year, a long Custom range); otherwise from `Db::daily_totals` for the year.

### Top tasks
- **The 10 tasks with the most time in the range** (Decision 11): the project's dot, the task's title with its project under it, the time and its share of what's shown (the range's total, or the narrowed project's: Decision 19). Time without a task isn't listed, nor a deleted task's.

### A running timer
- The total, the average, the running project's row (and the order of the list), today's bar, today's square and the running task grow with the clock between reads, as `Snapshot::week_secs` does (Decision 13; `StatsData::growth`). The running task is read with the top tasks even when it isn't among them, so it can grow into them. Nothing grows for a range that doesn't hold now, and only the list (never narrowed) grows while the screen is narrowed to another project. Stats asks for no repaints of its own: the main window's once-a-second frame for the sidebar's clock draws it.

### Other changes
- `ui/main_window.rs`: `View::Stats` drawn and read (`load_stats`, which first fits the range to the settings and drops a narrowing whose project is gone), `←`/`→`/`T` on Stats, the new-day rule, and one `ui_stats:<kind>:<first>:<last>:<project>:<total secs>` trace mark per read, for the click script. The placeholder is gone.
- `ui/style.rs`: egui's sub-pixel glyph bins off, for every window (Decision 20): one line.
- `ui/data.rs`: `month_name` and `weekday_name` shared.
- `ui/tour.rs`: `hover <label>` (the pointer onto a label, no click), the scripts `COOK_TOUR_STATS` and `COOK_TOUR_STATS_CLICKS`, and labels for Stats' controls: `range Day` … `range Custom`, `prev range`, `next range`, `range today`, `custom-from`, `custom-to`, `widen`, `project <name>` and `project #<row>`, `bar <i>`, `heat <date>` and `heat today`. Labels are only formatted in builds that have the tour (debug, or `--features tour`).
- `ui/perf_tests.rs`: every Stats read on 10 years of data, its parts, and what each frame computes.

## How it was checked

**Unit tests** (`ui/stats.rs`, 16 new), on in-memory databases with a frozen clock in a fixed CET zone, Wednesday 25 Nov 2026 15:00:
- **Ranges**: switching kind keeps your place (this week → November → 2026; Year 2024 → December 2024, or the week of 30 Dec 2024 – 5 Jan 2025; Week → Custom keeps the days); `T` for each kind, a 10-day Custom range becoming 16–25 Nov; the state's `←`/`→`, re-reads asked for once and not for the same range again; a new day moving a range that held yesterday, not a Custom one; a Monday week fitted to Sunday weeks (22–28 Nov holding today, 15–21 Nov for the week before) and a gone project's narrowing dropped.
- **Typed dates**: 14 ways of writing 1 November 2026 (`2026-11-1`, `01.11.2026`, `1.11.26`, `1.11.`, `1.11`, `1 Nov 2026`, `nov 1, 2026`, `November 1 2026`, …), `today`, 29 Feb 2024; 15 refused (`31.2.2026`, `29.2.2026`, `13.13.`, `0.1.2026`, `26-11-01`, `1 Novx`, `1.11.202`, …); what's shown reads back.
- **Headings** for each kind, and a one-day Custom range.
- **The average's rule**: this week on Wednesday divides by 3 ("over 3 days so far"), last week by 7, next week has none ("none of its days yet"), November by 25 with its empty days.
- **"Day starts at" 04:00 and Sunday weeks**: work at 01:00–02:00 on Wednesday lands on Tuesday's bar and square; the week and the heatmap's rows start on Sunday; a year's week bars start on Sundays, partial at both ends.
- **A running timer** (Webapp › Fix login since 14:00), 10 minutes after the read: the total, the average, the list (and its order, once Webapp passes Thesis 40 minutes in), today's bar, today's square and the task grow by 600 s; last week grows nothing but today's square (the heatmap shows this year); narrowed to Thesis only the list grows; a narrowing that reuses a 5-minute-old list gets the same list as a fresh read.
- **Narrowing**: the total, bars, heatmap and top tasks only Thesis's; the list (with the archived Thesis in it) unchanged; reused from the read on screen; the state toggling.
- **The bars**: the grouping thresholds (62/63 days, 742/743, 4383/4384); a Monday-week year in 53 bars, 1–4 January the first; three years in 36 months, thirteen in 13 years, the bars adding up to the total each time; the projects stacking in the range's order; the labels and hover titles (`26 Jan – 1 Feb 2026`, `Wed 25 Nov`, `November 2024`; `2026`, `Feb`, years only past 24 months).
- **The heatmap**: 2026 with Monday and Sunday weeks (1 January at column 0, rows 3 and 4; 53 columns), 2024 (leap, starting on Monday), 2012 (leap, starting on Sunday: 54 columns); months' columns; from a square back to its day, and the empty squares before 1 January; the year chosen for each kind of range, including ranges running into next year or entirely ahead; the same numbers read from the range's own days (a Year, ten years) as from `Db::daily_totals` (a Week).
- **The shades**: quartiles of 1–8 h, one day, all days equal, none, and a day grown from nothing.
- **Top tasks**: 12 tasks, one deleted: the 10 with the most time, in order, with their projects.
- **Percentages and hour lines**: `36%`, `100%` (also for 99.5%), `<1%`, `1%`, `0%`; 1, 2, 3, 10 and 50-hour steps.

**By hand, without screen capture**, with the developer tour (debug build) on `COOK_DATA_DIR` folders on F:. Drivers in `just-let-me-cook-target\step6\` (`common.ps1` dot-sources step 7's helpers). Screenshots (recompressed with `recompress.py`): `step6\shots-dark`, `shots-light`, `shots-dark-narrow`, `shots-clicks`, `shots-demo`. Every run below except `ram.ps1` was repeated on the final debug build (after Decision 20, the text sizes and the scroll bar's margin), with the results below.

| Run | What it did | Result |
|---|---|---|
| `screens.ps1`, dark and light (`COOK_TOUR_STATS`) | On seed-calendar data (clock at Wed 25 Nov 2026 15:00, a timer since 14:13) and on the 10-year database (53 projects, 42 of them archived; clock at 19:10, its timer since 18:22): this week, a bar's hover text, Month, Year, the heatmap's hover text on today, narrowed to the first project, Custom, From typed `1.1.2016`, To typed `soon`, the chip's ×, Day, and twelve years back with `←` | All 12 screens in each theme and on each data set; no label missing. On ten years, the per-month bars (121 of them) and the 53-row list scroll with the page. Found and fixed: thin stacked bars looked beaded with rounded segments (now square below 10 points wide) |
| `screens.ps1 -Narrow` | The same at the window's smallest, 720 × 480 (a saved placement) | All 12 screens on each data set. The kind buttons go on a line of their own under the heading; the bars, the list, the heatmap (7-point squares) and the top tasks stack and scroll under the totals. Found and fixed: the page's scroll bar sat over the list's percentages (12 points kept clear on the right) |
| `clicks.ps1` (`COOK_TOUR_STATS_CLICKS`) | The plan's click script on seed-calendar data, each read checked by its trace mark (table below) | All 16 reads as expected; no label missing. The heatmap's 24 November opened Tuesday 24 November in the Day view (6h 35m, as Stats said); `Ctrl+3` came back to the same Custom range; the 47th bar of 2026 opened the Week view of 23–29 Nov (18h 42m, as Stats' week said) |
| `demo.ps1` | `cook --demo` (real clock, Sat 28 Nov 2026), the tour in its window process: this week, a bar's hover, Month, Year, narrowed; Settings → Light, then the same again with the heatmap's hover and a wrong date; back to Dark; Quit demo | All screens in both themes, switched live; no label missing. The demo's folder was gone after Quit demo |
| `ram.ps1` (release, `tour` feature) | Memory on each Stats screen on the 10-year database, and frames while it sits there; run seven times before Decision 20 and four times after | See Measurements. Found: jumps of 16–30 MB in 4 of 7 runs, from egui's font atlas (Decision 20) |

The click script, and the read each step left in the trace (`trace-clicks.log`):

| Step | Read |
|---|---|
| Stats (sidebar) | `week 2026-11-23 – 2026-11-29, all, 67320 s` (18h 42m) |
| Month, ‹, Today | `month 11-01 – 11-30` (161820 s), `month 10-01 – 10-31` (37800 s), `month 11-01 – 11-30` |
| Year, Thesis, Webapp, × | `year 2026` all (219420 s), Thesis (75900 s), Webapp (82020 s), all |
| Custom, From `16.11.`, To `2026-11-25` | `custom 2026-01-01 – 2026-12-31`, `custom 11-16 – 12-31`, `custom 11-16 – 11-25` (161820 s) |
| `←`, `T` | `custom 11-06 – 11-15` (0 s), `custom 11-16 – 11-25` |
| heatmap 24 Nov, then `Ctrl+3` | (the Day view), then `custom 11-16 – 11-25` again |
| Month, Year, the 47th bar | `month 11`, `year 2026`, then the Week view of 23–29 Nov |

Not checked:
- **A person using it**: every click and key above was the tour's. The feel of hovering 365 small squares and the bars with a real mouse is worth a minute of real use.
- **High-DPI and multi-monitor**: the heatmap's squares are sized in points (5–17), so they scale, but only 100% was looked at.

## Measurements

On the step 0 machine (i5-8250U, Intel UHD 620, Windows 10 22H2, 7.9 GB),
release builds from `rel5`, data on F: (a spinning disk). The PC was busy
this afternoon: 0.8–1.3 GB of RAM free, Edge, Spotify and two Claude
windows running, and every query below ran about twice as slow as the same
code in step 5 (see "the other screens"). RAM is the private working set,
as in steps 0–7.

### Stats on 10 years of data

`ui/perf_tests.rs` in release on a copy of step 1's 10-year database
(14,565 entries over 3,656 days, 53 projects, a running timer), 101 runs
each. Raw output: `just-let-me-cook-target\step6\perf-results-2.txt` (and
`perf-results.txt`, a first run before two changes below).

| What (`StatsData::load`: everything the screen reads) | First run | Min | Median | Max |
|---|---:|---:|---:|---:|
| Day (today) | 1.77 | 1.45 | **2.15** | 8.85 ms |
| Week (this week) | 2.25 | 1.76 | **2.95** | 12.45 ms |
| Month (this month) | 3.42 | 1.97 | **3.48** | 5.26 ms |
| Year (this year, the heatmap from its own days) | 4.72 | 2.37 | **4.11** | 14.60 ms |
| Year, 8 years back | 5.18 | 2.37 | **4.28** | 19.13 ms |
| Year, narrowed to the biggest project (two reads) | 6.06 | 2.78 | **4.98** | 7.09 ms |
| **Custom, all ten years** | 44.25 | 21.87 | **34.13** | 62.35 ms |
| Custom, all ten years, narrowed, from scratch (two reads) | 51.64 | 17.82 | 36.98 | 127.05 ms |
| … narrowed by a click on the screen above (one read, the list reused) | 9.70 | 8.58 | **14.22** | 25.14 ms |
| *its parts:* `core`'s `Db::stats`, all ten years | 30.08 | 18.43 | 31.16 | 62.28 ms |
| *its parts:* `core`'s `Db::stats`, all ten years, narrowed | 21.20 | 7.72 | 11.39 | 21.20 ms |
| *its parts:* the bars, ten years of days into 121 months | 0.91 | 0.73 | 0.77 | 2.06 ms |
| *its parts:* the top tasks' titles (10 × `Db::task`) | 0.72 | 0.25 | 0.26 | 0.72 ms |
| *its parts:* `core`'s `Db::daily_totals`, a year (the heatmap for a shorter range) | 1.98 | 1.40 | 1.45 | 2.74 ms |
| **Each frame**, Year (the running timer's growth, the list, bars, tasks, 365 shades) | 0.05 | 0.02 | **0.03** | 0.05 ms |
| **Each frame**, all ten years | 0.14 | 0.09 | **0.09** | 0.28 ms |

The other screens in the same run, for how busy the PC was: sidebar 0.51 ms
median (step 5: 0.23), Day view 1.54 (0.73), project page 13.79 (7.39),
switcher 6.36 (4.75).

**Every range up to a year is well under 10 ms** (2–5 ms median, narrowed
too), and a frame costs 0.1 ms at most. **The whole ten years is not**:
34 ms median, 22 ms at best. Nearly all of it is `core`'s one read
(`Db::stats`, 18–31 ms here; step 1 measured 9–11 ms for the same read on
a quieter PC); the screen's own work on top is about 1 ms. Two changes came
after the first run: the bars add into one slot per project instead of
searching each bar's list (now 0.8 ms for ten years; the old way wasn't
timed on its own), and narrowing what's on screen reuses its project list
instead of reading the whole range a second time (14 ms instead of 37 ms
for ten years, in the same run).

**Looking into `core`'s read** (Decision 16), with `core`'s own perf
example (`cargo run --release -p cook-core --example perf`, raw output
`step6\core-perf-*.txt`): of `Db::stats` over ten years (20 ms at best in
that run), SQLite stepping through the 14,565 index rows took 4–6 ms, and
reading their times and ID text 5–9 ms; the day boundaries 0.5–1.3 ms;
splitting the entries into days 2.2 ms; sorting 0.7 ms; the rest is turning
ID text into numbers. Two contained changes were tried in `core` (a fast
hash for the ID text with the keys kept in place, and stepping dates one
day at a time): the whole-history read went from 20.1 to 17.3 ms at best,
about 12%, while runs of the same code varied by up to 2× on this PC. That
doesn't bring it near 10 ms, so `core` was put back as step 1 left it (see
Decision 16 and Open issues 1).

### RAM on the Stats screen, and frames while it sits there

`ram.ps1`: the release build with the `tour` feature (`rel5\cook-tour.exe`)
on copies of the 10-year database, `COOK_TRACE` recording the private
working set at each `tour_*` mark and every frame. The tour repaints every
frame while it acts, so this is the high side of normal use. Raw output:
`just-let-me-cook-target\step6\ram\` (`nobin-run-*.txt` and their traces
for the final build; `final-run-*.txt` and the first `stats-*.trace.log`
before Decision 20).

| Screen (four runs, final build) | Private working set |
|---|---|
| Main window, the Day view after 1.5 s | 20.1–20.7 MB (step 7: 20.1) |
| **Stats**, this week / Month / Year, 1.5 s after each click | **25.9–27.7 MB** |
| … hovering a day and a bar / narrowed to a project | 25.9–28.1 / 26.3–28.4 MB |
| … **Custom over all ten years** (121 bars, 53 projects) | **28.4–29.4 MB** |
| … in the light theme (switched live) / the Week view / Stats again | 30.5–32.8 / 31.0–33.2 / 32.1–34.1 MB |
| **Peak over all frames** of that tour | **33.3–34.1 MB** |
| Stats with no timer, this week / Year, and 5 s later | 25.8–26.5 MB |

Frames of the window itself in 5 s on Stats, the tour asking for none
(counted as in steps 5 and 7): **5 with a timer running** (the sidebar's
clock) in all eight windows, on this week and on all ten years alike, and
**0 without** in seven of eight windows. The eighth (Year, no timer, run 3) had 9 frames in two bursts 4.3
and 4.9 s in, while nothing ran and nothing was asked for: events from
outside the window, with other programs busy on the PC. Stats asks for no
repaints of its own.

**Before Decision 20** (the same script on the builds before it, seven
runs): Stats sat at 26–30 MB as above, but in four runs the working set
jumped by 16–30 MB within a second of a click (on opening Stats, Month,
Year, or the switch to the light theme) and stayed there, or fell back only
after seconds of idle: peaks of **58.8, 45.1, 50.6 and 47.5 MB**. A 16 MB
step fits egui's font atlas: 2048 pixels wide here (step 0's cap), it
doubles in height when it fills, and is kept twice (egui's copy and the
texture) and uploaded whole, so going to 1024 rows is 2 × 8 MB. That's
inferred from egui's code and the fix, not seen in a profiler. egui 0.35 draws each
glyph at up to four sub-pixel positions, so a screen with numbers at many
positions (bar labels, hours right-aligned in a list, a heatmap's names)
fills it up to four times as fast. With the bins off, no run jumped. The
switch to the light theme still adds 2–4 MB: egui keeps the text options in
each theme's visuals, and rebuilds the font atlas when they differ (see
Other findings).

### Size

| | Step 6 | Step 7 |
|---|---|---|
| `cook.exe` | **5.47 MB** (5,735,424 bytes) | 5.40 MB (5,663,232 bytes, after its follow-up) |

## Deviations from SPEC.md

1. **The bars group by week, month or year when days don't fit** (Decision 5). SPEC.md 4.8 says "daily bars".
2. **Clicking a bar goes to it** (Decision 6), and the average says what it divided by (Decision 12): additions SPEC.md 4.8 doesn't have.
3. **The heatmap shows the year the range ends in, up to today** (Decision 7): SPEC.md 4.8 says "for the year" without saying which.
4. **A Day range has no bars and no average** (Decision 18).
5. **Narrowing keeps the project list** (Decision 9): SPEC.md 4.8 says the whole screen narrows.

## Decisions

As before: any you don't answer counts as accepted. 1–16 are the plan's, built as recommended (16 with what the measurements found); 17–20 came up while building.

1. **Stats opens on this week** and keeps its range and narrowing while the window is open. Built as recommended.
2. **Switching kind keeps your place.** Built as recommended.
3. **`T` goes back to the range of the same kind with today**; a Custom range keeps its length and ends today. Built as recommended.
4. **Custom ranges are typed** in two fields; no calendar picker. Built as recommended.
5. **The bars group by week, month or year when days don't fit.** Built as recommended.
6. **Clicking a bar goes there.** Built as recommended.
7. **The heatmap shows the year the range ends in, up to today.** Built as recommended.
8. **The heatmap's shades are the year's quartiles.** Built as recommended.
9. **Narrowing keeps the project list as it was.** Built as recommended. Its cost: a click that narrows the range on screen reuses that read's list (one read, the narrowed one: 14 ms for ten years); moving to another range while narrowed reads twice (5 ms for a narrowed year, 37 ms for ten years).
10. **Archived projects are in the list.** Built as recommended.
11. **Top tasks are the 10 with the most time.** Built as recommended.
12. **The average says what it divides by.** Built as recommended.
13. **A running timer grows the numbers with the clock**, without re-reading or repainting of its own. Built as recommended.
14. **Percentages are of the range's total**, `<1%` under half a percent. Built as recommended.
15. **Stats writes nothing.** Built as recommended.
16. **The whole-history read stays over 10 ms**: 34 ms median on this busy PC (22 ms at best), nearly all of it `core`'s one read, which step 1 measured at 9–11 ms on a quieter PC. As the plan said, the time in `core`'s loop was looked into, and two contained changes saved only about 12%, so `core` is unchanged (see Measurements). Recommended: accept it, as step 1's open question 1 did: it's one read when a ten-year range is chosen, not a cost per frame (the window waits one frame of 20–35 ms after the click), every range up to a year is 2–5 ms, and a frame is 0.1 ms. The alternatives: (a) read Stats on a thread with a connection of its own, so the window never waits and the numbers appear a frame or two after the click (some code, and 1–2 MB more while Stats is open); (b) a table of day totals kept by `core` (step 1's option), fast for any range but to be kept right on every edit and every "day starts at" change; (c) the two `core` changes, for about 12%.
17. **The range is marked above the heatmap's weeks, not outlined square by square**, and today's square has a ring. Recommended: as built. Outlining every square of a month in a 53-week grid of 9-point squares made it hard to read; the line says which weeks, the hover says which day.
18. **A Day range shows only the total**: no bars (one bar would repeat the total) and no daily average (it equals the total). Recommended: as built.
19. **Top tasks' percentages are of what's shown**: the range's total, or the narrowed project's when narrowed, while the project list's are of all projects (the list isn't narrowed). Recommended: as built; "Fix login 46%" then means 46% of Webapp's time.
20. **egui's sub-pixel glyph bins are off, for every window** (`ui/style.rs`, one line). Recommended: as built. With them on, the font atlas filled up to four times as fast and could grow by 16 MB at a click, which took Stats to 45–59 MB in 4 of 7 RAM runs; with them off, no run jumped in four, and every screen's text needs fewer glyph images. The cost: glyphs sit on whole pixels, as most Windows text does; at 100% the text looks the same side by side (`just-let-me-cook-target\step6\crop-bin.png` and `crop-nobin.png`). It changes how every screen's text is placed, so it's yours to veto; the alternative is keeping the bins and accepting the occasional jump past 40 MB.

## Other findings

- **egui's font atlas can cost 16 MB at a click** (Decision 20, and Measurements): it doubles when full and is kept twice. Sub-pixel glyph bins (on by default in egui 0.35) made a number-heavy screen fill it four times as fast. Worth remembering for any future screen: keep to the existing text sizes.
- **Switching theme rebuilds egui's whole font atlas**: egui keeps its text options inside each theme's visuals (the dark and light defaults differ in how they blend text), so a live theme switch starts the atlas over. 2–4 MB here, once per switch; nothing to do about it short of giving both themes the same text options.
- **The PC ran everything about twice as slow as in step 5** this afternoon (0.8–1.3 GB free, other programs busy): the project page took 13.8 ms median (step 5: 7.4) and the switcher 6.4 ms (4.8), on unchanged code. Step 9's release numbers should be measured on a quiet PC, two runs each, as step 7 did for the hotkey.
- **Runs of the same query varied by up to 2×** from one run to the next (SQLite stepping through ten years of rows: 4.1–8.7 ms at best). Changes worth less than that can't be told apart on this PC by one run; the medians in the tables are from one run each.
- **The tour can now hover**: `hover <label>` moves the pointer onto a label without clicking, for hover texts.

## Open issues

1. **Custom over all ten years is over the 10 ms budget**: 34 ms median, 22 ms at best on a busy PC, almost all of it `core`'s read (Decision 16). Every range up to a year is 2–5 ms.
2. **The heatmap's squares are small at the default window size**: about 9 points apart in the left column of a 1100 × 720 window (up to 17 in a wider one, at least 5). The hover text gives each day's time, and a click opens it; worth a look by a person with a real mouse.
3. **A person using it**: everything was played by the tour; also high-DPI and a second monitor (the heatmap and bars are sized in points, so they should scale).
4. **No keyboard way to narrow or to move along the heatmap**; SPEC.md 4.12 asks only for `←`, `→` and `T`, which work.
5. **One `core` test fails on this PC's HDD**, as in steps 2–7: `shared_file::concurrent_writers_wait_for_each_other_and_keep_the_rules` ("database is locked"). The runs here used `-- --skip concurrent_writers`.
6. **Carried over**: from step 7, the icon resource linked by GNU ld only and the Win key not recordable; from step 5, a person using the switcher and the popup; from steps 3–4, scrolling while dragging near an edge, short entries hard to grab, mixed-DPI placement.

## SPEC.md changes (proposed, not made)

For your OK, besides steps 5 and 7's still waiting:
- 4.8, replacing its list:
  - "**Time range:** Day, Week, Month, Year or Custom (two typed dates), with `←` and `→` to move between periods and `T` to come back to today. Stats opens on this week and keeps its range while the window is open." (Decisions 1–4)
  - "**Totals:** total time and the daily average for the range. The average divides by the range's days up to today: days without time count, days still ahead don't. It says how many days that was." (Decision 12)
  - "**Per project:** a bar for each project, archived ones too, with hours and percentage." (Decisions 10, 14)
  - "**Per day:** bars split into project colors: one a day up to 62 days, then one a week, a month or a year so they fit. Clicking a bar opens that day in the Day view, that week in the Week view, or that month or year in Stats." (Decisions 5, 6)
  - "**Heatmap:** one square per day of the year the range ends in (up to today), shaded by the year's quartiles. Clicking a day opens it in Day view." (Decisions 7, 8)
  - "**Top tasks:** the 10 tasks with the most time in the range." (Decision 11)
  - "Clicking a project narrows the screen to that project; the project list stays, and clicking the project again shows all projects." (Decision 9)
- 6, the 10-year row: "No visible delay (queries under 10 ms) for every range up to a year; a Custom range over all ten years reads in one go (about 10–35 ms on the test laptop)." (Decision 16, if you accept it)
- 11, RAM with the window open: "… egui's sub-pixel glyph positions are off, which keeps the font atlas from growing by 16 MB at a time." (Decision 20)
- The status line at the top: steps 0–7 are built.

## Reproducing

```powershell
. .\scripts\env-gnu.ps1
$env:TEMP = 'F:\Desktop\Programiranje\just-let-me-cook-target\tmp'; $env:TMP = $env:TEMP
cargo test -- --skip concurrent_writers; cargo clippy --all-targets; cargo clippy --all-targets --features tour -p cook
cargo +stable-x86_64-pc-windows-msvc fmt --all --check     # after Remove-Item Env:RUSTUP_TOOLCHAIN
cargo build -p cook --bins --examples
```

Release builds go to `rel5`, as in steps 5 and 7 (the step 4 `release\cook.exe` may be running):

```powershell
. .\scripts\env-gnu.ps1 -TargetDir F:\Desktop\Programiranje\just-let-me-cook-target\rel5
cargo build --release -p cook --features tour     # copied to rel5\cook-tour.exe, for ram.ps1
cargo build --release -p cook; cargo clippy --release -p cook
$env:COOK_PERF_DB = 'F:\Desktop\Programiranje\just-let-me-cook-target\step2\cook-10y.db'
cargo test --release -p cook screens_with_ten_years -- --ignored --nocapture
cargo run --release -p cook-core --example perf     # core's own breakdown
```

The checks are PowerShell scripts in `just-let-me-cook-target\step6\`
(debug build except `ram.ps1`), each on scratch data folders under
`step6\data`: `screens.ps1 -Theme dark|light [-Narrow]`, `clicks.ps1`,
`demo.ps1` (starts `cook --demo` and quits it), `ram.ps1` (release). They
recompress their PNGs at the end (`recompress.py`); `crop.py` enlarges a
part of one.
