//! The Week view's data and rules (SPEC.md 4.6), without egui: the seven
//! columns, the pieces of entries in them, time ↔ position, snapping, and
//! how far a drag may go. `week_view.rs` draws it.
//!
//! **Positions.** Times are Unix seconds. A position down the grid is in
//! seconds too, measured from the "day starts at" line, so one hour of time
//! is always one hour of height. A column is its logical day, from "day
//! starts at" for however long the clocks make it: 23 or 25 hours on the
//! days they change (Decision 1 of the step 4 plan). Such a column is
//! shorter or longer at the end where the change happens, which is the
//! night side, so the day's working hours still line up with the hours down
//! the side; the rows where the clocks changed get a marker.
//!
//! **Drags** mirror `core`'s rules, so a drag that looks allowed is allowed:
//! a block stops at its neighbours, at now, and at the week's edges, and
//! never gets under a minute. The running entry's start moves; its end
//! (now) doesn't. `core` still checks every write.

use cook_core::jiff::civil::Date;
use cook_core::jiff::{Timestamp, tz::TimeZone};
use cook_core::{Calendar, Db, Entry, EntryId, MIN_ENTRY_SECS, Period, Result};

pub const HOUR: i64 = 3600;
const DAY: i64 = 24 * HOUR;
/// Times snap to 5 minutes while dragging (SPEC.md 4.6)…
pub const SNAP: i64 = 5 * 60;
/// …or to the minute with `Alt` held.
pub const EXACT: i64 = 60;

/// One day of the week.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Column {
    pub date: Date,
    /// `[start, end)` of the logical day.
    pub start: i64,
    pub end: i64,
    /// Where the column's start sits on the grid: 0, except on a day the
    /// clocks change before its middle (spring: +1 h, autumn: −1 h).
    pub shift: i64,
    /// The clocks change during this day.
    pub change: Option<Change>,
}

/// A daylight saving change inside a column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Change {
    pub at: i64,
    /// The clock just before and after it, as seconds after midnight:
    /// `02:00 → 03:00` in spring, `03:00 → 02:00` in autumn.
    pub from: i64,
    pub to: i64,
}

impl Column {
    /// The grid position of the instant `t`.
    pub fn y_of(&self, t: i64) -> i64 {
        t - self.start + self.shift
    }

    /// The instant at grid position `y`, kept inside the day.
    pub fn t_at(&self, y: i64) -> i64 {
        (y - self.shift + self.start).clamp(self.start, self.end)
    }

    /// The grid positions the day covers.
    pub fn top(&self) -> i64 {
        self.shift
    }

    pub fn bottom(&self) -> i64 {
        self.shift + self.end - self.start
    }
}

/// The part of an entry inside one column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece {
    /// Index into [`WeekData::entries`].
    pub entry: usize,
    pub col: usize,
    pub start: i64,
    pub end: i64,
    /// The entry goes on before this piece (on an earlier day) or after it.
    pub cut_before: bool,
    pub cut_after: bool,
}

pub struct WeekData {
    pub period: Period,
    pub columns: Vec<Column>,
    /// `[start, end)` of the whole week.
    pub range: (i64, i64),
    /// Entries that share time with the week, oldest first, whole.
    pub entries: Vec<Entry>,
    /// The grid runs from `top` to `bottom` (positions): 0 to 24 h, plus
    /// an hour above or below in a week with a clock change.
    pub top: i64,
    pub bottom: i64,
    /// "Day starts at", in seconds after midnight: position 0's clock time.
    pub day_start: i64,
}

impl WeekData {
    /// The week that contains `date`.
    pub fn load(db: &Db, cal: &Calendar, day_start_minutes: u16, date: Date) -> Result<WeekData> {
        let period = cal.week(date);
        let (from, to) = cal.period_range(&period);
        let entries = db.entries_between(from, to)?;
        Ok(WeekData::new(cal, day_start_minutes, period, entries))
    }

    pub fn new(
        cal: &Calendar,
        day_start_minutes: u16,
        period: Period,
        entries: Vec<Entry>,
    ) -> WeekData {
        let tz = cal.time_zone();
        let day_start = i64::from(day_start_minutes.min(24 * 60 - 1)) * 60;
        let columns: Vec<Column> = period
            .dates()
            .map(|date| column(cal, tz, day_start, date))
            .collect();
        let top = columns.iter().map(Column::top).min().unwrap_or(0).min(0);
        let bottom = columns
            .iter()
            .map(Column::bottom)
            .max()
            .unwrap_or(DAY)
            .max(DAY);
        let range = (
            columns.first().map_or(0, |c| c.start),
            columns.last().map_or(0, |c| c.end),
        );
        WeekData {
            period,
            columns,
            range,
            entries,
            top,
            bottom,
            day_start,
        }
    }

    pub fn index_of(&self, id: EntryId) -> Option<usize> {
        self.entries.iter().position(|e| e.id == id)
    }

    /// The column an instant falls in.
    pub fn col_of(&self, t: i64) -> Option<usize> {
        self.columns.iter().position(|c| c.start <= t && t < c.end)
    }

    /// Each entry cut at the day boundaries, the running one ending `now`
    /// (SPEC.md 3: entries are split only for display).
    pub fn pieces(&self, now: i64) -> Vec<Piece> {
        let mut out = Vec::with_capacity(self.entries.len() + 2);
        for (i, e) in self.entries.iter().enumerate() {
            let (start, end) = span(e, now);
            for (col, c) in self.columns.iter().enumerate() {
                let (s, t) = (start.max(c.start), end.min(c.end));
                // A timer started just now still gets a (thin) block, so its
                // start can be grabbed.
                let just_started = e.is_running() && s == t && c.start <= start && start < c.end;
                if s < t || just_started {
                    out.push(Piece {
                        entry: i,
                        col,
                        start: s,
                        end: t,
                        cut_before: start < c.start,
                        cut_after: end > c.end,
                    });
                }
            }
        }
        out
    }

    /// Each day's total and the week's, with the running entry up to `now`.
    pub fn totals(&self, now: i64) -> (Vec<i64>, i64) {
        let mut days = vec![0; self.columns.len()];
        for p in self.pieces(now) {
            days[p.col] += p.end - p.start;
        }
        let total = days.iter().sum();
        (days, total)
    }

    /// Where the grid opens: an hour before the week's earliest start, on
    /// the hour, or 08:00 for an empty week (pieces continuing from the
    /// day before don't count, or a late night would open it at midnight).
    pub fn opening_position(&self) -> i64 {
        let earliest = self
            .entries
            .iter()
            .filter_map(|e| {
                let start = e.start.as_second();
                let c = &self.columns[self.col_of(start)?];
                Some(c.y_of(start))
            })
            .min();
        let y = match earliest {
            Some(y) => y.div_euclid(HOUR) * HOUR - HOUR,
            None => (8 * HOUR - self.day_start).rem_euclid(DAY),
        };
        y.max(self.top)
    }

    /// The clock time at grid position `y`, in seconds after midnight.
    pub fn clock_at(&self, y: i64) -> i64 {
        (self.day_start + y).rem_euclid(DAY)
    }

    /// Where a drag can go, or `None` if it can't start: pressing at `t` on
    /// empty space (`entry: None`), or grabbing an entry's body or edge.
    pub fn drag(&self, grab: Grab, entry: Option<usize>, t: i64, now: i64) -> Option<Drag> {
        let (week_start, week_end) = self.range;
        match (grab, entry) {
            (Grab::Create, None) => {
                // The free time around `t`, if it's free and not ahead.
                if t > now || t < week_start || t >= week_end {
                    return None;
                }
                let mut lo = week_start;
                let mut hi = week_end.min(now);
                for e in &self.entries {
                    let (s, end) = (e.start.as_second(), e.end.map(Timestamp::as_second));
                    if s <= t && end.is_none_or(|end| t < end) {
                        return None;
                    }
                    if let Some(end) = end.filter(|&end| end <= t) {
                        lo = lo.max(end);
                    }
                    if s > t {
                        hi = hi.min(s);
                    }
                }
                let anchor = t.clamp(lo, hi);
                Some(Drag {
                    grab,
                    entry: None,
                    id: None,
                    from: (anchor, Some(anchor)),
                    offset: 0,
                    lo,
                    hi,
                    start: anchor,
                    end: Some(anchor),
                })
            }
            (Grab::Create, Some(_)) | (_, None) => None,
            (_, Some(i)) => {
                let e = self.entries.get(i)?;
                let start = e.start.as_second();
                let end = e.end.map(Timestamp::as_second);
                // The running entry's end is now and stays there, and a
                // block can't move without its end.
                if end.is_none() && grab != Grab::Start {
                    return None;
                }
                let prev_end = i
                    .checked_sub(1)
                    .and_then(|p| self.entries[p].end)
                    .map_or(i64::MIN, Timestamp::as_second);
                let next_start = self
                    .entries
                    .get(i + 1)
                    .map_or(i64::MAX, |n| n.start.as_second());
                // An entry that already reaches past an edge of the week
                // may keep that edge, but not go further out.
                let lo = prev_end.max(week_start.min(start));
                let hi = next_start
                    .min(now)
                    .min(end.map_or(week_end, |end| week_end.max(end)));
                Some(Drag {
                    grab,
                    entry: Some(i),
                    id: Some(e.id),
                    from: (start, end),
                    offset: t - start,
                    lo,
                    hi,
                    start,
                    end,
                })
            }
        }
    }
}

/// An entry's `[start, end)`, the running one up to `now`.
fn span(e: &Entry, now: i64) -> (i64, i64) {
    let start = e.start.as_second();
    (start, e.end.map_or(now, Timestamp::as_second).max(start))
}

fn column(cal: &Calendar, tz: &TimeZone, day_start: i64, date: Date) -> Column {
    let (from, to) = cal.day_range(date);
    let (start, end) = (from.as_second(), to.as_second());
    // Clock position (seconds after "day starts at") of an instant.
    let clock = |t: i64| {
        let local = tz.to_datetime(Timestamp::from_second(t).unwrap_or(Timestamp::UNIX_EPOCH));
        let secs = i64::from(local.hour()) * HOUR
            + i64::from(local.minute()) * 60
            + i64::from(local.second());
        (secs - day_start).rem_euclid(DAY)
    };
    // Line the middle of the day up with the hours at the side.
    let middle = start + (end - start) / 2;
    let shift = clock(middle) - (middle - start);
    let change = if end - start == DAY {
        None
    } else {
        tz.following(from)
            .take_while(|tr| tr.timestamp() < to)
            .find(|tr| {
                tz.to_offset(tr.timestamp() - cook_core::jiff::SignedDuration::from_secs(1))
                    != tr.offset()
            })
            .map(|tr| {
                let at = tr.timestamp().as_second();
                let before =
                    tz.to_offset(tr.timestamp() - cook_core::jiff::SignedDuration::from_secs(1));
                let wall = |offset: cook_core::jiff::tz::Offset| {
                    (at + i64::from(offset.seconds())).rem_euclid(DAY)
                };
                Change {
                    at,
                    from: wall(before),
                    to: wall(tr.offset()),
                }
            })
    };
    Column {
        date,
        start,
        end,
        shift: if shift.abs() < DAY / 2 { shift } else { 0 },
        change,
    }
}

/// A clock time on the grid's side: `08:00`, or `8 AM` with the 12-hour
/// clock.
pub fn hour_label(secs_of_day: i64, clock_24h: bool) -> String {
    let h = secs_of_day.rem_euclid(DAY) / HOUR;
    if clock_24h {
        format!("{h:02}:00")
    } else {
        let half = if h < 12 { "AM" } else { "PM" };
        format!("{} {half}", (h + 11) % 12 + 1)
    }
}

/// A clock time to the minute: `02:00`, or `2:00 AM`.
pub fn clock_label(secs_of_day: i64, clock_24h: bool) -> String {
    let s = secs_of_day.rem_euclid(DAY);
    let (h, m) = (s / HOUR, s / 60 % 60);
    if clock_24h {
        format!("{h:02}:{m:02}")
    } else {
        let half = if h < 12 { "AM" } else { "PM" };
        format!("{}:{m:02} {half}", (h + 11) % 12 + 1)
    }
}

/// What a press picked up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grab {
    /// Empty space: a new entry.
    Create,
    /// A block's body: move it, keeping its length.
    Move,
    /// A block's top edge: its start.
    Start,
    /// A block's bottom edge: its end.
    End,
}

/// A drag in progress: what it started from, where it may go, and where it
/// is now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drag {
    pub grab: Grab,
    /// Index into [`WeekData::entries`] when the drag started.
    pub entry: Option<usize>,
    pub id: Option<EntryId>,
    /// The entry's times when the drag started (`end: None` while running).
    pub from: (i64, Option<i64>),
    /// For a move: how far below the entry's start it was grabbed.
    offset: i64,
    /// The free time it may use.
    pub lo: i64,
    pub hi: i64,
    pub start: i64,
    pub end: Option<i64>,
}

/// Rounds `t` to the nearest multiple of `step`.
pub fn snap(t: i64, step: i64) -> i64 {
    (t + step / 2).div_euclid(step) * step
}

impl Drag {
    /// The pointer is over time `t`; `exact` while `Alt` is held.
    pub fn update(&mut self, t: i64, exact: bool) {
        let step = if exact { EXACT } else { SNAP };
        let (from_start, from_end) = self.from;
        match self.grab {
            Grab::Create => {
                // `from` is where the press was, unsnapped.
                let anchor = snap(from_start, step).clamp(self.lo, self.hi);
                let other = snap(t, step).clamp(self.lo, self.hi);
                self.start = anchor.min(other);
                self.end = Some(anchor.max(other));
            }
            Grab::Move => {
                let len = from_end.unwrap_or(from_start) - from_start;
                let start =
                    snap(t - self.offset, step).clamp(self.lo, (self.hi - len).max(self.lo));
                self.start = start;
                self.end = Some(start + len);
            }
            Grab::Start => {
                let last = match from_end {
                    Some(end) => end - MIN_ENTRY_SECS,
                    None => self.hi,
                };
                self.start = snap(t, step).clamp(self.lo.min(last), last);
            }
            Grab::End => {
                let first = from_start + MIN_ENTRY_SECS;
                self.end = Some(snap(t, step).clamp(first, self.hi.max(first)));
            }
        }
    }

    /// A new entry long enough to keep (SPEC.md 3: under a minute isn't
    /// offered).
    pub fn is_offered(&self) -> bool {
        self.end
            .is_none_or(|end| end - self.start >= MIN_ENTRY_SECS)
    }

    /// The times to write on release, if the drag changed anything.
    pub fn result(&self) -> Option<(i64, Option<i64>)> {
        let changed = (self.start, self.end) != self.from;
        (changed && self.is_offered()).then_some((self.start, self.end))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cook_core::jiff::civil::{Weekday, date};
    use cook_core::{EntryInput, ProjectId};

    fn cet() -> TimeZone {
        TimeZone::posix("CET-1CEST,M3.5.0,M10.5.0/3").unwrap()
    }

    fn at(local: &str) -> i64 {
        local
            .parse::<cook_core::jiff::civil::DateTime>()
            .unwrap()
            .to_zoned(cet())
            .unwrap()
            .timestamp()
            .as_second()
    }

    fn ts(local: &str) -> Timestamp {
        Timestamp::from_second(at(local)).unwrap()
    }

    /// A database in CET with the clock at Wednesday 25 Nov 2026, 15:00.
    fn db(now: &str) -> Db {
        let mut db = Db::open_in_memory().unwrap();
        db.set_time_zone(cet());
        db.set_clock(Some(ts(now)));
        db
    }

    fn add(db: &mut Db, p: ProjectId, from: &str, to: &str) -> Entry {
        db.add_entry(&EntryInput {
            project_id: p,
            task_id: None,
            start: ts(from),
            end: Some(ts(to)),
            note: String::new(),
        })
        .unwrap()
    }

    fn week(db: &Db, day_start_minutes: u16, week_start: Weekday, d: Date) -> WeekData {
        let cal = Calendar::new(db.time_zone().clone(), day_start_minutes, week_start);
        WeekData::load(db, &cal, day_start_minutes, d).unwrap()
    }

    #[test]
    fn an_entry_across_midnight_is_two_pieces_in_two_columns() {
        let mut db = db("2026-11-25T15:00");
        let p = db.create_project("Webapp").unwrap();
        add(&mut db, p.id, "2026-11-24T22:40", "2026-11-25T00:30");
        add(&mut db, p.id, "2026-11-25T09:00", "2026-11-25T10:00");
        db.start(p.id, None, "").unwrap();
        let w = week(&db, 0, Weekday::Monday, date(2026, 11, 25));
        assert_eq!(w.columns[0].date, date(2026, 11, 23));
        assert_eq!((w.top, w.bottom), (0, 24 * HOUR));
        let now = at("2026-11-25T15:20");
        let pieces = w.pieces(now);
        assert_eq!(pieces.len(), 4);
        assert_eq!(
            (pieces[0].col, pieces[0].cut_before, pieces[0].cut_after),
            (1, false, true)
        );
        assert_eq!(pieces[0].end, at("2026-11-25T00:00"));
        assert_eq!(
            (pieces[1].col, pieces[1].cut_before, pieces[1].cut_after),
            (2, true, false)
        );
        assert_eq!(w.columns[2].y_of(pieces[1].end), 30 * 60);
        // The running entry grows to now.
        assert_eq!(pieces[3].end, now);
        let (days, total) = w.totals(now);
        assert_eq!(days[1], 80 * 60);
        assert_eq!(days[2], 30 * 60 + HOUR + 20 * 60);
        assert_eq!(total, days.iter().sum::<i64>());
        // Opens an hour before the earliest start: 09:00 → 08:00, not at
        // midnight for the piece after midnight.
        assert_eq!(w.opening_position(), 8 * HOUR);
    }

    #[test]
    fn day_starts_at_four_moves_the_night_to_the_day_before() {
        let mut db = db("2026-11-25T15:00");
        let p = db.create_project("Webapp").unwrap();
        add(&mut db, p.id, "2026-11-25T01:00", "2026-11-25T02:00");
        let w = week(&db, 240, Weekday::Monday, date(2026, 11, 25));
        let pieces = w.pieces(at("2026-11-25T15:00"));
        assert_eq!(pieces.len(), 1);
        // Tuesday's column, 21 hours below its 04:00 start.
        assert_eq!(pieces[0].col, 1);
        assert_eq!(w.columns[1].y_of(pieces[0].start), 21 * HOUR);
        assert_eq!(w.clock_at(21 * HOUR), HOUR);
        assert_eq!(w.clock_at(0), 4 * HOUR);
        // 08:00 is 4 hours below 04:00; opening an hour before 01:00 is
        // 20 hours down.
        assert_eq!(w.opening_position(), 20 * HOUR);
        let empty = week(&db, 240, Weekday::Monday, date(2026, 11, 11));
        assert_eq!(empty.opening_position(), 4 * HOUR);
    }

    #[test]
    fn the_spring_day_is_23_hours_and_its_daytime_lines_up() {
        let db = db("2026-11-25T15:00");
        let w = week(&db, 0, Weekday::Monday, date(2026, 3, 29));
        let sunday = &w.columns[6];
        assert_eq!(sunday.date, date(2026, 3, 29));
        assert_eq!(sunday.end - sunday.start, 23 * HOUR);
        // Shorter at the top: 09:00 is still 9 hours down.
        assert_eq!((sunday.top(), sunday.bottom()), (HOUR, 24 * HOUR));
        assert_eq!(sunday.y_of(at("2026-03-29T09:00")), 9 * HOUR);
        assert_eq!(sunday.t_at(9 * HOUR), at("2026-03-29T09:00"));
        assert_eq!(sunday.t_at(0), sunday.start);
        let change = sunday.change.unwrap();
        assert_eq!(change.at, at("2026-03-29T03:00"));
        assert_eq!((change.from, change.to), (2 * HOUR, 3 * HOUR));
        assert_eq!((w.top, w.bottom), (0, 24 * HOUR));
        assert!(
            w.columns[..6]
                .iter()
                .all(|c| c.shift == 0 && c.change.is_none())
        );
    }

    #[test]
    fn the_autumn_day_is_25_hours_and_reaches_an_hour_above() {
        let mut db = db("2026-11-25T15:00");
        let p = db.create_project("Webapp").unwrap();
        // 01:30 CEST to 04:00 CET: three and a half hours.
        add(&mut db, p.id, "2026-10-25T01:30", "2026-10-25T04:00");
        let w = week(&db, 0, Weekday::Monday, date(2026, 10, 25));
        let sunday = &w.columns[6];
        assert_eq!(sunday.end - sunday.start, 25 * HOUR);
        assert_eq!((sunday.top(), sunday.bottom()), (-HOUR, 24 * HOUR));
        assert_eq!((w.top, w.bottom), (-HOUR, 24 * HOUR));
        assert_eq!(sunday.y_of(at("2026-10-25T09:00")), 9 * HOUR);
        let piece = w.pieces(at("2026-11-25T15:00"))[0];
        assert_eq!(piece.end - piece.start, 3 * HOUR + 30 * 60);
        assert_eq!(sunday.y_of(piece.end), 4 * HOUR);
        let change = sunday.change.unwrap();
        assert_eq!((change.from, change.to), (3 * HOUR, 2 * HOUR));
        // The hour above the grid's usual top reads 23:00.
        assert_eq!(w.clock_at(-HOUR), 23 * HOUR);
    }

    #[test]
    fn a_week_can_start_on_sunday() {
        let db = db("2026-11-25T15:00");
        let w = week(&db, 0, Weekday::Sunday, date(2026, 11, 25));
        assert_eq!(w.columns[0].date, date(2026, 11, 22));
        assert_eq!(w.columns[6].date, date(2026, 11, 28));
        assert_eq!(w.range.0, at("2026-11-22T00:00"));
        assert_eq!(w.range.1, at("2026-11-29T00:00"));
    }

    #[test]
    fn labels_on_both_clocks() {
        assert_eq!(hour_label(8 * HOUR, true), "08:00");
        assert_eq!(hour_label(0, false), "12 AM");
        assert_eq!(hour_label(12 * HOUR, false), "12 PM");
        assert_eq!(hour_label(23 * HOUR, false), "11 PM");
        assert_eq!(clock_label(2 * HOUR, true), "02:00");
        assert_eq!(clock_label(14 * HOUR + 5 * 60, false), "2:05 PM");
    }

    #[test]
    fn snapping() {
        assert_eq!(
            snap(at("2026-11-25T09:02:29"), SNAP),
            at("2026-11-25T09:00")
        );
        assert_eq!(
            snap(at("2026-11-25T09:02:30"), SNAP),
            at("2026-11-25T09:05")
        );
        assert_eq!(
            snap(at("2026-11-25T09:02:29"), EXACT),
            at("2026-11-25T09:02")
        );
        assert_eq!(
            snap(at("2026-11-25T09:02:31"), EXACT),
            at("2026-11-25T09:03")
        );
    }

    /// Monday 09:00–10:00, 10:30–11:00:15, and a timer since Wednesday 14:00.
    fn three() -> (Db, WeekData) {
        let mut db = db("2026-11-25T15:00");
        let p = db.create_project("Webapp").unwrap();
        add(&mut db, p.id, "2026-11-23T09:00", "2026-11-23T10:00");
        add(&mut db, p.id, "2026-11-23T10:30", "2026-11-23T11:00:15");
        db.set_clock(Some(ts("2026-11-25T14:00")));
        db.start(p.id, None, "").unwrap();
        db.set_clock(Some(ts("2026-11-25T15:00")));
        let w = week(&db, 0, Weekday::Monday, date(2026, 11, 25));
        (db, w)
    }

    #[test]
    fn creating_stops_at_neighbours_now_and_the_week() {
        let (_, w) = three();
        let now = at("2026-11-25T15:00");
        // Between the two Monday entries.
        let mut d = w
            .drag(Grab::Create, None, at("2026-11-23T10:07"), now)
            .unwrap();
        assert_eq!(
            (d.lo, d.hi),
            (at("2026-11-23T10:00"), at("2026-11-23T10:30"))
        );
        assert!(!d.is_offered());
        d.update(at("2026-11-23T10:21"), false);
        assert_eq!(
            (d.start, d.end),
            (at("2026-11-23T10:05"), Some(at("2026-11-23T10:20")))
        );
        d.update(at("2026-11-23T11:30"), false);
        assert_eq!(d.end, Some(at("2026-11-23T10:30")));
        d.update(at("2026-11-23T08:00"), false);
        assert_eq!(
            (d.start, d.end),
            (at("2026-11-23T10:00"), Some(at("2026-11-23T10:05")))
        );
        assert!(d.result().is_some());
        // Back to where it started (exact minutes with Alt): under a minute
        // isn't offered.
        d.update(at("2026-11-23T10:07:20"), true);
        assert!(!d.is_offered() && d.result().is_none());
        // Before Monday's first entry, up to the week's start.
        let mut d = w
            .drag(Grab::Create, None, at("2026-11-23T01:00"), now)
            .unwrap();
        d.update(at("2026-11-22T20:00"), false);
        assert_eq!(d.start, at("2026-11-23T00:00"));
        // Inside an entry, inside the running one, and ahead of now: no.
        assert!(
            w.drag(Grab::Create, None, at("2026-11-23T09:30"), now)
                .is_none()
        );
        assert!(
            w.drag(Grab::Create, None, at("2026-11-25T14:30"), now)
                .is_none()
        );
        assert!(
            w.drag(Grab::Create, None, at("2026-11-26T09:00"), now)
                .is_none()
        );
    }

    #[test]
    fn creating_stops_at_now_without_a_timer() {
        let mut db = db("2026-11-25T15:00");
        let p = db.create_project("Webapp").unwrap();
        add(&mut db, p.id, "2026-11-25T09:00", "2026-11-25T10:00");
        let w = week(&db, 0, Weekday::Monday, date(2026, 11, 25));
        let now = at("2026-11-25T15:00");
        let mut d = w
            .drag(Grab::Create, None, at("2026-11-25T14:00"), now)
            .unwrap();
        d.update(at("2026-11-25T18:00"), false);
        assert_eq!((d.start, d.end), (at("2026-11-25T14:00"), Some(now)));
        d.update(at("2026-11-25T08:00"), false);
        assert_eq!(d.start, at("2026-11-25T10:00"));
    }

    #[test]
    fn moving_keeps_the_length_and_stops_at_neighbours() {
        let (_, w) = three();
        let now = at("2026-11-25T15:00");
        // Grab the first entry 20 minutes below its start.
        let mut d = w
            .drag(Grab::Move, Some(0), at("2026-11-23T09:20"), now)
            .unwrap();
        d.update(at("2026-11-23T07:43"), false);
        assert_eq!(
            (d.start, d.end),
            (at("2026-11-23T07:25"), Some(at("2026-11-23T08:25")))
        );
        d.update(at("2026-11-23T07:43"), true);
        assert_eq!(d.start, at("2026-11-23T07:23"));
        // Down into the next one: it stops against it.
        d.update(at("2026-11-23T12:00"), false);
        assert_eq!(
            (d.start, d.end),
            (at("2026-11-23T09:30"), Some(at("2026-11-23T10:30")))
        );
        // Up past the week's start.
        d.update(at("2026-11-22T12:00"), false);
        assert_eq!(d.start, at("2026-11-23T00:00"));
        // The second entry can move into the free days after it, but not
        // past the running entry's start.
        let mut d = w
            .drag(Grab::Move, Some(1), at("2026-11-23T10:30"), now)
            .unwrap();
        d.update(at("2026-11-25T14:00"), false);
        assert_eq!(d.end, Some(at("2026-11-25T14:00")));
        assert_eq!(d.end.unwrap() - d.start, 30 * 60 + 15);
        // Unchanged: nothing to write.
        let d = w
            .drag(Grab::Move, Some(0), at("2026-11-23T09:20"), now)
            .unwrap();
        assert_eq!(d.result(), None);
    }

    #[test]
    fn resizing_never_goes_under_a_minute_and_the_running_end_is_fixed() {
        let (_, w) = three();
        let now = at("2026-11-25T15:00");
        let mut d = w
            .drag(Grab::End, Some(0), at("2026-11-23T10:00"), now)
            .unwrap();
        d.update(at("2026-11-23T08:00"), false);
        assert_eq!(d.end, Some(at("2026-11-23T09:01")));
        d.update(at("2026-11-23T10:13"), false);
        assert_eq!(d.end, Some(at("2026-11-23T10:15")));
        d.update(at("2026-11-23T10:44"), false);
        assert_eq!(d.end, Some(at("2026-11-23T10:30")));
        assert_eq!(
            d.result(),
            Some((at("2026-11-23T09:00"), Some(at("2026-11-23T10:30"))))
        );

        let mut d = w
            .drag(Grab::Start, Some(1), at("2026-11-23T10:30"), now)
            .unwrap();
        d.update(at("2026-11-23T11:30"), false);
        assert_eq!(d.start, at("2026-11-23T10:59:15"));
        d.update(at("2026-11-23T09:30"), false);
        assert_eq!(d.start, at("2026-11-23T10:00"));

        // The running entry: its start moves, up to now; nothing else.
        let running = 2;
        assert!(
            w.drag(Grab::End, Some(running), at("2026-11-25T15:00"), now)
                .is_none()
        );
        assert!(
            w.drag(Grab::Move, Some(running), at("2026-11-25T14:30"), now)
                .is_none()
        );
        let mut d = w
            .drag(Grab::Start, Some(running), at("2026-11-25T14:00"), now)
            .unwrap();
        d.update(at("2026-11-25T17:00"), false);
        assert_eq!((d.start, d.end), (now, None));
        d.update(at("2026-11-23T08:00"), false);
        assert_eq!(d.start, at("2026-11-23T11:00:15"));
        assert_eq!(d.result(), Some((at("2026-11-23T11:00:15"), None)));
    }

    #[test]
    fn a_timer_started_just_now_still_has_a_block() {
        let mut db = db("2026-11-25T15:00");
        let p = db.create_project("Webapp").unwrap();
        db.start(p.id, None, "").unwrap();
        let w = week(&db, 0, Weekday::Monday, date(2026, 11, 25));
        let now = at("2026-11-25T15:00");
        let pieces = w.pieces(now);
        assert_eq!(pieces.len(), 1);
        assert_eq!(
            (pieces[0].col, pieces[0].start, pieces[0].end),
            (2, now, now)
        );
        assert!(w.drag(Grab::Start, Some(0), now, now).is_some());
    }

    #[test]
    fn an_entry_across_the_week_edge_keeps_its_outer_edge() {
        let mut db = db("2026-11-25T15:00");
        let p = db.create_project("Webapp").unwrap();
        add(&mut db, p.id, "2026-11-22T23:00", "2026-11-23T01:00");
        let w = week(&db, 0, Weekday::Monday, date(2026, 11, 25));
        let now = at("2026-11-25T15:00");
        let mut d = w
            .drag(Grab::Move, Some(0), at("2026-11-23T00:30"), now)
            .unwrap();
        d.update(at("2026-11-22T20:00"), false);
        assert_eq!(d.start, at("2026-11-22T23:00"));
        d.update(at("2026-11-23T02:30"), false);
        assert_eq!(d.start, at("2026-11-23T01:00"));
        let mut d = w
            .drag(Grab::End, Some(0), at("2026-11-23T01:00"), now)
            .unwrap();
        d.update(at("2026-11-23T03:00"), false);
        assert_eq!(d.end, Some(at("2026-11-23T03:00")));
    }
}
