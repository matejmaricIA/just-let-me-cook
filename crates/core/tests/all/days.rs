//! Day boundaries: "day starts at", local time and daylight saving
//! (SPEC.md 3, Days and weeks).

use cook_core::jiff::Timestamp;
use cook_core::jiff::civil::{Date, Weekday, date};
use cook_core::jiff::tz::TimeZone;
use cook_core::{Calendar, Period, PeriodKind};

use crate::common::*;

fn cal(tz: TimeZone, day_start: &str) -> Calendar {
    let (h, m) = day_start.split_once(':').unwrap();
    let minutes = h.parse::<u16>().unwrap() * 60 + m.parse::<u16>().unwrap();
    Calendar::new(tz, minutes, Weekday::Monday)
}

fn hours(c: &Calendar, d: Date) -> f64 {
    let (s, e) = c.day_range(d);
    (e.as_second() - s.as_second()) as f64 / 3600.0
}

/// US Eastern: DST from the second Sunday of March to the first Sunday of
/// November (in 2026: March 8 and November 1).
fn us_eastern() -> TimeZone {
    TimeZone::posix("EST5EDT,M3.2.0,M11.1.0").unwrap()
}

/// Sydney: southern hemisphere, DST from the first Sunday of October to the
/// first Sunday of April (in 2026: April 5 and October 4).
fn sydney() -> TimeZone {
    TimeZone::posix("AEST-10AEDT,M10.1.0,M4.1.0/3").unwrap()
}

/// Brazil's old rule: the clocks jump at midnight, so on the first day of
/// DST midnight doesn't exist (in 2026: November 1).
fn midnight_jump() -> TimeZone {
    TimeZone::posix("<-03>3<-02>,M11.1.0/0,M2.3.0/0").unwrap()
}

#[test]
fn by_default_days_run_midnight_to_midnight() {
    let c = cal(cet(), "00:00");
    assert_eq!(c.date_of(at("2026-03-10 23:59:59")), date(2026, 3, 10));
    assert_eq!(c.date_of(at("2026-03-11 00:00")), date(2026, 3, 11));
    assert_eq!(
        c.day_range(date(2026, 3, 10)),
        (at("2026-03-10 00:00"), at("2026-03-11 00:00"))
    );
}

#[test]
fn late_night_work_counts_toward_the_previous_day() {
    let c = cal(cet(), "04:00");
    assert_eq!(c.date_of(at("2026-03-11 03:59")), date(2026, 3, 10));
    assert_eq!(c.date_of(at("2026-03-11 04:00")), date(2026, 3, 11));
    assert_eq!(c.today(at("2026-03-11 01:30")), date(2026, 3, 10));

    let pieces = c.split(at("2026-03-10 22:00"), at("2026-03-11 05:00"));
    assert_eq!(
        pieces,
        [
            (
                date(2026, 3, 10),
                at("2026-03-10 22:00"),
                at("2026-03-11 04:00")
            ),
            (
                date(2026, 3, 11),
                at("2026-03-11 04:00"),
                at("2026-03-11 05:00")
            ),
        ]
    );
}

#[test]
fn daylight_saving_days_are_23_and_25_hours() {
    let c = cal(cet(), "00:00");
    assert_eq!(hours(&c, date(2026, 3, 28)), 24.0);
    assert_eq!(hours(&c, date(2026, 3, 29)), 23.0);
    assert_eq!(hours(&c, date(2026, 10, 25)), 25.0);
    assert_eq!(hours(&c, date(2026, 10, 26)), 24.0);

    // An entry from 01:30 to 03:30 on the spring day is one real hour.
    let pieces = c.split(at("2026-03-29 01:30"), at("2026-03-29 03:30"));
    assert_eq!(pieces.len(), 1);
    assert_eq!(pieces[0].2.as_second() - pieces[0].1.as_second(), H);

    let us = cal(us_eastern(), "00:00");
    assert_eq!(hours(&us, date(2026, 3, 8)), 23.0);
    assert_eq!(hours(&us, date(2026, 11, 1)), 25.0);

    let syd = cal(sydney(), "00:00");
    assert_eq!(hours(&syd, date(2026, 4, 5)), 25.0);
    assert_eq!(hours(&syd, date(2026, 10, 4)), 23.0);
}

#[test]
fn a_day_start_in_the_skipped_hour_moves_to_the_end_of_the_gap() {
    // 02:30 doesn't exist on 2026-03-29 in CET: the day starts at 03:30 CEST.
    let c = cal(cet(), "02:30");
    let start = c.day_range(date(2026, 3, 29)).0;
    assert_eq!(start, "2026-03-29T01:30:00Z".parse::<Timestamp>().unwrap());
    assert_eq!(hours(&c, date(2026, 3, 28)), 24.0);
    assert_eq!(hours(&c, date(2026, 3, 29)), 23.0);
}

#[test]
fn a_day_start_in_the_repeated_hour_uses_its_first_occurrence() {
    // 02:30 happens twice on 2026-10-25 in CET: the day starts at the first.
    let c = cal(cet(), "02:30");
    let start = c.day_range(date(2026, 10, 25)).0;
    assert_eq!(start, "2026-10-25T00:30:00Z".parse::<Timestamp>().unwrap());
    assert_eq!(hours(&c, date(2026, 10, 25)), 25.0);
    // The second 02:30 belongs to the same day.
    assert_eq!(
        c.date_of("2026-10-25T01:30:00Z".parse().unwrap()),
        date(2026, 10, 25)
    );
}

#[test]
fn a_missing_midnight_starts_the_day_at_01_00() {
    let c = cal(midnight_jump(), "00:00");
    let (start, _) = c.day_range(date(2026, 11, 1));
    assert_eq!(start, "2026-11-01T03:00:00Z".parse::<Timestamp>().unwrap()); // 01:00 -02
    assert_eq!(hours(&c, date(2026, 10, 31)), 24.0);
    assert_eq!(hours(&c, date(2026, 11, 1)), 23.0);
}

#[test]
fn days_tile_time_exactly_in_every_zone() {
    // Every instant belongs to exactly one day, and days end where the next
    // begins, through both DST changes of a year, for several day starts.
    let zones = [
        ("CET", cet()),
        ("US", us_eastern()),
        ("Sydney", sydney()),
        ("midnight", midnight_jump()),
    ];
    let starts = ["00:00", "00:30", "02:30", "04:00", "23:59"];
    for (name, tz) in zones {
        for day_start in starts {
            let c = cal(tz.clone(), day_start);
            let mut t = "2026-01-01T00:00:07Z"
                .parse::<Timestamp>()
                .unwrap()
                .as_second();
            let end = "2027-01-01T00:00:00Z"
                .parse::<Timestamp>()
                .unwrap()
                .as_second();
            let mut prev: Option<(Date, Timestamp, Timestamp)> = None;
            while t < end {
                let ts = Timestamp::from_second(t).unwrap();
                let d = c.date_of(ts);
                let (s, e) = c.day_range(d);
                assert!(
                    s <= ts && ts < e,
                    "{name} {day_start}: {ts} not in its day {d} [{s}, {e})"
                );
                let len = e.as_second() - s.as_second();
                assert!(
                    (22 * H..=26 * H).contains(&len),
                    "{name} {day_start}: {d} is {len} s"
                );
                if let Some((pd, _, pe)) = prev
                    && pd != d
                {
                    assert_eq!(
                        d,
                        pd.tomorrow().unwrap(),
                        "{name} {day_start}: skipped a day"
                    );
                    assert_eq!(s, pe, "{name} {day_start}: gap or overlap between days");
                }
                prev = Some((d, s, e));
                t += 37 * MIN + 13;
            }
        }
    }
}

#[test]
fn splitting_keeps_every_second() {
    let c = cal(cet(), "04:00");
    // Saturday evening to Monday morning, across the fall-back night.
    let (from, to) = (at("2026-10-24 20:00"), at("2026-10-26 09:00"));
    let pieces = c.split(from, to);
    assert_eq!(
        pieces.iter().map(|p| p.0).collect::<Vec<_>>(),
        [date(2026, 10, 24), date(2026, 10, 25), date(2026, 10, 26)]
    );
    let lengths: Vec<i64> = pieces
        .iter()
        .map(|p| p.2.as_second() - p.1.as_second())
        .collect();
    assert_eq!(
        lengths.iter().sum::<i64>(),
        to.as_second() - from.as_second()
    );
    // The clocks go back at 03:00 on Oct 25, before that day starts at
    // 04:00, so the extra hour belongs to the Oct 24 day: 20:00 to 04:00 is
    // nine real hours.
    assert_eq!(lengths, [9 * H, 24 * H, 5 * H]);
    assert_eq!(hours(&c, date(2026, 10, 24)), 25.0);
}

#[test]
fn weeks_start_on_monday_or_sunday() {
    let wed = date(2026, 3, 11);
    let mon = Calendar::new(cet(), 0, Weekday::Monday);
    let sun = Calendar::new(cet(), 0, Weekday::Sunday);
    assert_eq!(mon.week(wed).first, date(2026, 3, 9));
    assert_eq!(mon.week(wed).last, date(2026, 3, 15));
    assert_eq!(sun.week(wed).first, date(2026, 3, 8));
    assert_eq!(mon.week(date(2026, 3, 9)).first, date(2026, 3, 9));
    assert_eq!(mon.week(date(2026, 3, 15)).first, date(2026, 3, 9));
    assert_eq!(sun.week(date(2026, 3, 8)).first, date(2026, 3, 8));

    // The week with the spring change is 167 hours long.
    let (s, e) = mon.period_range(&mon.week(date(2026, 3, 29)));
    assert_eq!(e.as_second() - s.as_second(), 7 * 24 * H - H);
}

#[test]
fn periods_step_by_their_kind() {
    let c = Calendar::new(cet(), 0, Weekday::Monday);
    let d = date(2026, 1, 31);
    assert_eq!(Period::day(d).step(1), Period::day(date(2026, 2, 1)));
    assert_eq!(c.week(d).step(-1).first, date(2026, 1, 19));
    let feb = Period::month(d).step(1);
    assert_eq!((feb.first, feb.last), (date(2026, 2, 1), date(2026, 2, 28)));
    assert_eq!(Period::year(d).step(-1).first, date(2025, 1, 1));
    assert_eq!(Period::year(date(2024, 5, 5)).day_count(), 366);
    let custom = Period::custom(date(2026, 1, 10), date(2026, 1, 1));
    assert_eq!(
        (custom.first, custom.kind),
        (date(2026, 1, 1), PeriodKind::Custom)
    );
    assert_eq!(
        custom.step(1),
        Period::custom(date(2026, 1, 11), date(2026, 1, 20))
    );
    assert_eq!(custom.dates().count(), 10);
}

#[test]
fn elapsed_days_stop_at_today() {
    let week = Period::custom(date(2026, 3, 9), date(2026, 3, 15));
    assert_eq!(week.elapsed_days(date(2026, 3, 8)), 0);
    assert_eq!(week.elapsed_days(date(2026, 3, 9)), 1);
    assert_eq!(week.elapsed_days(date(2026, 3, 11)), 3);
    assert_eq!(week.elapsed_days(date(2026, 3, 15)), 7);
    assert_eq!(week.elapsed_days(date(2026, 4, 1)), 7);
}
