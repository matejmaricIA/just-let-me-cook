//! Typed times in the entry popup: `9:30`, `930`, `0930`, `9.30`, `9`,
//! `21:30`, and `9:30 pm` / `9pm` / `9:30p` (with either clock setting, so
//! the 12-hour clock's own `9:30 PM` reads back). Plain data, no egui.
//!
//! A time is read on the entry's logical day (SPEC.md 3, Days and weeks):
//! with "day starts at" 04:00, `01:30` is the early morning after the date.
//! A typed end that comes out at or before the start means the next day
//! (`22:30 – 01:15`), which keeps the entry under 24 hours.

use cook_core::jiff::civil::{Date, Time};
use cook_core::jiff::{Timestamp, ToSpan, tz::TimeZone};

/// Reads a typed time of day, or `None` if it isn't one.
pub fn parse_time(text: &str) -> Option<Time> {
    let s: String = text
        .chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect();
    let (digits, half) = if let Some(rest) = strip_half(&s, 'a') {
        (rest, Some(false))
    } else if let Some(rest) = strip_half(&s, 'p') {
        (rest, Some(true))
    } else {
        (s.as_str(), None)
    };
    let (h, m) = match digits.split_once([':', '.']) {
        Some((h, m)) if (1..=2).contains(&h.len()) && m.len() == 2 => (number(h)?, number(m)?),
        Some(_) => return None,
        None => match digits.len() {
            1 | 2 => (number(digits)?, 0),
            3 => (number(&digits[..1])?, number(&digits[1..])?),
            4 => (number(&digits[..2])?, number(&digits[2..])?),
            _ => return None,
        },
    };
    let h = match half {
        None if h < 24 => h,
        Some(pm) if (1..=12).contains(&h) => h % 12 + if pm { 12 } else { 0 },
        _ => return None,
    };
    if m >= 60 {
        return None;
    }
    Time::new(h as i8, m as i8, 0, 0).ok()
}

/// `9:30pm` → `9:30`, for `half` 'a' or 'p' (also `am`, `a.m.`).
fn strip_half(s: &str, half: char) -> Option<&str> {
    for suffix in [
        format!("{half}.m."),
        format!("{half}.m"),
        format!("{half}m"),
        half.to_string(),
    ] {
        if let Some(rest) = s.strip_suffix(suffix.as_str()) {
            return Some(rest);
        }
    }
    None
}

fn number(s: &str) -> Option<u32> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

/// The instant `time` falls on in the logical day `day`, which starts at
/// `day_start_minutes` after midnight: earlier clock times belong to the
/// next date. Clock changes follow jiff's "compatible" rule, like the
/// calendar (a time skipped in spring moves forward).
pub fn on_day(tz: &TimeZone, day_start_minutes: u16, day: Date, time: Time) -> Timestamp {
    let minutes = i32::from(time.hour()) * 60 + i32::from(time.minute());
    let date = if minutes < i32::from(day_start_minutes) {
        day.checked_add(1.day()).unwrap_or(day)
    } else {
        day
    };
    tz.to_ambiguous_timestamp(date.to_datetime(time))
        .compatible()
        .unwrap_or(Timestamp::UNIX_EPOCH)
}

/// The start and end an edit ends up with. `None` for a text means the
/// field wasn't touched: the entry keeps its exact time (to the second).
/// A running entry has no end.
pub struct TypedTimes<'a> {
    pub tz: &'a TimeZone,
    pub day_start_minutes: u16,
    pub day: Date,
    pub start: Timestamp,
    pub end: Option<Timestamp>,
    pub start_text: Option<&'a str>,
    pub end_text: Option<&'a str>,
}

impl TypedTimes<'_> {
    pub fn resolve(&self) -> Result<(Timestamp, Option<Timestamp>), String> {
        let read = |text: &str, what: &str| {
            parse_time(text).ok_or_else(|| {
                if text.trim().is_empty() {
                    format!("Type the {what} time, like 9:30.")
                } else {
                    format!(
                        "\u{201c}{}\u{201d} isn't a time. Type it like 9:30.",
                        text.trim()
                    )
                }
            })
        };
        let start = match self.start_text {
            Some(text) => on_day(
                self.tz,
                self.day_start_minutes,
                self.day,
                read(text, "start")?,
            ),
            None => self.start,
        };
        let end = match (self.end, self.end_text) {
            (None, _) => None,
            (Some(end), None) => Some(end),
            (Some(_), Some(text)) => {
                let time = read(text, "end")?;
                let mut end = on_day(self.tz, self.day_start_minutes, self.day, time);
                if end <= start {
                    // `22:30 – 01:15`: the end is on the next day.
                    let next = self.day.checked_add(1.day()).unwrap_or(self.day);
                    end = on_day(self.tz, self.day_start_minutes, next, time);
                }
                Some(end)
            }
        };
        Ok((start, end))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cook_core::jiff::civil::{date, time};

    fn cet() -> TimeZone {
        TimeZone::posix("CET-1CEST,M3.5.0,M10.5.0/3").unwrap()
    }

    fn at(local: &str) -> Timestamp {
        local
            .parse::<cook_core::jiff::civil::DateTime>()
            .unwrap()
            .to_zoned(cet())
            .unwrap()
            .timestamp()
    }

    #[test]
    fn every_accepted_form() {
        let t = |h, m| Some(time(h, m, 0, 0));
        for (text, want) in [
            ("9:30", t(9, 30)),
            ("09:30", t(9, 30)),
            (" 9.30 ", t(9, 30)),
            ("930", t(9, 30)),
            ("0930", t(9, 30)),
            ("9", t(9, 0)),
            ("09", t(9, 0)),
            ("0", t(0, 0)),
            ("21:05", t(21, 5)),
            ("2105", t(21, 5)),
            ("23:59", t(23, 59)),
            ("9pm", t(21, 0)),
            ("9 PM", t(21, 0)),
            ("9:30 pm", t(21, 30)),
            ("9:30p", t(21, 30)),
            ("930pm", t(21, 30)),
            ("9:30 AM", t(9, 30)),
            ("9:30 a.m.", t(9, 30)),
            ("12am", t(0, 0)),
            ("12:15 AM", t(0, 15)),
            ("12pm", t(12, 0)),
            ("12:45 PM", t(12, 45)),
        ] {
            assert_eq!(parse_time(text), want, "{text:?}");
        }
    }

    #[test]
    fn refused_forms() {
        for text in [
            "", " ", "24", "24:00", "25", "9:60", "9:5", "9:305", "123:00", "12345", "abc", "9:3o",
            "13pm", "0am", "-1", "9::30", ":30", "pm", "1.5", "9:30m",
        ] {
            assert_eq!(parse_time(text), None, "{text:?}");
        }
    }

    #[test]
    fn both_clocks_read_back_what_they_show() {
        let tz = cet();
        for local in [
            "2026-11-25T00:05",
            "2026-11-25T09:30",
            "2026-11-25T12:00",
            "2026-11-25T23:59",
        ] {
            let t = at(local);
            for h24 in [true, false] {
                let shown = crate::idle::clock_time(t, &tz, h24);
                let back = parse_time(&shown).unwrap();
                assert_eq!(on_day(&tz, 0, date(2026, 11, 25), back), t, "{shown}");
            }
        }
    }

    #[test]
    fn times_belong_to_the_logical_day() {
        let tz = cet();
        let day = date(2026, 11, 25);
        assert_eq!(
            on_day(&tz, 0, day, time(1, 30, 0, 0)),
            at("2026-11-25T01:30")
        );
        // "Day starts at" 04:00: 01:30 is the night after the date.
        assert_eq!(
            on_day(&tz, 240, day, time(1, 30, 0, 0)),
            at("2026-11-26T01:30")
        );
        assert_eq!(
            on_day(&tz, 240, day, time(4, 0, 0, 0)),
            at("2026-11-25T04:00")
        );
        // 02:30 doesn't exist on 29 March 2026: it moves forward an hour.
        assert_eq!(
            on_day(&tz, 0, date(2026, 3, 29), time(2, 30, 0, 0)),
            at("2026-03-29T03:30")
        );
    }

    fn typed<'a>(
        tz: &'a TimeZone,
        start_text: Option<&'a str>,
        end_text: Option<&'a str>,
        end: Option<Timestamp>,
    ) -> Result<(Timestamp, Option<Timestamp>), String> {
        TypedTimes {
            tz,
            day_start_minutes: 0,
            day: date(2026, 11, 25),
            start: at("2026-11-25T09:03:27"),
            end,
            start_text,
            end_text,
        }
        .resolve()
    }

    #[test]
    fn untouched_fields_keep_their_seconds_and_an_early_end_is_the_next_day() {
        let tz = cet();
        let end = Some(at("2026-11-25T10:11:05"));
        assert_eq!(
            typed(&tz, None, None, end).unwrap(),
            (at("2026-11-25T09:03:27"), end)
        );
        assert_eq!(
            typed(&tz, None, Some("10:30"), end).unwrap(),
            (at("2026-11-25T09:03:27"), Some(at("2026-11-25T10:30")))
        );
        // 22:30 – 01:15 is a late session.
        assert_eq!(
            typed(&tz, Some("22:30"), Some("1:15"), end).unwrap(),
            (at("2026-11-25T22:30"), Some(at("2026-11-26T01:15")))
        );
        // The same end as the start: a full day later isn't meant; core
        // refuses the overlap or the future, but the rule is the same.
        assert_eq!(
            typed(&tz, Some("9:00"), Some("9:00"), end).unwrap().1,
            Some(at("2026-11-26T09:00"))
        );
        // A typed start after an untouched end is left for core to refuse.
        let (s, e) = typed(&tz, Some("11:00"), None, end).unwrap();
        assert!(e.unwrap() < s);
        // The running entry has no end, whatever is typed.
        assert_eq!(
            typed(&tz, Some("8:45"), Some("12:00"), None).unwrap(),
            (at("2026-11-25T08:45"), None)
        );
        assert_eq!(
            typed(&tz, Some("8:61"), None, end).unwrap_err(),
            "\u{201c}8:61\u{201d} isn't a time. Type it like 9:30."
        );
        assert_eq!(
            typed(&tz, None, Some(" "), end).unwrap_err(),
            "Type the end time, like 9:30."
        );
    }
}
