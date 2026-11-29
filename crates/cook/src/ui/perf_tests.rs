//! What each screen of the main window reads, timed on a big database
//! (SPEC.md 6: "any screen with 10 years of data, queries under 10 ms").
//! Ignored by default; run it in release on a copy of the 10-year database
//! from `cargo run --release -p cook-core --example perf -- --keep`:
//!
//! ```text
//! $env:COOK_PERF_DB = 'F:\...\cook-10y.db'
//! cargo test --release -p cook screens_with_ten_years -- --ignored --nocapture
//! ```

use std::time::Instant;

use cook_core::Db;
use cook_core::jiff::ToSpan;

use super::data::{DayData, LogData, ProjectData, Snapshot, log_rows};
use super::week::WeekData;

/// Runs `f` `n` times; returns (first, min, median, max) in milliseconds.
fn time<T>(n: usize, mut f: impl FnMut() -> T) -> (f64, f64, f64, f64) {
    let mut ms: Vec<f64> = (0..n)
        .map(|_| {
            let t = Instant::now();
            std::hint::black_box(f());
            t.elapsed().as_secs_f64() * 1000.0
        })
        .collect();
    let first = ms[0];
    ms.sort_by(f64::total_cmp);
    (first, ms[0], ms[n / 2], ms[n - 1])
}

#[test]
#[ignore = "needs COOK_PERF_DB; run in release"]
fn screens_with_ten_years() {
    let source = std::env::var_os("COOK_PERF_DB").expect("set COOK_PERF_DB to a big cook.db");
    let dir = std::env::temp_dir().join(format!("cook-screens-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("cook.db");
    std::fs::copy(&source, &file).unwrap();

    let open = Instant::now();
    let db = Db::open(&file).unwrap();
    println!("open: {:.2} ms", open.elapsed().as_secs_f64() * 1000.0);
    let snap = Snapshot::load(&db).unwrap();
    // The project with the most time: the heaviest project page and Log.
    let biggest = snap
        .projects
        .iter()
        .max_by_key(|p| db.project_total(p.id, None).unwrap_or(0))
        .unwrap()
        .id;
    let entries = db.project_entries(biggest, None, usize::MAX).unwrap().len();
    println!(
        "{} projects; the biggest has {entries} entries",
        snap.projects.len()
    );

    let n = 101;
    let report = |name: &str, (first, min, median, max): (f64, f64, f64, f64)| {
        println!(
            "{name:<44} first {first:>6.2}  min {min:>6.2}  median {median:>6.2}  max {max:>6.2} ms"
        );
    };
    report(
        "sidebar (Snapshot::load)",
        time(n, || Snapshot::load(&db).unwrap()),
    );
    report(
        "Day view, today",
        time(n, || DayData::load(&db, &snap.cal, snap.today).unwrap()),
    );
    let past = snap.today.checked_sub(8.years()).unwrap();
    report(
        "Day view, 8 years back",
        time(n, || DayData::load(&db, &snap.cal, past).unwrap()),
    );
    report(
        "project page: header and tasks",
        time(n, || ProjectData::load(&db, &snap, biggest).unwrap()),
    );
    report(
        "project page: notes",
        time(n, || db.project_notes(biggest).unwrap()),
    );
    report(
        "Log tab: first page",
        time(n, || LogData::load(&db, &snap.cal, biggest, 0).unwrap()),
    );
    let mut log = LogData::load(&db, &snap.cal, biggest, 0).unwrap();
    report(
        "Log tab: next page",
        time(21, || {
            let mut l = LogData {
                project: log.project,
                entries: log.entries.clone(),
                more: log.more,
                rows: Vec::new(),
            };
            l.load_more(&db, &snap.cal).unwrap();
            l
        }),
    );
    while log.more {
        log.load_more(&db, &snap.cal).unwrap();
    }
    report(
        &format!("Log tab: rows for all {} entries", log.entries.len()),
        time(21, || log_rows(&log.entries, &snap.cal, snap.loaded_at)),
    );
    let day = DayData::load(&db, &snap.cal, snap.today).unwrap();
    report(
        "Day view: totals (each repaint)",
        time(n, || day.totals(snap.loaded_at)),
    );
    let day_start = snap.settings.day_start_minutes;
    report(
        "Week view, this week",
        time(n, || {
            WeekData::load(&db, &snap.cal, day_start, snap.today).unwrap()
        }),
    );
    report(
        "Week view, 8 years back",
        time(n, || {
            WeekData::load(&db, &snap.cal, day_start, past).unwrap()
        }),
    );
    let week = WeekData::load(&db, &snap.cal, day_start, snap.today).unwrap();
    let now = snap.loaded_at.as_second();
    println!("this week: {} entries", week.entries.len());
    report(
        "Week view: pieces and totals (each repaint)",
        time(n, || (week.pieces(now), week.totals(now))),
    );
    report(
        "switcher: everything it reads (Data::load)",
        time(n, || super::switcher::Data::load(&db).unwrap()),
    );
    let data = super::switcher::Data::load(&db).unwrap();
    println!("switcher: {} projects and open tasks", data.items.len());
    report(
        "switcher: the list for \"web\" (each keystroke)",
        time(n, || super::switcher::rows(&data, "web")),
    );

    // Step 6: the Stats screen. Each read is everything the screen reads
    // for a range (`StatsData::load`); "each frame" is what a repaint
    // computes from it with a running timer.
    use super::stats::StatsData;
    use cook_core::Period;
    let stats = |p: Period, project| StatsData::load(&db, &snap, p, project, None).unwrap();
    let first_entry = db
        .entries_between(cook_core::jiff::Timestamp::UNIX_EPOCH, snap.loaded_at)
        .ok()
        .and_then(|e| e.first().map(|e| snap.cal.date_of(e.start)))
        .unwrap_or(snap.today);
    let all_time = Period::custom(first_entry, snap.today);
    println!(
        "all time: {} to {} ({} days)",
        all_time.first,
        all_time.last,
        all_time.day_count()
    );
    for (name, period) in [
        ("Stats: Day (today)", Period::day(snap.today)),
        ("Stats: Week (this week)", snap.week),
        ("Stats: Month (this month)", Period::month(snap.today)),
        ("Stats: Year (this year)", Period::year(snap.today)),
        (
            "Stats: Year, 8 years back",
            Period::year(snap.today.checked_sub(8.years()).unwrap()),
        ),
        ("Stats: Custom, all ten years", all_time),
    ] {
        report(name, time(n, || stats(period, None)));
    }
    report(
        "Stats: Year, narrowed to the biggest project",
        time(n, || stats(Period::year(snap.today), Some(biggest))),
    );
    report(
        "Stats: Custom, all ten years, narrowed",
        time(n, || stats(all_time, Some(biggest))),
    );
    let on_screen = stats(all_time, None);
    report(
        "Stats: all ten years, a click narrows it",
        time(n, || {
            StatsData::load(&db, &snap, all_time, Some(biggest), Some(&on_screen)).unwrap()
        }),
    );
    // Its parts: core's one read, and the heatmap's year on its own.
    report(
        "  core: Db::stats, all ten years",
        time(n, || db.stats(&snap.cal, &all_time, None).unwrap()),
    );
    report(
        "  core: Db::stats, all ten years, narrowed",
        time(n, || db.stats(&snap.cal, &all_time, Some(biggest)).unwrap()),
    );
    let core_long = db.stats(&snap.cal, &all_time, None).unwrap();
    let order: Vec<_> = core_long.by_project.iter().map(|p| p.0).collect();
    report(
        "  the bars: ten years of days into months",
        time(n, || {
            super::stats::group(
                &core_long.days,
                super::stats::Unit::Month,
                snap.cal.week_start(),
                &order,
            )
        }),
    );
    report(
        "  the top tasks' titles (10 x Db::task)",
        time(n, || {
            core_long
                .by_task
                .iter()
                .take(10)
                .map(|&(id, _)| db.task(id).unwrap().title.len())
                .sum::<usize>()
        }),
    );
    report(
        "  core: Db::daily_totals, this year",
        time(n, || {
            db.daily_totals(&snap.cal, &Period::year(snap.today), None)
                .unwrap()
        }),
    );
    let year = stats(Period::year(snap.today), None);
    let long = stats(all_time, None);
    for (name, data) in [
        ("Stats: each frame, Year", &year),
        ("Stats: each frame, all ten years", &long),
    ] {
        let now = data.loaded_at + 90.seconds();
        report(
            name,
            time(n, || {
                let g = data.growth(&snap, now);
                let rows = data.project_rows(&g);
                let bars = data.bars_now(&g).len();
                let tasks = data.top_tasks(&g);
                let heat: i64 = (0..data.heat.secs.len())
                    .map(|i| i64::from(data.heat.shade(data.square(i, &g))))
                    .sum();
                (rows.len(), bars, tasks.len(), heat, data.average(&g))
            }),
        );
    }
    println!(
        "all ten years: {} projects, {} bars ({:?}), {} top tasks",
        long.projects.len(),
        long.bars.len(),
        long.unit,
        long.top_tasks(&Default::default()).len()
    );

    drop(db);
    let _ = std::fs::remove_dir_all(&dir);
}
