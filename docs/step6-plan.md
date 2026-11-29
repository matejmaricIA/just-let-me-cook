# Step 6 plan: stats and heatmaps

Written on 2026-11-28, after step 7. This is step 6 from SPEC.md section
10: "Stats and heatmaps", Windows only. It replaces the main window's Stats
placeholder (`View::Stats`, "Stats and heatmaps come in step 6.") with the
screen of SPEC.md 4.8. After this step every screen of the main window is
built; step 9 (release) comes next, step 8 (Ubuntu) later.

The rules come from SPEC.md 4.8 (the screen), 4.12 (`Ctrl+3`, `←`, `→`,
`T`), 3 (days, weeks, "day starts at", archived projects counting in
Stats), 6 (10 years of data under 10 ms, RAM, no idle repaints) and 7.1
(repaints). `core`'s stats (`Db::stats`, `Db::daily_totals`, `Period`,
`PeriodKind`) were built and tested in step 1. Steps 3–5 and 7's decisions
are confirmed or count as accepted; the plan assumes them.

As before, **any decision below you don't answer counts as accepted**.

## What gets built

### 1. The range (SPEC.md 4.8, 4.12)
- **Day, Week, Month, Year, Custom** as buttons at the top, with ‹ › and `←`/`→` to move to the previous or next one (`Period::step`: a Custom range moves by its own length). `T` and a **Today** button (shown when the range doesn't hold today) go back to the range of the same kind with today in it (Decision 3).
- The heading says which: `Wednesday, 25 November`, `23 – 29 Nov 2026`, `November 2026`, `2026`, `1 Oct – 25 Nov 2026`.
- **Stats opens on this week** and keeps its range and narrowing while the window is open (Decision 1). Switching kind keeps your place (Decision 2).
- **Custom** shows two date fields, From and To, filled with the range on screen when Custom is clicked, typed as `2026-11-01`, `1.11.2026`, `1.11.`, `1 Nov 2026` or `1 Nov` (Decision 4). A wrong date is said under the field and not used; From after To is swapped.
- Week ranges follow the "week starts on" setting, and every day is a logical day ("day starts at"). After a Settings change the range is fitted again (a Monday week becomes the Sunday week that holds today, or its first day).

### 2. Totals (SPEC.md 4.8)
- **Total** for the range, and the **daily average**: the total divided by the range's days up to today, so days without time count and days still ahead don't (`Period::elapsed_days`, step 1's rule). It says what it divided by: "4h 54m a day over 5 days", "… so far" while the range goes on past today, and "–" for a range entirely ahead (Decision 12).

### 3. Per project (SPEC.md 4.8)
- A row per project with time in the range, most first: its dot, name, hours and percentage of the range's total, and a bar of that share, as in the Day view. Archived projects are listed with the others (Decision 10).
- **Clicking a project narrows the whole screen to it** (Decision 9): the totals, the bars, the heatmap and the top tasks show only that project; the list stays, with that project highlighted and the others faded. A chip by the heading (`● Webapp ×`) says so; clicking it, or the project again, shows all projects; clicking another switches.

### 4. Per day (SPEC.md 4.8)
- **Bars split into project colors**, stacked most time at the bottom, scaled to the longest bar, with a few hour lines. Hovering a bar says its date, total and each project's share.
- **One bar per day up to 62 days**; longer ranges get one per week (a Year: 53), then per month, then per year, so the bars always fit the width (Decision 5). A Day range has no bars (one bar would only repeat the total).
- Clicking a day's bar opens it in the Day view; a week's opens the Week view; a month's or a year's switches Stats to it (Decision 6).

### 5. The year heatmap (SPEC.md 4.8)
- **One square per day of the year**, a column per week (starting on the week-start setting) and a row per weekday, month names above. The year is the one the range ends in, up to today (Decision 7); the range's days are outlined.
- **Shades** (Decision 8): empty days faint, the others in four steps by the year's quartiles, in the accent color or the narrowed project's. A legend "Less ▫▫▫▫ More". Hovering a square says `Wed 25 Nov 2026 · 6h 10m`.
- **Clicking a day opens it in the Day view.**

### 6. Top tasks (SPEC.md 4.8)
- **The 10 tasks with the most time in the range** (Decision 11): each with its project's dot and name, its time and its share of the range. Time without a task isn't listed; neither is a deleted task's (its entries lost the link, SPEC.md 3).

### 7. A running timer
- Totals that include the running timer grow with the clock between reads, as `Snapshot::week_secs` and `grown` do: the total, the average, the running project's row, today's bar and heatmap square, and the running task (Decision 13). Nothing grows for a range that doesn't hold now, or when the screen is narrowed to another project. The screen asks for no repaints of its own: the main window already repaints once a second while a timer runs (the sidebar's clock), and otherwise only on input.

## How it's built

As in steps 3–7: plain data and rules without egui in a tested module, the
screen drawn on top, timed repaints only through `ui/repaint.rs`, fixed
`TextEdit::id`s for the Custom fields, colors from
`style::tokens(ui.visuals().dark_mode)` every frame (the theme switches
live), and tour labels through `tour::note_spot`. Stats writes nothing, so
there are no `Action`s and no "changed"; it re-reads when the main window
does (its own writes, "changed" from the background process, a Settings
change) and when its range or narrowing changes.

| File | What |
|---|---|
| `src/ui/stats.rs` (new) | Plain data and rules: the screen's state (range, narrowing, Custom fields), `StatsData::load` (one `Db::stats`, a second while narrowed, `Db::daily_totals` for the heatmap unless the range already covers its year, the top tasks' titles), switching kind and `T`, fitting the range after a Settings change, typed dates, the bars' grouping, the heatmap's layout and shades, what grows with a running timer, and the texts (headings, the average, percentages) |
| `src/ui/stats_view.rs` (new) | The screen: range buttons and fields, totals, bars, per-project list, heatmap, top tasks; hover texts; clicks |
| `src/ui/main_window.rs` | `View::Stats` drawn and loaded (`load_view`, `reload`, a new day), `←`/`→`/`T` on Stats, clicks from Stats into the Day and Week views, tour stops |
| `src/ui/data.rs` | Month names shared (`month_name`) |
| `src/ui/tour.rs` | Stats scripts; labels for its controls (`range Week`, `prev range`, `custom-from`, `project Webapp`, `heat 2026-11-25`, `bar 3`, `widen`) |
| `src/ui/perf_tests.rs` | Stats on 10 years of data: each range kind, narrowed, Custom over all ten years, and what each frame computes |

`core` should need no changes (Decision 16 says what happens if the
whole-history read is over budget). No new crates.

## Tests

Unit tests in `ui/stats.rs`, on in-memory databases with a frozen clock in
CET, as in `ui/data.rs`:
- **Ranges**: switching kind keeps your place (Week of today → Month of today; Year 2024 → Month → December 2024); `T` for each kind, Custom keeping its length; fitting after the week start changes; the headings.
- **Typed dates**: `2026-11-01`, `1.11.2026`, `1.11.`, `1.11`, `1 Nov 2026`, `1 nov`, `Nov 1` yes; `31.2.2026`, `13.13.`, `soon`, `` no; what's shown reads back.
- **The average's rule**: a past week divides by 7, this week (Wednesday) by 3 with "so far", next week shows "–", a month with empty days counts them.
- **"Day starts at" and "week starts on"**: work at 01:00–02:00 with the day starting at 04:00 lands on the day before's bar and heatmap square; a Sunday week's bars and the heatmap's rows start on Sunday.
- **A running timer**: the total, the average, the project's row (and its order), today's bar and square and the task grow by the time since the read; nothing grows for last week, or narrowed to another project.
- **Narrowing**: the totals, bars, heatmap and top tasks only the project's; the list unchanged.
- **The bars' grouping**: 62 days by day, 63 by week, a Year 53 weeks (partial ones at the ends, following week start), 3 years by month, 13 years by year; the totals of the groups add up to the range's.
- **The heatmap**: 365 and 366 squares, the column and row of 1 January and 31 December for both week starts, the month labels' columns, the year chosen for each kind of range, the shades' steps from quartiles (and all days equal, one day, none).
- **Top tasks**: the 10 with the most time, their titles and projects; a deleted task's time not listed; percentages (`36%`, `<1%`, `100%`).

By hand, with the developer tour (debug build, no screen capture):
- **Screens in both themes**, on `cook --demo`'s data and on 10 years of data: each range kind, Custom (and a wrong date), narrowed, the heatmap with a hover, an empty range, the first-launch database.
- **A click script**: Stats from the sidebar → Month → ‹ → Today → Year → a project (narrowed) → another → the chip's × → Custom typed → a heatmap day (the Day view on that day) → `Ctrl+3` (back where it was) → a week's bar (the Week view). Each step checked by a trace mark naming the range and project on screen, and by the screenshots.

## Budgets to re-measure

On the release build (`rel5`):
- **Queries under 10 ms with 10 years of data** (`ui/perf_tests.rs` with `COOK_PERF_DB`): every range kind's whole read, narrowed, and **Custom over all ten years** (step 1 measured `core`'s part at 9–11 ms), plus what each frame computes.
- **RAM with the Stats screen open ≤ 40 MB** (the per-screen RAM tour on 10 years of data: each range, narrowed, the heatmap hovered).
- **No repaints while idle** on Stats without a timer (0 frames in 5 s), and only the sidebar's clock with one (5 in 5 s).
- **`cook.exe` ≤ 10 MB** (5.40 MB now).

Not re-measured: the hotkey latency (`scripts/measure.ps1`), since this step doesn't touch the hotkey or the switcher.

## Decisions to settle (with recommendations)

Any you don't answer counts as accepted.

1. **Stats opens on this week**, and keeps its range and narrowing while the window is open (leaving for the Day view and coming back with `Ctrl+3` returns to it). Recommended: the same span as the sidebar's hours, and a click on Month away. The alternative is opening on this month.
2. **Switching kind keeps your place**: the new range holds today if the old one did, otherwise the old one's last day (Year 2024 → Month gives December 2024). Recommended.
3. **`T` goes back to the range of the same kind with today in it**; a Custom range keeps its length and ends today. Recommended.
4. **Custom ranges are typed**: two fields, From and To, taking `2026-11-01`, `1.11.2026`, `1.11.`, `1 Nov 2026` or `1 Nov` (this year), shown as `1 Nov 2026`, used on `Enter` or when the field loses the keyboard. No calendar picker: egui has none without a new crate (and `chrono`), and drawing one is a lot of code for a rarely used range. Recommended. Ranges into the future are allowed (the average still counts only days up to today).
5. **The bars group by week, month or year when days don't fit**: one per day up to 62 days, per week up to 106 weeks (a Year shows 53), per month up to 12 years, then per year; a Day range has none. Recommended over 365 hair-thin bars or a scrolling strip: the heatmap already shows every day of the year. SPEC.md 4.8 says "daily bars".
6. **Clicking a bar goes there**: a day's opens the Day view (like the heatmap), a week's the Week view, a month's or a year's switches Stats to that month or year. Recommended: one rule, "click to see it closer". The alternative is bars that only show their hover text.
7. **The heatmap shows the year the range ends in, up to today** (a Week or Month: its year; a Year: that year; a Custom range running into next year: this year). It follows the range: no arrows of its own; Year and ‹ › move it. The range's days are outlined on it. Recommended. The alternative is always the last 12 months.
8. **The heatmap's shades are the year's quartiles**: four steps by the days with time (a quarter of them in each), so every year and every narrowed project shows its own contrast; empty days are faint; hovering a square gives the exact time. Recommended. The alternative is fixed steps (under 2 h, 2–4, 4–6, over 6), which compare across years but leave a small project's year all pale.
9. **Narrowing keeps the per-project list as it was**, the chosen project highlighted and the others faded, so a click on another switches and a click on it (or the chip's ×) widens again; the narrowing stays when the range changes. Recommended: a list of one project at 100% says nothing. It costs a second read while narrowed (the un-narrowed one, for the list).
10. **Archived projects are in the list** with the others, by time, the name faded with "archived" after it; they can be narrowed to like any project. Recommended: SPEC.md 3 says their time still counts in Stats, and the list should add up to the total.
11. **Top tasks are the 10 with the most time**, each with its project, time and share; time without a task isn't listed. Recommended.
12. **The average says what it divides by**: "4h 54m a day over 5 days", "… so far" when the range goes on past today, "–" for a range entirely ahead. Recommended: SPEC.md 4.8's rule is easy to misread otherwise (a Monday morning's weekly average looks huge or tiny).
13. **A running timer grows the numbers with the clock**, without re-reading or repainting of its own (the main window's once-a-second frame for the sidebar's clock draws them). Recommended.
14. **Percentages are of the range's total**, rounded, with "<1%" under half a percent. Recommended.
15. **Stats writes nothing**, so it has no undo steps and sends no "changed". Recommended (as SPEC.md has it).
16. **If the read of Custom over ten years is over 10 ms**, I look for the time in `core`'s stats loop first (step 1 found ~4 ms is SQLite reading the index and the rest splitting and adding up), and change `core` only if that's where it is. Recommended. Not on the table: a cache table of day totals (step 1's open question 1), which would have to be kept right on every edit and setting change.

## Done looks like

- Everything in SPEC.md 4.8 works on real data, and `←`, `→`, `T` and `Ctrl+3` as in 4.12: unit tests for the rules outside egui (above), tour screenshots in both themes on demo data and on 10 years of data, and the click script checked with its trace marks.
- `cargo test` passes (except the known HDD test), `cargo clippy --all-targets` is clean (also `--features tour -p cook`, and `cargo clippy --release -p cook`), `cargo +stable-x86_64-pc-windows-msvc fmt --all --check` passes.
- Budgets re-measured as above.
- `docs/step6-results.md` in the same shape as step 7's. SPEC.md not edited without your OK; nothing committed.

## Lessons from steps 3–7 that apply

- **Fixed `TextEdit::id`s** for the Custom fields: the message under them comes and goes, and the fields appear only for Custom.
- **Single-key shortcuts must not fire while typing**: `←`, `→` and `T` already check `text_edit_focused`, which covers the date fields.
- **Colors every frame**: the theme switches live (step 7), so nothing caches a `Tokens` or a project color.
- **Timed repaints only through `repaint.rs`**; Stats needs none of its own. A tooltip stays open while the pointer rests on its widget: hover texts only when `hovered()`.
- **Keep the per-frame work small**: with a timer running the screen is drawn once a second, so the read happens on load and each frame only adds the running timer's time; only visible rows of a long project list are laid out.
- **Never touch instances you didn't start**: test instances on their own `COOK_DATA_DIR` folders, release builds in `rel5`, nothing in `%APPDATA%` or `%TEMP%` on C:.
