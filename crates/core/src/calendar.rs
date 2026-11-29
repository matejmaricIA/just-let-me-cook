//! Days, weeks and periods in local time (SPEC.md 3, Days and weeks).
//!
//! A *day* is the logical day: it runs from "day starts at" on its date to
//! "day starts at" on the next date, in the local time zone, so late-night
//! work can count toward the previous date. Entries are stored once, in UTC;
//! they are split across days only for display and per-day totals.
//!
//! Daylight saving: a day is however long the clocks make it, usually 23, 24
//! or 25 hours. When "day starts at" falls in a gap (the clocks skip it), it
//! moves forward by the gap's length, so 02:30 becomes 03:30 when 02:00–03:00
//! is skipped; when it falls in a fold (the clocks repeat it), the day starts
//! at its first occurrence. That's jiff's "compatible" rule, the one RFC 5545
//! calendars use. Days always tile time exactly: each one ends where the next
//! begins.

use jiff::civil::{Date, Time, Weekday};
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan};

/// Time zone plus the user's "day starts at" and first day of the week.
#[derive(Clone, Debug)]
pub struct Calendar {
    tz: TimeZone,
    day_start: Time,
    week_start: Weekday,
}

impl Calendar {
    /// `day_start_minutes` is minutes after midnight, clamped to 23:59.
    pub fn new(tz: TimeZone, day_start_minutes: u16, week_start: Weekday) -> Calendar {
        let minutes = day_start_minutes.min(23 * 60 + 59);
        let day_start =
            Time::new((minutes / 60) as i8, (minutes % 60) as i8, 0, 0).unwrap_or(Time::midnight());
        Calendar {
            tz,
            day_start,
            week_start,
        }
    }

    pub fn time_zone(&self) -> &TimeZone {
        &self.tz
    }

    pub fn week_start(&self) -> Weekday {
        self.week_start
    }

    /// The instant the logical day `date` begins.
    pub fn day_begins(&self, date: Date) -> Timestamp {
        let local = date.to_datetime(self.day_start);
        // `compatible` only fails at the very ends of jiff's supported range
        // (years -9999 and 9999), which no entry reaches.
        self.tz
            .to_ambiguous_timestamp(local)
            .compatible()
            .unwrap_or(Timestamp::UNIX_EPOCH)
    }

    /// The logical day `date` as `[start, end)`.
    pub fn day_range(&self, date: Date) -> (Timestamp, Timestamp) {
        (self.day_begins(date), self.day_begins(add_days(date, 1)))
    }

    /// The logical day an instant belongs to.
    pub fn date_of(&self, t: Timestamp) -> Date {
        let local = self.tz.to_datetime(t).date();
        if t < self.day_begins(local) {
            add_days(local, -1)
        } else {
            local
        }
    }

    /// Today's logical date.
    pub fn today(&self, now: Timestamp) -> Date {
        self.date_of(now)
    }

    /// The first day of the week that contains `date`.
    pub fn week_first_day(&self, date: Date) -> Date {
        let back =
            (date.weekday().to_monday_zero_offset() - self.week_start.to_monday_zero_offset() + 7)
                % 7;
        add_days(date, -i64::from(back))
    }

    /// The week (7 logical days) that contains `date`.
    pub fn week(&self, date: Date) -> Period {
        let first = self.week_first_day(date);
        Period {
            kind: PeriodKind::Week,
            first,
            last: add_days(first, 6),
        }
    }

    /// `[start, end)` of a whole period.
    pub fn period_range(&self, period: &Period) -> (Timestamp, Timestamp) {
        (
            self.day_begins(period.first),
            self.day_begins(add_days(period.last, 1)),
        )
    }

    /// Splits `[start, end)` at day boundaries, for drawing an entry in day
    /// columns. Each piece is `(date, start, end)`.
    pub fn split(&self, start: Timestamp, end: Timestamp) -> Vec<(Date, Timestamp, Timestamp)> {
        let mut pieces = Vec::new();
        if end <= start {
            return pieces;
        }
        let mut date = self.date_of(start);
        let mut from = start;
        loop {
            let next = self.day_begins(add_days(date, 1));
            if end <= next {
                pieces.push((date, from, end));
                return pieces;
            }
            pieces.push((date, from, next));
            from = next;
            date = add_days(date, 1);
        }
    }

    /// The day boundaries for a period, for splitting many entries at once.
    pub(crate) fn grid(&self, period: &Period) -> DayGrid {
        let n = period.day_count();
        let mut bounds = Vec::with_capacity(n + 1);
        let mut date = period.first;
        for _ in 0..=n {
            bounds.push(self.day_begins(date).as_second());
            date = add_days(date, 1);
        }
        DayGrid {
            first: period.first,
            bounds,
        }
    }
}

/// A run of whole logical days, for the Day, Week and Stats screens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Period {
    pub kind: PeriodKind,
    /// First day, inclusive.
    pub first: Date,
    /// Last day, inclusive.
    pub last: Date,
}

/// What `←` and `→` step by (SPEC.md 4.8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PeriodKind {
    Day,
    Week,
    Month,
    Year,
    Custom,
}

impl Period {
    pub fn day(date: Date) -> Period {
        Period {
            kind: PeriodKind::Day,
            first: date,
            last: date,
        }
    }

    pub fn month(date: Date) -> Period {
        Period {
            kind: PeriodKind::Month,
            first: date.first_of_month(),
            last: date.last_of_month(),
        }
    }

    pub fn year(date: Date) -> Period {
        Period {
            kind: PeriodKind::Year,
            first: date.first_of_year(),
            last: date.last_of_year(),
        }
    }

    /// From `first` to `last`, both inclusive (swapped if given backwards).
    pub fn custom(first: Date, last: Date) -> Period {
        let (first, last) = if last < first {
            (last, first)
        } else {
            (first, last)
        };
        Period {
            kind: PeriodKind::Custom,
            first,
            last,
        }
    }

    /// Number of days in the period.
    pub fn day_count(&self) -> usize {
        (days_between(self.first, self.last) + 1).max(0) as usize
    }

    pub fn contains(&self, date: Date) -> bool {
        self.first <= date && date <= self.last
    }

    /// The period `n` steps later (or earlier, for negative `n`): the next
    /// day, week, month or year, or a custom range shifted by its length.
    pub fn step(&self, n: i32) -> Period {
        let n64 = i64::from(n);
        match self.kind {
            PeriodKind::Day => Period::day(add_days(self.first, n64)),
            PeriodKind::Week => Period {
                kind: PeriodKind::Week,
                first: add_days(self.first, 7 * n64),
                last: add_days(self.last, 7 * n64),
            },
            PeriodKind::Month => {
                Period::month(self.first.checked_add(n.months()).unwrap_or(self.first))
            }
            PeriodKind::Year => {
                Period::year(self.first.checked_add(n.years()).unwrap_or(self.first))
            }
            PeriodKind::Custom => {
                let len = self.day_count() as i64 * n64;
                Period::custom(add_days(self.first, len), add_days(self.last, len))
            }
        }
    }

    /// Days of the period that have started by `today`: the divisor for the
    /// daily average, so the rest of the current week or month doesn't
    /// count, while past days without time do.
    pub fn elapsed_days(&self, today: Date) -> usize {
        if today < self.first {
            0
        } else if today >= self.last {
            self.day_count()
        } else {
            days_between(self.first, today) as usize + 1
        }
    }

    /// Every date in the period, in order.
    pub fn dates(&self) -> impl Iterator<Item = Date> + '_ {
        (0..self.day_count() as i64).map(|i| add_days(self.first, i))
    }
}

/// Day boundaries of a period as Unix seconds: day `i` is
/// `[bounds[i], bounds[i + 1])`.
pub(crate) struct DayGrid {
    pub first: Date,
    pub bounds: Vec<i64>,
}

impl DayGrid {
    pub fn days(&self) -> usize {
        self.bounds.len() - 1
    }

    pub fn start(&self) -> i64 {
        self.bounds[0]
    }

    pub fn end(&self) -> i64 {
        self.bounds[self.bounds.len() - 1]
    }

    pub fn date(&self, i: usize) -> Date {
        add_days(self.first, i as i64)
    }

    /// Calls `f(day_index, seconds)` for each day `[start, end)` touches,
    /// clipped to the grid.
    pub fn split(&self, start: i64, end: i64, mut f: impl FnMut(usize, i64)) {
        let (start, end) = (start.max(self.start()), end.min(self.end()));
        if end <= start {
            return;
        }
        // The day containing `start`: the last boundary <= start.
        let mut i = self.bounds.partition_point(|&b| b <= start) - 1;
        let mut from = start;
        while from < end {
            let to = end.min(self.bounds[i + 1]);
            f(i, to - from);
            from = to;
            i += 1;
        }
    }
}

pub(crate) fn add_days(date: Date, n: i64) -> Date {
    date.checked_add(n.days()).unwrap_or(date)
}

fn days_between(a: Date, b: Date) -> i64 {
    b.duration_since(a).as_secs().div_euclid(86_400)
}
