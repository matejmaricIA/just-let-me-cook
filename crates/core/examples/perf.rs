//! "Any screen with 10 years of data: queries under 10 ms" (SPEC.md 6).
//!
//! Generates ten years of realistic entries in a fresh database file, then
//! times the queries behind each screen. Run it in a release build:
//!
//! ```text
//! cargo run --release -p cook-core --example perf            # ~6 entries a day
//! cargo run --release -p cook-core --example perf -- --heavy # ~15 entries a day
//! ```
//!
//! Times are in the CET zone, with "now" fixed at 2026-11-25 15:00, a
//! Wednesday, so runs are comparable. The file goes to the temp folder and
//! is deleted afterwards (pass `--keep` to keep it).

use std::time::{Duration, Instant};

use cook_core::jiff::civil::{Date, DateTime, Weekday, date};
use cook_core::jiff::tz::TimeZone;
use cook_core::jiff::{Timestamp, ToSpan};
use cook_core::{Calendar, Db, Period, ProjectId, Settings};
use rusqlite::{Connection, params};

const YEARS: i16 = 10;
const RUNS: usize = 101;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let heavy = args.iter().any(|a| a == "--heavy");
    let keep = args.iter().any(|a| a == "--keep");
    let path = std::env::temp_dir().join(format!("cook-perf-{}.db", std::process::id()));
    let tz = TimeZone::posix("CET-1CEST,M3.5.0,M10.5.0/3").unwrap();
    let now = local(&tz, date(2026, 11, 25).at(15, 0, 0, 0));

    // ---- generate ----------------------------------------------------------
    let t0 = Instant::now();
    drop(Db::open(&path).unwrap()); // creates the schema
    let info = generate(&path, &tz, now, heavy);
    let gen_time = t0.elapsed();
    let file_mb = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0) as f64 / 1_048_576.0;

    // ---- measure -----------------------------------------------------------
    let t_open = Instant::now();
    let mut db = Db::open(&path).unwrap();
    let open_time = t_open.elapsed();
    db.set_time_zone(tz.clone());
    db.set_clock(Some(now));
    db.save_settings(&Settings {
        day_start_minutes: 0,
        week_start: Weekday::Monday,
        ..Settings::default()
    })
    .unwrap();
    let cal: Calendar = db.calendar().unwrap();
    let today = cal.today(now);
    let day = Period::day(today);
    let week = cal.week(today);
    let month = Period::month(today);
    let year = Period::year(today);
    let all = Period::custom(date(2026 - YEARS, 11, 25), today);
    let (day_from, day_to) = cal.period_range(&day);
    let (week_from, week_to) = cal.period_range(&week);
    let big = info.biggest_project;
    let old_day = Period::day(date(2018, 3, 14));

    println!(
        "Data: {} entries ({} deleted), {} tasks, {} projects over {} years; file {:.1} MB; generated in {:.1} s",
        info.entries,
        info.deleted,
        info.tasks,
        info.projects,
        YEARS,
        file_mb,
        gen_time.as_secs_f64()
    );
    println!(
        "Biggest project: {} entries. Open existing file: {:.2} ms\n",
        info.biggest_entries,
        ms(open_time)
    );
    println!("| Query | first (ms) | min (ms) | median (ms) | max (ms) | rows |");
    println!("|---|---:|---:|---:|---:|---:|");

    let mut screens: Vec<(&str, f64)> = Vec::new();
    macro_rules! time {
        ($name:expr, $e:expr) => {{
            let (first, min, median, max, rows) = bench(|| $e);
            println!(
                "| {} | {:.2} | {:.2} | {:.2} | {:.2} | {} |",
                $name, first, min, median, max, rows
            );
            median
        }};
    }

    // Sidebar, shown with every screen.
    let sidebar = time!("sidebar: projects()", db.projects().unwrap().len())
        + time!(
            "sidebar: running()",
            db.running().unwrap().is_some() as usize
        )
        + time!(
            "sidebar: stats(week) per project",
            db.stats(&cal, &week, None).unwrap().by_project.len()
        );
    screens.push(("Sidebar", sidebar));

    let d = time!(
        "Day: entries_between(day)",
        db.entries_between(day_from, day_to).unwrap().len()
    ) + time!(
        "Day: stats(day)",
        db.stats(&cal, &day, None).unwrap().by_project.len()
    ) + time!(
        "Day: tasks_done_between(day)",
        db.tasks_done_between(day_from, day_to).unwrap().len()
    );
    screens.push(("Day view (today)", d));
    let (od_from, od_to) = cal.period_range(&old_day);
    let od = time!(
        "Day 2018-03-14: entries_between",
        db.entries_between(od_from, od_to).unwrap().len()
    ) + time!(
        "Day 2018-03-14: stats",
        db.stats(&cal, &old_day, None).unwrap().by_project.len()
    );
    screens.push(("Day view (8 years back)", od));

    let w = time!(
        "Week: entries_between(week)",
        db.entries_between(week_from, week_to).unwrap().len()
    ) + time!(
        "Week: stats(week)",
        db.stats(&cal, &week, None).unwrap().days.len()
    );
    screens.push(("Week view", w));

    let sm = time!(
        "Stats: stats(month)",
        db.stats(&cal, &month, None).unwrap().by_task.len()
    ) + time!(
        "Stats: daily_totals(year) heatmap",
        db.daily_totals(&cal, &year, None).unwrap().len()
    );
    screens.push(("Stats, Month (+ year heatmap)", sm));
    let sy = time!(
        "Stats: stats(year)",
        db.stats(&cal, &year, None).unwrap().by_task.len()
    ) + time!(
        "Stats: daily_totals(year) heatmap ",
        db.daily_totals(&cal, &year, None).unwrap().len()
    );
    screens.push(("Stats, Year (+ heatmap)", sy));
    let sp = time!(
        "Stats: stats(year, one project)",
        db.stats(&cal, &year, Some(big)).unwrap().by_task.len()
    ) + time!(
        "Stats: daily_totals(year, one project)",
        db.daily_totals(&cal, &year, Some(big)).unwrap().len()
    );
    screens.push(("Stats, Year narrowed to the biggest project", sp));
    let sa = time!(
        "Stats: stats(all 10 years)",
        db.stats(&cal, &all, None).unwrap().days.len()
    );
    screens.push(("Stats, Custom = all 10 years", sa));
    time!(
        "  of which: daily_totals(all 10 years)",
        db.daily_totals(&cal, &all, None).unwrap().len()
    );
    time!(
        "  of which: 10 years of day boundaries",
        all.dates()
            .map(|d| cal.day_range(d).0.as_second() as usize & 1)
            .sum()
    );
    time!("  of which: entries_between(10 years)", {
        let (f, t) = cal.period_range(&all);
        db.entries_between(f, t).unwrap().len()
    });
    {
        let raw = Connection::open(&path).unwrap();
        let (f, t) = cal.period_range(&all);
        let sql = "SELECT started_at, COALESCE(ended_at, ?3), project_id, task_id FROM entries
                   WHERE deleted_at IS NULL AND started_at >= ?1 AND started_at < ?2";
        time!("  SQLite alone: step 10 years of rows", {
            let mut stmt = raw.prepare_cached(sql).unwrap();
            let mut rows = stmt
                .query(params![f.as_second(), t.as_second(), now.as_second()])
                .unwrap();
            let mut n = 0;
            while rows.next().unwrap().is_some() {
                n += 1;
            }
            n
        });
        time!("  SQLite alone: + read times and ID text", {
            let mut stmt = raw.prepare_cached(sql).unwrap();
            let mut rows = stmt
                .query(params![f.as_second(), t.as_second(), now.as_second()])
                .unwrap();
            let mut n = 0;
            while let Some(r) = rows.next().unwrap() {
                let (a, b): (i64, i64) = (r.get(0).unwrap(), r.get(1).unwrap());
                n += (b - a) as usize & 1;
                n += r.get_ref(2).unwrap().as_str().unwrap().len() & 1;
                n += r
                    .get_ref(3)
                    .unwrap()
                    .as_str_or_null()
                    .unwrap()
                    .map_or(0, |s| s.len() & 1);
            }
            n
        });
        time!("  SQLite alone: + parse both UUIDs", {
            let mut stmt = raw.prepare_cached(sql).unwrap();
            let mut rows = stmt
                .query(params![f.as_second(), t.as_second(), now.as_second()])
                .unwrap();
            let mut n = 0;
            while let Some(r) = rows.next().unwrap() {
                let p: ProjectId = r.get(2).unwrap();
                let t: Option<cook_core::TaskId> = r.get(3).unwrap();
                n += (p.0.as_bytes()[0] as usize + t.map_or(0, |t| t.0.as_bytes()[0] as usize)) & 1;
            }
            n
        });
    }
    let tzdb = Calendar::new(TimeZone::get("Europe/Zagreb").unwrap(), 0, Weekday::Monday);
    time!(
        "  10 years of day boundaries, IANA tzdb zone",
        all.dates()
            .map(|d| tzdb.day_range(d).0.as_second() as usize & 1)
            .sum()
    );

    let pp = time!(
        "Project: project_total(all time)",
        db.project_total(big, None).unwrap() as usize / 3600
    ) + time!(
        "Project: project_total(week)",
        db.project_total(big, Some((week_from, week_to))).unwrap() as usize / 3600
    ) + time!(
        "Project: project_notes()",
        db.project_notes(big).unwrap().len()
    ) + time!("Project: tasks(project)", db.tasks(big).unwrap().len())
        + time!(
            "Project: project_entries(200) Log",
            db.project_entries(big, None, 200).unwrap().len()
        );
    screens.push(("Project page (biggest project)", pp));
    time!(
        "Project: project_entries(all) Log",
        db.project_entries(big, None, usize::MAX).unwrap().len()
    );
    time!(
        "Project: project_delete_summary()",
        db.project_delete_summary(big).unwrap().entries as usize
    );

    let sw = time!("Switcher: projects()", db.projects().unwrap().len())
        + time!("Switcher: open_tasks()", db.open_tasks().unwrap().len())
        + time!(
            "Switcher: last_entry()",
            db.last_entry().unwrap().is_some() as usize
        );
    screens.push(("Switcher", sw));

    // Writes, each its own transaction with a disk sync.
    let p = db
        .projects()
        .unwrap()
        .into_iter()
        .find(|p| !p.is_archived())
        .unwrap()
        .id;
    let mut flip = 0i64;
    let ws = time!("Write: start() (stops the running one)", {
        flip += 120;
        db.set_clock(Some(now + flip.seconds()));
        db.start(p, None, "").unwrap();
        1
    });
    screens.push(("Start a timer (write + sync)", ws));

    println!("\n| Screen (sum of its query medians) | ms | budget |");
    println!("|---|---:|---|");
    for (name, total) in &screens {
        println!(
            "| {name} | {total:.2} | {} |",
            if *total < 10.0 { "under 10 ms" } else { "OVER" }
        );
    }

    drop(db);
    if keep {
        println!("\nKept {}", path.display());
    } else {
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
        }
    }
}

/// First run, then min, median and max over RUNS runs, in ms, plus the row
/// count. The min is the code's own cost; the median includes whatever else
/// the machine was doing.
fn bench(mut f: impl FnMut() -> usize) -> (f64, f64, f64, f64, usize) {
    let mut times = Vec::with_capacity(RUNS);
    let mut rows = 0;
    for _ in 0..RUNS {
        let t = Instant::now();
        rows = std::hint::black_box(f());
        times.push(t.elapsed());
    }
    let first = ms(times[0]);
    times.sort();
    (
        first,
        ms(times[0]),
        ms(times[RUNS / 2]),
        ms(times[RUNS - 1]),
        rows,
    )
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn local(tz: &TimeZone, dt: DateTime) -> Timestamp {
    tz.to_ambiguous_timestamp(dt).compatible().unwrap()
}

// ---- data generation ----------------------------------------------------------

struct Info {
    entries: usize,
    deleted: usize,
    tasks: usize,
    projects: usize,
    biggest_project: ProjectId,
    biggest_entries: usize,
}

/// A small deterministic PRNG (xorshift64*), so runs are repeatable.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn range(&mut self, lo: i64, hi: i64) -> i64 {
        lo + self.below((hi - lo + 1) as u64) as i64
    }
    fn chance(&mut self, p: f64) -> bool {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64 <= p
    }
}

struct GenProject {
    id: String,
    first: Date,
    last: Date,
    tasks: Vec<GenTask>,
    entries: usize,
}

struct GenTask {
    id: String,
    first: Date,
    last: Date,
}

const WORDS: &[&str] = &[
    "fix", "login", "review", "refactor", "meeting", "notes", "draft", "chapter", "tests",
    "deploy", "bug", "design", "call", "email", "plan", "sync", "docs", "api", "layout", "cleanup",
    "research", "reading",
];

fn generate(path: &std::path::Path, tz: &TimeZone, now: Timestamp, heavy: bool) -> Info {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let mut c = Connection::open(path).unwrap();
    let tx = c.transaction().unwrap();
    let start = date(2026 - YEARS, 11, 25);
    let today = date(2026, 11, 25);
    let total_days = (today - start).get_days() as i64;
    let day = |i: i64| start.checked_add(i.days()).unwrap();
    let ms = now.as_millisecond();

    // Two long-running projects, plus ~40 that each last a few months to
    // three years, staggered so about 6 are active at a time.
    let mut projects: Vec<GenProject> = Vec::new();
    projects.push(GenProject {
        id: uuid(),
        first: start,
        last: today,
        tasks: vec![],
        entries: 0,
    });
    projects.push(GenProject {
        id: uuid(),
        first: start,
        last: today,
        tasks: vec![],
        entries: 0,
    });
    let mut i = -200;
    while i < total_days {
        let len = rng.range(90, 1100);
        let first = day(i.max(0));
        let last = day((i + len).min(total_days));
        projects.push(GenProject {
            id: uuid(),
            first,
            last,
            tasks: vec![],
            entries: 0,
        });
        i += rng.range(40, 120);
    }
    for (n, p) in projects.iter_mut().enumerate() {
        let archived = (p.last < today.checked_sub(60.days()).unwrap())
            .then(|| local(tz, p.last.at(18, 0, 0, 0)));
        tx.execute(
            "INSERT INTO projects (id, name, color, notes, sort_order, archived_at, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                p.id,
                format!("Project {n}"),
                (n % 12) as i64,
                "# Notes\n- [ ] something\n".repeat(20),
                n as i64,
                archived.map(|t| t.as_second()),
                local(tz, p.first.at(8, 0, 0, 0)).as_second(),
                ms
            ],
        )
        .unwrap();
        // Tasks: one every ~6 days of the project's life, each open for
        // 3-40 days; most get an estimate, finished ones are done.
        let span = (p.last - p.first).get_days() as i64;
        let mut t = 0;
        while t <= span {
            let tfirst = p.first.checked_add(t.days()).unwrap();
            let tlast = p
                .first
                .checked_add((t + rng.range(3, 40)).min(span).days())
                .unwrap();
            let id = uuid();
            let done = (tlast < today && rng.chance(0.9))
                .then(|| local(tz, tlast.at(17, 0, 0, 0)).as_second());
            let estimate = rng.chance(0.5).then(|| rng.range(1, 16) * 1800);
            tx.execute(
                "INSERT INTO tasks (id, project_id, title, estimate_secs, sort_order, done_at, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    id,
                    p.id,
                    format!("Task {t} of {}", &p.id[..8]),
                    estimate,
                    t,
                    done,
                    local(tz, tfirst.at(9, 0, 0, 0)).as_second(),
                    ms
                ],
            )
            .unwrap();
            p.tasks.push(GenTask {
                id,
                first: tfirst,
                last: tlast,
            });
            t += rng.range(2, 10);
        }
    }

    // Entries, day by day, back to back with small gaps.
    let (per_day_lo, per_day_hi, len_lo, len_hi) = if heavy {
        (10, 20, 10, 50)
    } else {
        (3, 9, 10, 120)
    };
    let mut entries = 0;
    let mut deleted = 0;
    let mut insert = |tx: &rusqlite::Transaction<'_>,
                      rng: &mut Rng,
                      p: &mut GenProject,
                      task: Option<&str>,
                      s: i64,
                      e: Option<i64>| {
        let note = if rng.chance(0.6) {
            (0..rng.range(2, 7))
                .map(|_| WORDS[rng.below(WORDS.len() as u64) as usize])
                .collect::<Vec<_>>()
                .join(" ")
        } else {
            String::new()
        };
        let del = e.is_some() && rng.chance(0.02);
        tx.execute(
            "INSERT INTO entries (id, project_id, task_id, started_at, ended_at, note, created_at, updated_at, deleted_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![uuid(), p.id, task, s, e, if del { "" } else { note.as_str() }, s, ms, del.then_some(s)],
        )
        .unwrap();
        if del {
            deleted += 1;
        } else {
            entries += 1;
            p.entries += 1;
        }
    };
    let now_s = now.as_second();
    for i in 0..=total_days {
        let d = day(i);
        let work = match d.weekday() {
            Weekday::Saturday => rng.chance(0.2),
            Weekday::Sunday => rng.chance(0.1),
            _ => rng.chance(0.88),
        };
        if !work {
            continue;
        }
        let active: Vec<usize> = (0..projects.len())
            .filter(|&k| projects[k].first <= d && d <= projects[k].last)
            .collect();
        let mut t = local(tz, d.at(7, 30, 0, 0)).as_second() + rng.range(0, 150) * 60;
        let sessions = rng.range(per_day_lo, per_day_hi);
        let evening = rng.chance(0.06);
        for n in 0..sessions + evening as i64 {
            if evening && n == sessions {
                t = t.max(local(tz, d.at(21, 0, 0, 0)).as_second() + rng.range(0, 60) * 60);
            }
            let len = if evening && n == sessions {
                rng.range(90, 240)
            } else {
                rng.range(len_lo, len_hi)
            } * 60
                + rng.range(0, 59);
            // A main project (the day job, a thesis) gets ~40% of the time;
            // among the rest, newer ones are favored.
            let k = if rng.chance(0.4) {
                0
            } else {
                active
                    [(rng.below(active.len() as u64 * active.len() as u64) as f64).sqrt() as usize]
            };
            let p = &mut projects[k];
            let current: Vec<&GenTask> = p
                .tasks
                .iter()
                .filter(|t| t.first <= d && d <= t.last)
                .collect();
            let task = (rng.chance(0.75) && !current.is_empty())
                .then(|| current[rng.below(current.len() as u64) as usize].id.clone());
            if t + len >= now_s - 3600 {
                break;
            }
            insert(&tx, &mut rng, p, task.as_deref(), t, Some(t + len));
            t += len + rng.range(0, 40) * 60;
        }
    }
    // The running timer.
    let k = 0;
    insert(&tx, &mut rng, &mut projects[k], None, now_s - 40 * 60, None);
    tx.commit().unwrap();
    c.execute_batch("PRAGMA optimize; PRAGMA wal_checkpoint(TRUNCATE);")
        .unwrap();

    let biggest = projects.iter().max_by_key(|p| p.entries).unwrap();
    Info {
        entries,
        deleted,
        tasks: projects.iter().map(|p| p.tasks.len()).sum(),
        projects: projects.len(),
        biggest_project: biggest.id.parse().unwrap(),
        biggest_entries: biggest.entries,
    }
}

fn uuid() -> String {
    uuid::Uuid::now_v7().to_string()
}
