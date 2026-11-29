//! The stats math (SPEC.md 4.5–4.8).

use cook_core::jiff::civil::{Weekday, date};
use cook_core::{Calendar, Db, Period, Settings};

use crate::common::*;

fn calendar(db: &Db) -> Calendar {
    db.calendar().unwrap()
}

#[test]
fn day_totals_split_entries_at_midnight() {
    let mut db = db_at("2026-03-12 12:00");
    let (a, _) = project_with_task(&mut db, "A");
    let (b, _) = project_with_task(&mut db, "B");
    add(&mut db, a.id, "2026-03-10 09:00", "2026-03-10 11:00"); // 2h on the 10th
    add(&mut db, b.id, "2026-03-10 22:30", "2026-03-11 01:00"); // 1.5h + 1h
    add(&mut db, a.id, "2026-03-11 09:00", "2026-03-11 09:45"); // 45m on the 11th

    let cal = calendar(&db);
    let d10 = db
        .stats(&cal, &Period::day(date(2026, 3, 10)), None)
        .unwrap();
    assert_eq!(d10.total_secs, 2 * H + 90 * MIN);
    assert_eq!(d10.by_project, [(a.id, 2 * H), (b.id, 90 * MIN)]);
    let d11 = db
        .stats(&cal, &Period::day(date(2026, 3, 11)), None)
        .unwrap();
    assert_eq!(d11.total_secs, H + 45 * MIN);
    assert_eq!(d11.by_project, [(b.id, H), (a.id, 45 * MIN)]);
}

#[test]
fn day_starts_at_moves_late_night_work_to_the_previous_day() {
    let mut db = db_at("2026-03-12 12:00");
    db.save_settings(&Settings {
        day_start_minutes: 4 * 60,
        ..Settings::default()
    })
    .unwrap();
    let (a, _) = project_with_task(&mut db, "A");
    add(&mut db, a.id, "2026-03-10 22:30", "2026-03-11 01:00");
    add(&mut db, a.id, "2026-03-11 03:30", "2026-03-11 04:30");

    let cal = calendar(&db);
    let week = db
        .stats(
            &cal,
            &Period::custom(date(2026, 3, 10), date(2026, 3, 11)),
            None,
        )
        .unwrap();
    let days: Vec<_> = week.days.iter().map(|d| (d.date, d.total_secs)).collect();
    assert_eq!(
        days,
        [(date(2026, 3, 10), 3 * H), (date(2026, 3, 11), 30 * MIN)]
    );
}

#[test]
fn the_fall_back_day_holds_25_hours() {
    let mut db = db_at("2026-10-26 12:00");
    let (a, _) = project_with_task(&mut db, "A");
    add(&mut db, a.id, "2026-10-25 00:00", "2026-10-26 00:00");
    let cal = calendar(&db);
    let day = db
        .stats(&cal, &Period::day(date(2026, 10, 25)), None)
        .unwrap();
    assert_eq!(day.total_secs, 25 * H);
}

#[test]
fn the_running_entry_counts_up_to_now() {
    let mut db = db_at("2026-03-10 09:00");
    let (a, t) = project_with_task(&mut db, "A");
    db.create_task(a.id, "Other", None).unwrap();
    db.start(a.id, Some(t.id), "").unwrap();
    set_now(&mut db, "2026-03-10 10:15");
    let cal = calendar(&db);
    let day = db
        .stats(&cal, &Period::day(date(2026, 3, 10)), None)
        .unwrap();
    assert_eq!(day.total_secs, 75 * MIN);
    assert_eq!(db.task(t.id).unwrap().spent_secs, 75 * MIN);
    assert_eq!(db.project_total(a.id, None).unwrap(), 75 * MIN);
}

#[test]
fn week_totals_per_day_and_project() {
    let mut db = db_at("2026-03-15 20:00");
    let (a, ta) = project_with_task(&mut db, "A");
    let (b, tb) = project_with_task(&mut db, "B");
    let untasked = db.create_project("C").unwrap();
    let e = |p, t, s: &str, e: &str| input(p, t, s, e);
    for i in [
        e(a.id, Some(ta.id), "2026-03-09 09:00", "2026-03-09 12:00"),
        e(b.id, Some(tb.id), "2026-03-09 13:00", "2026-03-09 14:00"),
        e(a.id, Some(ta.id), "2026-03-11 09:00", "2026-03-11 10:30"),
        e(untasked.id, None, "2026-03-13 15:00", "2026-03-13 19:00"),
        e(a.id, None, "2026-03-15 10:00", "2026-03-15 10:30"),
        e(b.id, Some(tb.id), "2026-03-16 09:00", "2026-03-16 10:00"), // next week: not counted
    ] {
        // The last one is in the future for "now"; move the clock for it.
        set_now(&mut db, "2026-03-16 20:00");
        db.add_entry(&i).unwrap();
    }
    set_now(&mut db, "2026-03-15 20:00");

    let cal = calendar(&db);
    let week = cal.week(date(2026, 3, 11));
    let s = db.stats(&cal, &week, None).unwrap();
    assert_eq!(s.total_secs, 3 * H + H + 90 * MIN + 4 * H + 30 * MIN);
    assert_eq!(
        s.by_project,
        [(a.id, 5 * H), (untasked.id, 4 * H), (b.id, H)]
    );
    assert_eq!(
        s.by_task,
        [(ta.id, 4 * H + 30 * MIN), (tb.id, H)],
        "top tasks leave out untasked time"
    );
    let per_day: Vec<i64> = s.days.iter().map(|d| d.total_secs).collect();
    assert_eq!(per_day, [4 * H, 0, 90 * MIN, 0, 4 * H, 0, 30 * MIN]);
    assert_eq!(s.days[0].by_project, [(a.id, 3 * H), (b.id, H)]);
    assert_eq!(s.daily_average_secs, s.total_secs / 7);

    // Narrowed to one project, every number follows.
    let only_b = db.stats(&cal, &week, Some(b.id)).unwrap();
    assert_eq!(only_b.total_secs, H);
    assert_eq!(only_b.by_project, [(b.id, H)]);
    assert_eq!(only_b.by_task, [(tb.id, H)]);

    // The sidebar's "hours this week" and the project header.
    let (from, to) = cal.period_range(&week);
    assert_eq!(db.project_total(a.id, Some((from, to))).unwrap(), 5 * H);
    assert_eq!(db.project_total(b.id, None).unwrap(), 2 * H);
}

#[test]
fn the_daily_average_ignores_days_still_ahead() {
    let mut db = db_at("2026-03-11 18:00"); // Wednesday
    let (a, _) = project_with_task(&mut db, "A");
    add(&mut db, a.id, "2026-03-09 09:00", "2026-03-09 12:00");
    add(&mut db, a.id, "2026-03-11 09:00", "2026-03-11 12:00");
    let cal = calendar(&db);
    let this_week = cal.week(date(2026, 3, 11));
    assert_eq!(
        db.stats(&cal, &this_week, None).unwrap().daily_average_secs,
        2 * H
    ); // 6h / 3 days
    let next_week = this_week.step(1);
    assert_eq!(
        db.stats(&cal, &next_week, None).unwrap().daily_average_secs,
        0
    );
}

#[test]
fn deleted_entries_dont_count_and_archived_projects_do() {
    let mut db = db_at("2026-03-12 12:00");
    let (a, _) = project_with_task(&mut db, "A");
    let (b, _) = project_with_task(&mut db, "B");
    add(&mut db, a.id, "2026-03-10 09:00", "2026-03-10 10:00");
    let gone = add(&mut db, a.id, "2026-03-10 11:00", "2026-03-10 12:00");
    add(&mut db, b.id, "2026-03-10 13:00", "2026-03-10 15:00");
    db.delete_entry(gone.id).unwrap();
    db.archive_project(b.id).unwrap();

    let cal = calendar(&db);
    let s = db
        .stats(&cal, &Period::day(date(2026, 3, 10)), None)
        .unwrap();
    assert_eq!(s.by_project, [(b.id, 2 * H), (a.id, H)]);
}

#[test]
fn entries_crossing_the_period_edges_are_clipped() {
    let mut db = db_at("2026-04-02 12:00");
    let (a, _) = project_with_task(&mut db, "A");
    add(&mut db, a.id, "2026-02-28 23:00", "2026-03-01 02:00");
    add(&mut db, a.id, "2026-03-31 23:00", "2026-04-01 01:00");
    let cal = calendar(&db);
    let march = Period::month(date(2026, 3, 15));
    assert_eq!(db.stats(&cal, &march, None).unwrap().total_secs, 2 * H + H);
}

#[test]
fn the_year_heatmap_has_one_square_per_day() {
    let mut db = db_at("2027-01-02 00:00");
    let (a, _) = project_with_task(&mut db, "A");
    add(&mut db, a.id, "2026-01-01 10:00", "2026-01-01 11:00");
    add(&mut db, a.id, "2026-07-04 10:00", "2026-07-04 13:00");
    add(&mut db, a.id, "2026-12-31 23:00", "2027-01-01 00:00");
    let cal = calendar(&db);
    let year = Period::year(date(2026, 6, 1));
    let heat = db.daily_totals(&cal, &year, None).unwrap();
    assert_eq!(heat.len(), 365);
    assert_eq!(heat[0], (date(2026, 1, 1), H));
    assert_eq!(heat[184], (date(2026, 7, 4), 3 * H));
    assert_eq!(heat[364], (date(2026, 12, 31), H));
    assert_eq!(
        heat.iter().map(|d| d.1).sum::<i64>(),
        db.stats(&cal, &year, None).unwrap().total_secs
    );
}

#[test]
fn time_spent_against_the_estimate() {
    let mut db = db_at("2026-03-12 12:00");
    let p = db.create_project("A").unwrap();
    let t = db
        .create_task(p.id, "Login", cook_core::parse_duration("3h"))
        .unwrap();
    db.add_entry(&input(
        p.id,
        Some(t.id),
        "2026-03-10 09:00",
        "2026-03-10 10:30",
    ))
    .unwrap();
    db.add_entry(&input(
        p.id,
        Some(t.id),
        "2026-03-11 09:00",
        "2026-03-11 09:40",
    ))
    .unwrap();
    let t = db.task(t.id).unwrap();
    assert_eq!(
        (t.spent_secs, t.estimate_secs),
        (2 * H + 10 * MIN, Some(3 * H))
    );
    assert_eq!(
        format!(
            "{} / {}",
            cook_core::format_hm(t.spent_secs),
            cook_core::format_hm(t.estimate_secs.unwrap())
        ),
        "2h 10m / 3h"
    );
}

#[test]
fn sunday_weeks_in_stats() {
    let mut db = db_at("2026-03-15 20:00");
    db.save_settings(&Settings {
        week_start: Weekday::Sunday,
        ..Settings::default()
    })
    .unwrap();
    let (a, _) = project_with_task(&mut db, "A");
    add(&mut db, a.id, "2026-03-08 09:00", "2026-03-08 10:00"); // Sunday
    add(&mut db, a.id, "2026-03-15 09:00", "2026-03-15 10:00"); // next Sunday
    let cal = calendar(&db);
    let week = cal.week(date(2026, 3, 11));
    assert_eq!(week.first, date(2026, 3, 8));
    assert_eq!(db.stats(&cal, &week, None).unwrap().total_secs, H);
}
