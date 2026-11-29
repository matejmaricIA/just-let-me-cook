//! The Stats screen's data and rules (SPEC.md 4.8), without egui: the range
//! and how it moves, typed dates, what's read for a range, the bars'
//! grouping, the heatmap's layout and shades, what a running timer adds
//! between reads, and the screen's texts. `stats_view.rs` draws it.
//!
//! The numbers come from `core`'s [`Db::stats`] (step 1): the time entries
//! spend inside the range, split at logical day boundaries ("day starts
//! at"), with archived projects counted and deleted entries not. The screen
//! writes nothing. As elsewhere, totals that include the running timer are
//! read once and grown with the clock between reads ([`Growth`]), so the
//! once-a-second frame never touches the database.

use std::borrow::Cow;
use std::collections::HashMap;

use cook_core::jiff::civil::{Date, Weekday, date};
use cook_core::jiff::{Timestamp, ToSpan};
use cook_core::{Calendar, DayTotals, Db, Error, Period, PeriodKind, ProjectId, Result, TaskId};

use super::data::{Snapshot, grown, long_date, month_name, week_text};

/// How many tasks "Top tasks" lists (step 6, Decision 11).
pub const TOP_TASKS: usize = 10;

// ---- the screen's state ------------------------------------------------------------

/// What the screen shows, kept while the window is open (Decision 1).
#[derive(Default)]
pub struct StatsState {
    period: Option<Period>,
    /// Narrowed to this project (Decision 9).
    pub project: Option<ProjectId>,
    /// The Custom range's fields, while typed in.
    pub from: DateField,
    pub to: DateField,
    /// The range or the narrowing changed: the main window re-reads.
    changed: bool,
}

/// A date field's typing, while it differs from the range.
#[derive(Default)]
pub struct DateField {
    pub text: Option<String>,
    pub problem: Option<String>,
}

impl StatsState {
    /// The range on screen: this week until another is chosen.
    pub fn period(&mut self, snap: &Snapshot) -> Period {
        *self.period.get_or_insert(snap.week)
    }

    pub fn current(&self) -> Option<Period> {
        self.period
    }

    pub fn set(&mut self, period: Period) {
        if self.period != Some(period) {
            self.period = Some(period);
            self.changed = true;
            self.from = DateField::default();
            self.to = DateField::default();
        }
    }

    /// Narrows to a project, or back to all of them.
    pub fn narrow(&mut self, project: Option<ProjectId>) {
        if self.project != project {
            self.project = project;
            self.changed = true;
        }
    }

    /// A click on a project in the list: narrows to it, or back to all
    /// projects when it's the one narrowed to.
    pub fn toggle(&mut self, project: ProjectId) {
        self.narrow((self.project != Some(project)).then_some(project));
    }

    /// `←` / `→`: the previous or next range of the same kind.
    pub fn step(&mut self, snap: &Snapshot, n: i32) {
        let p = self.period(snap).step(n);
        self.set(p);
    }

    /// `T`: back to the range with today (Decision 3).
    pub fn back_to_today(&mut self, snap: &Snapshot) {
        let p = back_to_today(&self.period(snap), &snap.cal, snap.today);
        self.set(p);
    }

    /// A range button: Day, Week, Month, Year or Custom (Decision 2).
    pub fn switch(&mut self, snap: &Snapshot, kind: PeriodKind) {
        let p = with_kind(&self.period(snap), kind, &snap.cal, snap.today);
        self.set(p);
    }

    /// Whether the main window should re-read, once.
    pub fn take_changed(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }

    /// Before a read: the range fitted to the settings (a changed week
    /// start), and the narrowing dropped if its project is gone.
    pub fn fit(&mut self, snap: &Snapshot) -> (Period, Option<ProjectId>) {
        let p = refit(&self.period(snap), &snap.cal, snap.today);
        self.period = Some(p);
        if let Some(id) = self.project
            && snap.project(id).is_none()
        {
            self.project = None;
        }
        (p, self.project)
    }

    /// A new day: a range that held yesterday's "today" moves on with it,
    /// as the Day and Week views do. A Custom range stays.
    pub fn new_day(&mut self, old_today: Date, snap: &Snapshot) {
        if let Some(p) = self.period
            && p.kind != PeriodKind::Custom
            && p.contains(old_today)
        {
            self.period = Some(of_kind(p.kind, snap.today, &snap.cal));
        }
    }
}

/// The range of `kind` holding `anchor`; a Custom one is a single day.
fn of_kind(kind: PeriodKind, anchor: Date, cal: &Calendar) -> Period {
    match kind {
        PeriodKind::Day => Period::day(anchor),
        PeriodKind::Week => cal.week(anchor),
        PeriodKind::Month => Period::month(anchor),
        PeriodKind::Year => Period::year(anchor),
        PeriodKind::Custom => Period::custom(anchor, anchor),
    }
}

/// Switching kind keeps your place: the new range holds today if the old
/// one did, otherwise the old one's last day. Custom takes the range on
/// screen as it is.
pub fn with_kind(current: &Period, kind: PeriodKind, cal: &Calendar, today: Date) -> Period {
    if kind == PeriodKind::Custom {
        return Period::custom(current.first, current.last);
    }
    let anchor = if current.contains(today) {
        today
    } else {
        current.last
    };
    of_kind(kind, anchor, cal)
}

/// `T`: the range of the same kind with today; a Custom range keeps its
/// length and ends today.
pub fn back_to_today(current: &Period, cal: &Calendar, today: Date) -> Period {
    match current.kind {
        PeriodKind::Custom => {
            let back = current.day_count() as i64 - 1;
            Period::custom(add_days(today, -back), today)
        }
        kind => of_kind(kind, today, cal),
    }
}

/// A week range after the week start changed: the new week with today in
/// it, or with the old week's first day. Other ranges don't depend on it.
pub fn refit(current: &Period, cal: &Calendar, today: Date) -> Period {
    match current.kind {
        PeriodKind::Week if current.contains(today) => cal.week(today),
        PeriodKind::Week => cal.week(current.first),
        _ => *current,
    }
}

// ---- typed dates (Decision 4) -----------------------------------------------------

/// A typed date: `2026-11-01`, `1.11.2026`, `1.11.26`, `1.11.`, `1.11`,
/// `1 Nov 2026`, `1 november`, `Nov 1`, `Nov 1, 2026`, or `today`. Without
/// a year, this year. `None` if it isn't one.
pub fn parse_date(text: &str, today: Date) -> Option<Date> {
    let s = text.trim().to_lowercase();
    if s.is_empty() {
        return None;
    }
    if s == "today" {
        return Some(today);
    }
    let ymd = |y: i16, m: i64, d: i64| -> Option<Date> {
        Date::new(y, i8::try_from(m).ok()?, i8::try_from(d).ok()?).ok()
    };
    if s.contains('-') {
        let mut parts = s.split('-').map(str::trim);
        let (y, m, d) = (parts.next()?, parts.next()?, parts.next()?);
        if parts.next().is_some() || y.len() != 4 {
            return None;
        }
        return ymd(year(y)?, number(m)?, number(d)?);
    }
    if s.contains('.') {
        let parts: Vec<&str> = s.strip_suffix('.').unwrap_or(&s).split('.').collect();
        return match parts.as_slice() {
            [d, m] => ymd(today.year(), number(m.trim())?, number(d.trim())?),
            [d, m, y] => ymd(year(y.trim())?, number(m.trim())?, number(d.trim())?),
            _ => None,
        };
    }
    let words: Vec<&str> = s
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|w| !w.is_empty())
        .collect();
    let month = words.iter().position(|w| month_of(w).is_some())?;
    let m = month_of(words[month])?;
    let rest: Vec<&str> = words
        .iter()
        .enumerate()
        .filter(|&(i, _)| i != month)
        .map(|(_, w)| *w)
        .collect();
    match rest.as_slice() {
        [d] if d.len() <= 2 => ymd(today.year(), m, number(d)?),
        [d, y] if d.len() <= 2 => ymd(year(y)?, m, number(d)?),
        _ => None,
    }
}

/// A month's name or the start of one, at least three letters: `nov`,
/// `november`.
fn month_of(word: &str) -> Option<i64> {
    if word.len() < 3 {
        return None;
    }
    (1..=12).find(|&m| month_name(m as i8).to_lowercase().starts_with(word))
}

/// Four digits, or two for this century.
fn year(text: &str) -> Option<i16> {
    let n = number(text)?;
    match text.len() {
        4 => i16::try_from(n).ok(),
        2 => i16::try_from(2000 + n).ok(),
        _ => None,
    }
}

fn number(text: &str) -> Option<i64> {
    if text.is_empty() || text.len() > 4 || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// A date as the Custom fields show it: `1 Nov 2026`.
pub fn show_date(d: Date) -> String {
    format!("{} {} {}", d.day(), &month_name(d.month())[..3], d.year())
}

// ---- what's read for a range ---------------------------------------------------------

/// What one bar of "per day" covers (Decision 5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Day,
    Week,
    Month,
    Year,
}

/// One bar: its days, its total and each project's part, in the order of
/// the range's projects (most time first), so the colors stack the same
/// way in every bar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bar {
    pub first: Date,
    pub last: Date,
    pub total_secs: i64,
    pub by_project: Vec<(ProjectId, i64)>,
}

impl Bar {
    pub fn contains(&self, d: Date) -> bool {
        self.first <= d && d <= self.last
    }
}

/// A task in "Top tasks".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TopTask {
    pub id: TaskId,
    pub project: ProjectId,
    pub title: String,
    pub secs: i64,
}

/// The year heatmap: one total per day of the year (Decision 7), laid out
/// in a column per week and a row per weekday.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heatmap {
    /// 1 January.
    pub first: Date,
    pub secs: Vec<i64>,
    pub week_start: Weekday,
    /// The shades' steps (Decision 8): a day with time is shade 1, plus one
    /// for each step it reaches.
    steps: [i64; 3],
}

/// Everything the Stats screen shows for a range, read at `loaded_at`.
pub struct StatsData {
    pub period: Period,
    /// Narrowed to this project.
    pub project: Option<ProjectId>,
    /// `[start, end)` of the range.
    pub range: (Timestamp, Timestamp),
    /// Today when this was read, and its `[start, end)`.
    pub today: Date,
    today_range: (Timestamp, Timestamp),
    pub loaded_at: Timestamp,
    /// The range's total (narrowed, if it is).
    pub total_secs: i64,
    /// The range's days up to today: what the average divides by.
    pub elapsed_days: usize,
    /// Every project's time in the range, most first, never narrowed: the
    /// list, which stays as it was while narrowed (Decision 9).
    pub projects: Vec<(ProjectId, i64)>,
    pub unit: Option<Unit>,
    pub bars: Vec<Bar>,
    pub heat: Heatmap,
    /// The top tasks with their titles, plus the running task if it counts
    /// and isn't among them (it may grow into them).
    tasks: Vec<TopTask>,
}

impl StatsData {
    /// One `Db::stats` for the range, the heatmap's year unless the range
    /// already holds it, and the top tasks' titles. While narrowed, the
    /// list needs the range not narrowed: from `earlier` (the read on
    /// screen) when only the narrowing changed, otherwise a second read.
    pub fn load(
        db: &Db,
        snap: &Snapshot,
        period: Period,
        project: Option<ProjectId>,
        earlier: Option<&StatsData>,
    ) -> Result<StatsData> {
        let cal = &snap.cal;
        let loaded_at = db.now();
        let today = cal.today(loaded_at);
        let range = cal.period_range(&period);
        let shown = db.stats(cal, &period, project)?;
        let projects = match (project, earlier) {
            (None, _) => shown.by_project.clone(),
            (Some(_), Some(e)) if e.period == period => e.project_rows(&e.growth(snap, loaded_at)),
            (Some(_), _) => db.stats(cal, &period, None)?.by_project,
        };
        let order: Vec<ProjectId> = shown.by_project.iter().map(|&(p, _)| p).collect();
        let unit = unit_for(period.day_count());
        let bars = unit.map_or_else(Vec::new, |u| {
            group(&shown.days, u, cal.week_start(), &order)
        });
        let heat = Heatmap::load(db, cal, &period, project, &shown.days, today)?;

        // The running task, when it counts here: it may grow into the list.
        let running_task = snap.running.as_ref().and_then(|r| {
            let counts = project.is_none_or(|p| p == r.project);
            let now_inside = range.0 <= loaded_at && loaded_at < range.1;
            r.task.filter(|_| counts && now_inside)
        });
        let mut wanted: Vec<(TaskId, i64)> =
            shown.by_task.iter().take(TOP_TASKS).copied().collect();
        if let Some(task) = running_task
            && !wanted.iter().any(|w| w.0 == task)
        {
            let secs = shown
                .by_task
                .iter()
                .find(|w| w.0 == task)
                .map_or(0, |w| w.1);
            wanted.push((task, secs));
        }
        let mut tasks = Vec::with_capacity(wanted.len());
        for (id, secs) in wanted {
            match db.task(id) {
                Ok(t) => tasks.push(TopTask {
                    id,
                    project: t.project_id,
                    title: t.title,
                    secs,
                }),
                // Deleted meanwhile: its entries lose the link anyway.
                Err(Error::NotFound) => {}
                Err(e) => return Err(e),
            }
        }

        Ok(StatsData {
            period,
            project,
            range,
            today,
            today_range: cal.day_range(today),
            loaded_at,
            total_secs: shown.total_secs,
            elapsed_days: period.elapsed_days(today),
            projects,
            unit,
            bars,
            heat,
            tasks,
        })
    }

    /// What the running timer added since the read, at `now`.
    pub fn growth(&self, snap: &Snapshot, now: Timestamp) -> Growth {
        let Some(r) = &snap.running else {
            return Growth::default();
        };
        let counts = self.project.is_none_or(|p| p == r.project);
        let list = grown(self.loaded_at, now, self.range);
        let today_inside = (
            self.range.0.max(self.today_range.0),
            self.range.1.min(self.today_range.1),
        );
        let in_year = self.heat.index_of(self.today).is_some();
        let only = |secs: i64| if counts { secs } else { 0 };
        Growth {
            project: Some(r.project),
            task: r.task,
            list,
            shown: only(list),
            bar: only(grown(self.loaded_at, now, today_inside)),
            square: if in_year {
                only(grown(self.loaded_at, now, self.today_range))
            } else {
                0
            },
        }
    }

    pub fn total(&self, g: &Growth) -> i64 {
        self.total_secs + g.shown
    }

    /// The daily average, or `None` for a range that's entirely ahead.
    pub fn average(&self, g: &Growth) -> Option<i64> {
        (self.elapsed_days > 0).then(|| self.total(g) / self.elapsed_days as i64)
    }

    /// The project list, with the running timer grown, most time first.
    pub fn project_rows(&self, g: &Growth) -> Vec<(ProjectId, i64)> {
        let mut rows = self.projects.clone();
        if let Some(p) = g.project
            && g.list > 0
        {
            match rows.iter_mut().find(|(id, _)| *id == p) {
                Some((_, secs)) => *secs += g.list,
                None => rows.push((p, g.list)),
            }
            sort_desc(&mut rows);
        }
        rows
    }

    /// What the list's percentages are of: every project's time.
    pub fn list_total(&self, g: &Growth) -> i64 {
        self.projects.iter().map(|&(_, s)| s).sum::<i64>() + g.list
    }

    /// The bars, today's grown.
    pub fn bars_now(&self, g: &Growth) -> Cow<'_, [Bar]> {
        let Some(project) = g.project.filter(|_| g.bar > 0) else {
            return Cow::Borrowed(&self.bars);
        };
        let Some(i) = self.bars.iter().position(|b| b.contains(self.today)) else {
            return Cow::Borrowed(&self.bars);
        };
        let mut bars = self.bars.clone();
        let bar = &mut bars[i];
        bar.total_secs += g.bar;
        add_to(&mut bar.by_project, project, g.bar);
        Cow::Owned(bars)
    }

    /// Day `i` of the heatmap, today's grown.
    pub fn square(&self, i: usize, g: &Growth) -> i64 {
        let secs = self.heat.secs.get(i).copied().unwrap_or(0);
        if Some(i) == self.heat.index_of(self.today) {
            secs + g.square
        } else {
            secs
        }
    }

    /// "Top tasks", the running task grown.
    pub fn top_tasks(&self, g: &Growth) -> Vec<TopTask> {
        let mut tasks = self.tasks.clone();
        if let Some(task) = g.task
            && let Some(t) = tasks.iter_mut().find(|t| t.id == task)
        {
            t.secs += g.shown;
        }
        tasks.retain(|t| t.secs > 0);
        tasks.sort_by(|a, b| b.secs.cmp(&a.secs).then(a.id.cmp(&b.id)));
        tasks.truncate(TOP_TASKS);
        tasks
    }

    /// For the tour's click script: what's on screen, as one trace mark
    /// (`ui_stats:week:2026-11-23:2026-11-29:all:<total secs>`).
    pub fn trace_name(&self, snap: &Snapshot) -> String {
        let kind = match self.period.kind {
            PeriodKind::Day => "day",
            PeriodKind::Week => "week",
            PeriodKind::Month => "month",
            PeriodKind::Year => "year",
            PeriodKind::Custom => "custom",
        };
        let project = self.project.map_or_else(
            || "all".to_owned(),
            |id| {
                snap.project(id)
                    .map_or("?".to_owned(), |p| p.name.replace(' ', "_"))
            },
        );
        format!(
            "ui_stats:{kind}:{}:{}:{project}:{}",
            self.period.first, self.period.last, self.total_secs
        )
    }
}

/// What the running timer added since a read, in each place it shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Growth {
    pub project: Option<ProjectId>,
    pub task: Option<TaskId>,
    /// Inside the range, for the project list (never narrowed)…
    pub list: i64,
    /// …and for the rest: the same, or 0 while narrowed to another project.
    pub shown: i64,
    /// Inside today and the range: today's bar.
    pub bar: i64,
    /// Inside today, if it's in the heatmap's year: today's square.
    pub square: i64,
}

// ---- the bars (Decision 5) ---------------------------------------------------------

/// One bar per day up to 62 days, then per week up to 106 weeks, per month
/// up to 12 years, and per year beyond. A single day has none.
pub fn unit_for(days: usize) -> Option<Unit> {
    match days {
        0 | 1 => None,
        2..=62 => Some(Unit::Day),
        63..=742 => Some(Unit::Week),
        743..=4383 => Some(Unit::Month),
        _ => Some(Unit::Year),
    }
}

/// Adds the days up into bars of `unit`. A week starts on `week_start`, so
/// the first and last week of a range may be partial.
///
/// Each bar adds into one slot per project, in `order`'s ranks, so ten
/// years of days into months stays a few hundred microseconds.
pub fn group(days: &[DayTotals], unit: Unit, week_start: Weekday, order: &[ProjectId]) -> Vec<Bar> {
    let rank: HashMap<ProjectId, usize> = order.iter().enumerate().map(|(i, &p)| (p, i)).collect();
    let mut bars: Vec<Bar> = Vec::new();
    let mut slots = vec![0i64; order.len()];
    let close = |bar: &mut Bar, slots: &mut [i64]| {
        let mut ranked: Vec<(ProjectId, i64)> = order
            .iter()
            .zip(slots.iter_mut())
            .filter(|(_, s)| **s > 0)
            .map(|(&p, s)| (p, std::mem::take(s)))
            .collect();
        ranked.append(&mut bar.by_project);
        bar.by_project = ranked;
    };
    for d in days {
        let starts = match unit {
            Unit::Day => true,
            Unit::Week => d.date.weekday() == week_start,
            Unit::Month => d.date.day() == 1,
            Unit::Year => d.date.day() == 1 && d.date.month() == 1,
        };
        if starts || bars.is_empty() {
            if let Some(bar) = bars.last_mut() {
                close(bar, &mut slots);
            }
            bars.push(Bar {
                first: d.date,
                last: d.date,
                total_secs: 0,
                by_project: Vec::new(),
            });
        }
        if let Some(bar) = bars.last_mut() {
            bar.last = d.date;
            bar.total_secs += d.total_secs;
            for (p, secs) in &d.by_project {
                // Every project with time is in `order`; one that isn't
                // (only in a test's hand-made days) still counts.
                match rank.get(p) {
                    Some(&i) => slots[i] += secs,
                    None => add_to(&mut bar.by_project, *p, *secs),
                }
            }
        }
    }
    if let Some(bar) = bars.last_mut() {
        close(bar, &mut slots);
    }
    bars
}

/// The bar's name in its hover text: `Wed 25 Nov`, `23 – 29 Nov 2026`,
/// `November 2026`, `2026`.
pub fn bar_title(bar: &Bar, unit: Unit, today: Date) -> String {
    match unit {
        Unit::Day => super::data::short_date(bar.first, today),
        Unit::Week => week_text(bar.first, bar.last),
        Unit::Month => format!("{} {}", month_name(bar.first.month()), bar.first.year()),
        Unit::Year => bar.first.year().to_string(),
    }
}

/// The label under bar `i`, if it gets one: the day of the month for days;
/// for weeks the month a week starts (or January's year); for months their
/// name, or only the years when there are many; for years the year.
pub fn bar_label(bars: &[Bar], unit: Unit, i: usize) -> Option<String> {
    let bar = bars.get(i)?;
    let month_or_year = |d: Date| {
        if d.month() == 1 {
            d.year().to_string()
        } else {
            month_name(d.month())[..3].to_owned()
        }
    };
    match unit {
        Unit::Day => Some(bar.first.day().to_string()),
        Unit::Week => {
            // The week holding the 1st of a month, or the first week.
            let first_of = (0..7)
                .map(|n| add_days(bar.first, n))
                .find(|d| d.day() == 1 && *d <= bar.last);
            match first_of {
                Some(d) => Some(month_or_year(d)),
                None if i == 0 => Some(month_name(bar.first.month())[..3].to_owned()),
                None => None,
            }
        }
        Unit::Month if bars.len() > 24 => {
            (bar.first.month() == 1 || i == 0).then(|| bar.first.year().to_string())
        }
        Unit::Month => Some(month_or_year(bar.first)),
        Unit::Year => Some(bar.first.year().to_string()),
    }
}

/// The hour lines' spacing for bars up to `max_secs`: at most four lines.
pub fn hour_step(max_secs: i64) -> i64 {
    const HOURS: [i64; 15] = [1, 2, 3, 4, 6, 8, 10, 12, 20, 25, 50, 100, 200, 500, 1000];
    let hours = max_secs.max(0) as f64 / 3600.0;
    let step = HOURS
        .into_iter()
        .find(|&h| hours / h as f64 <= 4.0)
        .unwrap_or(1000);
    step * 3600
}

// ---- the heatmap (Decisions 7, 8) --------------------------------------------------------

/// The heatmap's year: the one the range ends in, up to today.
pub fn heat_year(period: &Period, today: Date) -> i16 {
    today.clamp(period.first, period.last).year()
}

impl Heatmap {
    fn load(
        db: &Db,
        cal: &Calendar,
        period: &Period,
        project: Option<ProjectId>,
        days: &[DayTotals],
        today: Date,
    ) -> Result<Heatmap> {
        let year = Period::year(date(heat_year(period, today), 1, 1));
        // Days still ahead have no time, so a range from 1 January up to
        // today already holds the whole year.
        let needed = year.last.min(today).max(year.first);
        let secs: Vec<i64> = if period.first <= year.first && needed <= period.last {
            year.dates()
                .map(|d| {
                    let i = days_between(period.first, d) as usize;
                    days.get(i).map_or(0, |t| t.total_secs)
                })
                .collect()
        } else {
            db.daily_totals(cal, &year, project)?
                .into_iter()
                .map(|(_, s)| s)
                .collect()
        };
        Ok(Heatmap::new(year.first, secs, cal.week_start()))
    }

    pub fn new(first: Date, secs: Vec<i64>, week_start: Weekday) -> Heatmap {
        let steps = steps(&secs);
        Heatmap {
            first,
            secs,
            week_start,
            steps,
        }
    }

    pub fn year(&self) -> i16 {
        self.first.year()
    }

    pub fn date(&self, i: usize) -> Date {
        add_days(self.first, i as i64)
    }

    pub fn index_of(&self, d: Date) -> Option<usize> {
        let i = days_between(self.first, d);
        (0..self.secs.len() as i64)
            .contains(&i)
            .then_some(i as usize)
    }

    /// The row a date goes in: 0 for the week's first day.
    fn row_of(&self, d: Date) -> usize {
        let offset = d.weekday().to_monday_zero_offset() - self.week_start.to_monday_zero_offset();
        offset.rem_euclid(7) as usize
    }

    /// Day `i`'s square: `(column, row)`.
    pub fn cell(&self, i: usize) -> (usize, usize) {
        let n = self.row_of(self.first) + i;
        (n / 7, n % 7)
    }

    pub fn columns(&self) -> usize {
        (self.row_of(self.first) + self.secs.len()).div_ceil(7)
    }

    /// The day whose square is at `(column, row)`, if one is.
    pub fn index_at(&self, col: usize, row: usize) -> Option<usize> {
        if row >= 7 {
            return None;
        }
        let i = (col * 7 + row).checked_sub(self.row_of(self.first))?;
        (i < self.secs.len()).then_some(i)
    }

    /// The weekday of row `row`.
    pub fn weekday(&self, row: usize) -> Weekday {
        self.week_start.wrapping_add(row as i64)
    }

    /// Each month's first day's column, for the labels above.
    pub fn month_columns(&self) -> Vec<(i8, usize)> {
        (1..=12)
            .filter_map(|m| {
                let d = Date::new(self.first.year(), m, 1).ok()?;
                Some((m, self.cell(self.index_of(d)?).0))
            })
            .collect()
    }

    /// 0 for a day without time, then 1–4 by the year's quartiles.
    pub fn shade(&self, secs: i64) -> u8 {
        if secs <= 0 {
            0
        } else {
            1 + self.steps.iter().filter(|&&s| secs >= s).count() as u8
        }
    }
}

/// The year's quartiles of the days with time: a quarter of those days in
/// each shade.
fn steps(secs: &[i64]) -> [i64; 3] {
    let mut v: Vec<i64> = secs.iter().copied().filter(|&s| s > 0).collect();
    if v.is_empty() {
        return [i64::MAX; 3];
    }
    v.sort_unstable();
    let n = v.len();
    [1, 2, 3].map(|k| v[(n * k / 4).min(n - 1)])
}

// ---- texts ---------------------------------------------------------------------------

/// The heading: `Wednesday, 25 November`, `23 – 29 Nov 2026`, `November
/// 2026`, `2026`, `1 Oct – 25 Nov 2026`.
pub fn heading(p: &Period, today: Date) -> String {
    match p.kind {
        PeriodKind::Day => long_date(p.first, today),
        PeriodKind::Week => week_text(p.first, p.last),
        PeriodKind::Month => format!("{} {}", month_name(p.first.month()), p.first.year()),
        PeriodKind::Year => p.first.year().to_string(),
        PeriodKind::Custom if p.first == p.last => show_date(p.first),
        PeriodKind::Custom => week_text(p.first, p.last),
    }
}

/// What the average divided by (Decision 12): `over 5 days so far`.
pub fn average_note(elapsed: usize, days: usize) -> String {
    let so_far = if elapsed < days { " so far" } else { "" };
    match elapsed {
        0 => "none of its days yet".to_owned(),
        1 => format!("over 1 day{so_far}"),
        n => format!("over {n} days{so_far}"),
    }
}

/// A share as a percentage (Decision 14): `36%`, `<1%`, `100%`.
pub fn percent(part: i64, whole: i64) -> String {
    if whole <= 0 || part <= 0 {
        return "0%".to_owned();
    }
    if part * 200 < whole {
        return "<1%".to_owned();
    }
    format!("{}%", (part * 100 + whole / 2) / whole)
}

// ---- small helpers -------------------------------------------------------------------

fn add_days(d: Date, n: i64) -> Date {
    d.checked_add(n.days()).unwrap_or(d)
}

fn days_between(a: Date, b: Date) -> i64 {
    b.duration_since(a).as_secs().div_euclid(86_400)
}

fn add_to(v: &mut Vec<(ProjectId, i64)>, p: ProjectId, secs: i64) {
    match v.iter_mut().find(|(id, _)| *id == p) {
        Some((_, s)) => *s += secs,
        None => v.push((p, secs)),
    }
}

/// Most time first, ties by ID, as `core` sorts.
fn sort_desc(v: &mut [(ProjectId, i64)]) {
    v.sort_unstable_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use cook_core::jiff::tz::TimeZone;
    use cook_core::{Entry, EntryInput, Settings};

    const CET: &str = "CET-1CEST,M3.5.0,M10.5.0/3";
    const H: i64 = 3600;

    /// A database in Central European time with the clock frozen at
    /// Wednesday 25 Nov 2026, 15:00 local (as in `data.rs`).
    fn db() -> Db {
        let mut db = Db::open_in_memory().unwrap();
        db.set_time_zone(TimeZone::posix(CET).unwrap());
        db.set_clock(Some(at("2026-11-25T15:00")));
        db
    }

    fn at(local: &str) -> Timestamp {
        local
            .parse::<cook_core::jiff::civil::DateTime>()
            .unwrap()
            .to_zoned(TimeZone::posix(CET).unwrap())
            .unwrap()
            .timestamp()
    }

    fn add(db: &mut Db, project: ProjectId, task: Option<TaskId>, from: &str, to: &str) -> Entry {
        db.add_entry(&EntryInput {
            project_id: project,
            task_id: task,
            start: at(from),
            end: Some(at(to)),
            note: String::new(),
        })
        .unwrap()
    }

    fn set(db: &mut Db, change: impl FnOnce(&mut Settings)) {
        let mut s = db.settings().unwrap();
        change(&mut s);
        db.save_settings(&s).unwrap();
    }

    fn load(db: &Db, period: Period, project: Option<ProjectId>) -> (Snapshot, StatsData) {
        let snap = Snapshot::load(db).unwrap();
        let data = StatsData::load(db, &snap, period, project, None).unwrap();
        (snap, data)
    }

    fn custom(a: Date, b: Date) -> Period {
        Period::custom(a, b)
    }

    #[test]
    fn switching_kind_keeps_your_place() {
        let db = db();
        let snap = Snapshot::load(&db).unwrap();
        let (cal, today) = (&snap.cal, snap.today);
        let week = snap.week;
        assert_eq!(
            (week.first, week.last),
            (date(2026, 11, 23), date(2026, 11, 29))
        );
        let month = with_kind(&week, PeriodKind::Month, cal, today);
        assert_eq!(month, Period::month(today));
        assert_eq!(
            with_kind(&month, PeriodKind::Year, cal, today),
            Period::year(today)
        );
        assert_eq!(
            with_kind(&week, PeriodKind::Day, cal, today),
            Period::day(today)
        );
        // Not holding today: the old range's last day.
        let y2024 = Period::year(date(2024, 6, 1));
        assert_eq!(
            with_kind(&y2024, PeriodKind::Month, cal, today),
            Period::month(date(2024, 12, 1))
        );
        let w = with_kind(&y2024, PeriodKind::Week, cal, today);
        assert_eq!((w.first, w.last), (date(2024, 12, 30), date(2025, 1, 5)));
        // Custom takes the range on screen.
        let c = with_kind(&week, PeriodKind::Custom, cal, today);
        assert_eq!(c.kind, PeriodKind::Custom);
        assert_eq!((c.first, c.last), (week.first, week.last));
    }

    #[test]
    fn t_goes_back_to_the_range_with_today() {
        let db = db();
        let snap = Snapshot::load(&db).unwrap();
        let (cal, today) = (&snap.cal, snap.today);
        assert_eq!(
            back_to_today(&Period::month(date(2025, 2, 3)), cal, today),
            Period::month(today)
        );
        assert_eq!(
            back_to_today(&Period::day(date(2020, 1, 1)), cal, today),
            Period::day(today)
        );
        assert_eq!(back_to_today(&snap.week.step(-5), cal, today), snap.week);
        // A Custom range keeps its length and ends today.
        let c = back_to_today(&custom(date(2025, 1, 1), date(2025, 1, 10)), cal, today);
        assert_eq!((c.first, c.last), (date(2026, 11, 16), today));
        assert_eq!(c.kind, PeriodKind::Custom);
    }

    #[test]
    fn the_state_moves_and_says_when_to_read_again() {
        let db = db();
        let snap = Snapshot::load(&db).unwrap();
        let mut s = StatsState::default();
        assert_eq!(s.current(), None);
        assert_eq!(s.period(&snap), snap.week);
        assert!(!s.take_changed());
        s.step(&snap, -1);
        assert_eq!(s.current(), Some(snap.week.step(-1)));
        assert!(s.take_changed() && !s.take_changed());
        s.back_to_today(&snap);
        assert_eq!(s.current(), Some(snap.week));
        s.switch(&snap, PeriodKind::Year);
        assert_eq!(s.current(), Some(Period::year(snap.today)));
        assert!(s.take_changed());
        // The same range again changes nothing.
        s.switch(&snap, PeriodKind::Year);
        assert!(!s.take_changed());
        // A new day moves a range holding the old today; not a Custom one.
        let mut s = StatsState::default();
        s.set(Period::day(date(2026, 11, 24)));
        s.new_day(date(2026, 11, 24), &snap);
        assert_eq!(s.current(), Some(Period::day(snap.today)));
        let c = custom(date(2026, 11, 20), date(2026, 11, 24));
        s.set(c);
        s.new_day(date(2026, 11, 24), &snap);
        assert_eq!(s.current(), Some(c));
    }

    #[test]
    fn a_week_is_fitted_again_when_the_week_start_changes() {
        let mut db = db();
        let monday = Snapshot::load(&db).unwrap();
        let this_week = monday.week;
        let last_week = monday.week.step(-1);
        set(&mut db, |s| s.week_start = Weekday::Sunday);
        let sunday = Snapshot::load(&db).unwrap();
        let fitted = refit(&this_week, &sunday.cal, sunday.today);
        assert_eq!(
            (fitted.first, fitted.last),
            (date(2026, 11, 22), date(2026, 11, 28))
        );
        let fitted = refit(&last_week, &sunday.cal, sunday.today);
        assert_eq!(
            (fitted.first, fitted.last),
            (date(2026, 11, 15), date(2026, 11, 21))
        );
        let month = Period::month(date(2026, 10, 1));
        assert_eq!(refit(&month, &sunday.cal, sunday.today), month);

        // Through the state, which also drops a project that's gone.
        let mut s = StatsState::default();
        s.set(this_week);
        let gone = {
            let mut db2 = self::db();
            db2.create_project("Elsewhere").unwrap().id
        };
        s.narrow(Some(gone));
        let (p, project) = s.fit(&sunday);
        assert_eq!(p.first, date(2026, 11, 22));
        assert_eq!(project, None);
    }

    #[test]
    fn typed_dates() {
        let today = date(2026, 11, 25);
        let p = |s: &str| parse_date(s, today);
        let nov1 = Some(date(2026, 11, 1));
        for text in [
            "2026-11-01",
            "2026-11-1",
            "1.11.2026",
            "01.11.2026",
            "1.11.26",
            "1.11.",
            "1.11",
            " 1 . 11 . 2026 ",
            "1 Nov 2026",
            "1 nov",
            "1 November",
            "Nov 1",
            "nov 1, 2026",
            "November 1 2026",
        ] {
            assert_eq!(p(text), nov1, "{text:?}");
        }
        assert_eq!(p("today"), Some(today));
        assert_eq!(p("29.2.2024"), Some(date(2024, 2, 29)));
        assert_eq!(p("3 Jan 2017"), Some(date(2017, 1, 3)));
        for bad in [
            "",
            "soon",
            "31.2.2026",
            "29.2.2026",
            "13.13.",
            "1.2.3.4",
            "0.1.2026",
            "2026-13-01",
            "26-11-01",
            "1 no",
            "1 Novx",
            "Nov",
            "1 2 Nov",
            "123 Nov",
            "1.11.202",
        ] {
            assert_eq!(p(bad), None, "{bad:?}");
        }
        // What's shown reads back.
        for d in [date(2026, 11, 1), date(2017, 1, 3), date(2024, 2, 29)] {
            assert_eq!(p(&show_date(d)), Some(d));
        }
        assert_eq!(show_date(date(2026, 11, 1)), "1 Nov 2026");
    }

    #[test]
    fn headings() {
        let today = date(2026, 11, 25);
        assert_eq!(
            heading(&Period::day(today), today),
            "Wednesday, 25 November"
        );
        assert_eq!(
            heading(&Period::day(date(2025, 1, 6)), today),
            "Monday, 6 January 2025"
        );
        let snap_week = Period {
            kind: PeriodKind::Week,
            first: date(2026, 11, 23),
            last: date(2026, 11, 29),
        };
        assert_eq!(heading(&snap_week, today), "23 \u{2013} 29 Nov 2026");
        assert_eq!(heading(&Period::month(today), today), "November 2026");
        assert_eq!(heading(&Period::year(today), today), "2026");
        assert_eq!(
            heading(&custom(date(2026, 10, 1), today), today),
            "1 Oct \u{2013} 25 Nov 2026"
        );
        assert_eq!(heading(&custom(today, today), today), "25 Nov 2026");
    }

    #[test]
    fn the_average_counts_days_up_to_today() {
        let mut db = db();
        let web = db.create_project("Webapp").unwrap().id;
        add(&mut db, web, None, "2026-11-17T09:00", "2026-11-17T16:00"); // last week, 7 h
        add(&mut db, web, None, "2026-11-23T09:00", "2026-11-23T11:00"); // Monday, 2 h
        add(&mut db, web, None, "2026-11-25T09:00", "2026-11-25T10:00"); // today, 1 h
        let snap = Snapshot::load(&db).unwrap();
        let g = Growth::default();

        // This week, on Wednesday: 3 h over Monday to Wednesday.
        let (_, this) = load(&db, snap.week, None);
        assert_eq!((this.total(&g), this.elapsed_days), (3 * H, 3));
        assert_eq!(this.average(&g), Some(H));
        assert_eq!(average_note(3, 7), "over 3 days so far");
        // Last week: all seven days, the empty ones too.
        let (_, last) = load(&db, snap.week.step(-1), None);
        assert_eq!(last.average(&g), Some(H));
        assert_eq!(average_note(last.elapsed_days, 7), "over 7 days");
        // Next week: none of its days yet.
        let (_, next) = load(&db, snap.week.step(1), None);
        assert_eq!(next.average(&g), None);
        assert_eq!(average_note(0, 7), "none of its days yet");
        // November: 10 h over 25 days, the empty ones counted.
        let (_, nov) = load(&db, Period::month(snap.today), None);
        assert_eq!((nov.total(&g), nov.elapsed_days), (10 * H, 25));
        assert_eq!(nov.average(&g), Some(10 * H / 25));
        assert_eq!(average_note(1, 1), "over 1 day");
        assert_eq!(average_note(1, 7), "over 1 day so far");
    }

    #[test]
    fn day_start_and_week_start_settings() {
        let mut db = db();
        set(&mut db, |s| {
            s.day_start_minutes = 4 * 60;
            s.week_start = Weekday::Sunday;
        });
        let web = db.create_project("Webapp").unwrap().id;
        // 01:00–02:00 on Wednesday counts toward Tuesday.
        add(&mut db, web, None, "2026-11-25T01:00", "2026-11-25T02:00");
        let snap = Snapshot::load(&db).unwrap();
        assert_eq!(snap.week.first, date(2026, 11, 22));
        let (_, week) = load(&db, snap.week, None);
        assert_eq!(week.unit, Some(Unit::Day));
        assert_eq!(week.bars.len(), 7);
        assert_eq!(week.bars[0].first.weekday(), Weekday::Sunday);
        let tuesday = week
            .bars
            .iter()
            .find(|b| b.first == date(2026, 11, 24))
            .unwrap();
        assert_eq!(tuesday.total_secs, H);
        let wednesday = week
            .bars
            .iter()
            .find(|b| b.first == date(2026, 11, 25))
            .unwrap();
        assert_eq!(wednesday.total_secs, 0);
        let heat = &week.heat;
        assert_eq!(heat.secs[heat.index_of(date(2026, 11, 24)).unwrap()], H);
        assert_eq!(heat.secs[heat.index_of(date(2026, 11, 25)).unwrap()], 0);
        // Sunday first: the heatmap's row 0 is a Sunday.
        assert_eq!(heat.cell(heat.index_of(date(2026, 11, 22)).unwrap()).1, 0);

        // A year's week bars start on Sundays, partial at both ends.
        let (_, year) = load(&db, Period::year(snap.today), None);
        assert_eq!(year.unit, Some(Unit::Week));
        assert_eq!(
            (year.bars[0].first, year.bars[0].last),
            (date(2026, 1, 1), date(2026, 1, 3))
        );
        assert_eq!(year.bars[1].first, date(2026, 1, 4));
        assert!(
            year.bars[1..]
                .iter()
                .all(|b| b.first.weekday() == Weekday::Sunday)
        );
        assert_eq!(year.bars.last().unwrap().last, date(2026, 12, 31));
    }

    #[test]
    fn a_running_timer_grows_the_numbers_between_reads() {
        let mut db = db();
        let web = db.create_project("Webapp").unwrap().id;
        let thesis = db.create_project("Thesis").unwrap().id;
        let fix = db.create_task(web, "Fix login", None).unwrap().id;
        let read = db.create_task(thesis, "Reading", None).unwrap().id;
        add(
            &mut db,
            thesis,
            Some(read),
            "2026-11-23T09:00",
            "2026-11-23T10:30",
        );
        db.set_clock(Some(at("2026-11-25T14:00")));
        db.start(web, Some(fix), "").unwrap();
        db.set_clock(Some(at("2026-11-25T15:00")));

        let (snap, data) = load(&db, Period::year(date(2026, 1, 1)), None);
        let now = data.loaded_at + 10.minutes();
        let g = data.growth(&snap, now);
        assert_eq!((g.list, g.shown, g.bar, g.square), (600, 600, 600, 600));
        // Webapp: 1 h when read, 1 h 10 m now, still behind Thesis' 1 h 30 m.
        assert_eq!(data.total(&g), H + 90 * 60 + 600);
        assert_eq!(
            data.average(&g),
            Some((H + 90 * 60 + 600) / data.elapsed_days as i64)
        );
        assert_eq!(
            data.project_rows(&g),
            vec![(thesis, 90 * 60), (web, H + 600)]
        );
        // Later, Webapp passes Thesis.
        let g2 = data.growth(&snap, data.loaded_at + 40.minutes());
        assert_eq!(data.project_rows(&g2)[0], (web, H + 2400));
        let today = data.heat.index_of(date(2026, 11, 25)).unwrap();
        assert_eq!(data.square(today, &g), H + 600);
        // A year's bars are weeks: this one also holds Monday's Thesis.
        let bars = data.bars_now(&g);
        let bar = bars
            .iter()
            .find(|b| b.contains(date(2026, 11, 25)))
            .unwrap();
        assert_eq!(bar.total_secs, 90 * 60 + H + 600);
        assert_eq!(bar.by_project, vec![(thesis, 90 * 60), (web, H + 600)]);
        let top = data.top_tasks(&g);
        let row = top.iter().find(|t| t.id == fix).unwrap();
        assert_eq!((row.title.as_str(), row.secs), ("Fix login", H + 600));
        assert_eq!(data.top_tasks(&g2)[0].id, fix);
        // No growth: the read's own bars.
        assert!(matches!(
            data.bars_now(&Growth::default()),
            Cow::Borrowed(_)
        ));

        // Last week: nothing grows.
        let (snap, last) = load(&db, snap.week.step(-1), None);
        let g = last.growth(&snap, last.loaded_at + 10.minutes());
        assert_eq!((g.list, g.shown, g.bar, g.square), (0, 0, 0, 600));
        assert_eq!(last.total(&g), last.total_secs);
        // …but today's square does: the heatmap shows this year.
        assert_eq!(last.heat.year(), 2026);

        // Narrowed to Thesis: only the list grows.
        let (snap, narrowed) = load(&db, snap.week, Some(thesis));
        let g = narrowed.growth(&snap, narrowed.loaded_at + 10.minutes());
        assert_eq!((g.list, g.shown, g.bar, g.square), (600, 0, 0, 0));
        assert_eq!(narrowed.total(&g), 90 * 60);
        assert_eq!(narrowed.list_total(&g), H + 90 * 60 + 600);

        // Narrowing a read made 5 minutes earlier: the list it reuses has
        // grown by those 5 minutes.
        let (snap, all) = load(&db, snap.week, None);
        db.set_clock(Some(at("2026-11-25T15:05")));
        let kept = StatsData::load(&db, &snap, snap.week, Some(thesis), Some(&all)).unwrap();
        let fresh = StatsData::load(&db, &snap, snap.week, Some(thesis), None).unwrap();
        assert_eq!(kept.projects, fresh.projects);
        assert_eq!(kept.projects, vec![(thesis, 90 * 60), (web, H + 300)]);
    }

    #[test]
    fn narrowing_shows_only_the_project_and_keeps_the_list() {
        let mut db = db();
        let web = db.create_project("Webapp").unwrap().id;
        let thesis = db.create_project("Thesis").unwrap().id;
        let fix = db.create_task(web, "Fix login", None).unwrap().id;
        let read = db.create_task(thesis, "Reading", None).unwrap().id;
        add(
            &mut db,
            web,
            Some(fix),
            "2026-11-23T09:00",
            "2026-11-23T12:00",
        );
        add(
            &mut db,
            thesis,
            Some(read),
            "2026-11-23T13:00",
            "2026-11-23T14:00",
        );
        add(
            &mut db,
            thesis,
            None,
            "2026-11-24T09:00",
            "2026-11-24T10:00",
        );
        db.archive_project(thesis).unwrap();
        let snap = Snapshot::load(&db).unwrap();
        let g = Growth::default();

        let (_, all) = load(&db, snap.week, None);
        assert_eq!(all.total(&g), 5 * H);
        // Archived projects count (SPEC.md 3).
        assert_eq!(all.projects, vec![(web, 3 * H), (thesis, 2 * H)]);
        assert_eq!(all.top_tasks(&g).len(), 2);

        let (_, only) = load(&db, snap.week, Some(thesis));
        assert_eq!(only.total(&g), 2 * H);
        assert_eq!(only.projects, all.projects);
        // Narrowing what's on screen reuses its list instead of reading it.
        let kept = StatsData::load(&db, &snap, snap.week, Some(thesis), Some(&all)).unwrap();
        assert_eq!(kept.projects, all.projects);
        assert_eq!(kept.total(&g), 2 * H);
        assert_eq!(only.list_total(&g), 5 * H);
        assert!(
            only.bars
                .iter()
                .all(|b| b.by_project.iter().all(|&(p, _)| p == thesis))
        );
        assert_eq!(only.bars[0].total_secs, H);
        let top = only.top_tasks(&g);
        assert_eq!(top.len(), 1);
        assert_eq!((top[0].title.as_str(), top[0].project), ("Reading", thesis));
        let monday = only.heat.index_of(date(2026, 11, 23)).unwrap();
        assert_eq!(only.heat.secs[monday], H);

        // The state toggles: a click narrows, the same click widens.
        let mut s = StatsState::default();
        s.toggle(web);
        assert_eq!(s.project, Some(web));
        s.toggle(thesis);
        assert_eq!(s.project, Some(thesis));
        s.toggle(thesis);
        assert_eq!(s.project, None);
    }

    #[test]
    fn the_bars_group_by_week_month_and_year_when_days_dont_fit() {
        assert_eq!(unit_for(1), None);
        assert_eq!(unit_for(2), Some(Unit::Day));
        assert_eq!(unit_for(62), Some(Unit::Day));
        assert_eq!(unit_for(63), Some(Unit::Week));
        assert_eq!(unit_for(366), Some(Unit::Week));
        assert_eq!(unit_for(742), Some(Unit::Week));
        assert_eq!(unit_for(743), Some(Unit::Month));
        assert_eq!(unit_for(4383), Some(Unit::Month));
        assert_eq!(unit_for(4384), Some(Unit::Year));

        let mut db = db();
        let web = db.create_project("Webapp").unwrap().id;
        let thesis = db.create_project("Thesis").unwrap().id;
        let mut t = at("2024-01-01T09:00");
        let mut n = 0;
        while t < at("2026-11-25T09:00") {
            let p = if n % 3 == 0 { thesis } else { web };
            db.add_entry(&EntryInput {
                project_id: p,
                task_id: None,
                start: t,
                end: Some(t + 2.hours()),
                note: String::new(),
            })
            .unwrap();
            t += 26.hours();
            n += 1;
        }
        let snap = Snapshot::load(&db).unwrap();
        let g = Growth::default();
        let sum = |d: &StatsData| d.bars.iter().map(|b| b.total_secs).sum::<i64>();

        // A Monday-week year: a partial week, 52 Monday weeks, 53 bars.
        let (_, year) = load(&db, Period::year(date(2026, 1, 1)), None);
        assert_eq!(year.bars.len(), 53);
        assert_eq!(year.bars[0].last, date(2026, 1, 4));
        assert_eq!(sum(&year), year.total(&g));
        // Each bar's projects stack in the range's order, most time first.
        let order: Vec<ProjectId> = year.projects.iter().map(|p| p.0).collect();
        assert_eq!(order, vec![web, thesis]);
        assert!(
            year.bars
                .iter()
                .all(|b| b.by_project.len() < 2 || b.by_project[0].0 == web)
        );

        // Three years by month.
        let (_, three) = load(&db, custom(date(2024, 1, 1), date(2026, 12, 31)), None);
        assert_eq!(three.unit, Some(Unit::Month));
        assert_eq!(three.bars.len(), 36);
        assert_eq!(sum(&three), three.total(&g));
        assert_eq!(bar_label(&three.bars, Unit::Month, 0), Some("2024".into()));
        assert_eq!(bar_label(&three.bars, Unit::Month, 1), None);
        // Thirteen years by year.
        let (_, long) = load(&db, custom(date(2014, 1, 1), date(2026, 12, 31)), None);
        assert_eq!(long.unit, Some(Unit::Year));
        assert_eq!(long.bars.len(), 13);
        assert_eq!(sum(&long), long.total(&g));
        assert_eq!(bar_label(&long.bars, Unit::Year, 12), Some("2026".into()));
        // A day has no bars.
        let (_, day) = load(&db, Period::day(snap.today), None);
        assert!(day.unit.is_none() && day.bars.is_empty());

        // Labels and titles.
        assert_eq!(bar_label(&year.bars, Unit::Week, 0), Some("2026".into()));
        assert_eq!(bar_label(&year.bars, Unit::Week, 1), None);
        // The week of Mon 26 Jan holds 1 February.
        let feb = year
            .bars
            .iter()
            .position(|b| b.first == date(2026, 1, 26))
            .unwrap();
        assert_eq!(bar_label(&year.bars, Unit::Week, feb), Some("Feb".into()));
        assert_eq!(
            bar_title(&year.bars[feb], Unit::Week, snap.today),
            "26 Jan \u{2013} 1 Feb 2026"
        );
        let (_, nov) = load(&db, Period::month(snap.today), None);
        assert_eq!(bar_label(&nov.bars, Unit::Day, 24), Some("25".into()));
        assert_eq!(
            bar_title(&nov.bars[24], Unit::Day, snap.today),
            "Wed 25 Nov"
        );
        assert_eq!(
            bar_title(&three.bars[10], Unit::Month, snap.today),
            "November 2024"
        );
        assert_eq!(
            bar_label(&three.bars[..12], Unit::Month, 1),
            Some("Feb".into())
        );
    }

    #[test]
    fn the_heatmap_lays_out_a_year_by_weeks() {
        // 2026 starts on a Thursday.
        let monday = Heatmap::new(date(2026, 1, 1), vec![0; 365], Weekday::Monday);
        assert_eq!(monday.cell(0), (0, 3));
        assert_eq!(monday.cell(364), (52, 3));
        assert_eq!(monday.columns(), 53);
        assert_eq!(monday.date(364), date(2026, 12, 31));
        assert_eq!(monday.index_of(date(2026, 12, 31)), Some(364));
        assert_eq!(monday.index_of(date(2027, 1, 1)), None);
        assert_eq!(monday.index_of(date(2025, 12, 31)), None);
        let months = monday.month_columns();
        assert_eq!(months.len(), 12);
        assert_eq!(months[0], (1, 0));
        // 1 February is day 31: (31 + 3) / 7.
        assert_eq!(months[1], (2, 4));
        let sunday = Heatmap::new(date(2026, 1, 1), vec![0; 365], Weekday::Sunday);
        assert_eq!(sunday.cell(0), (0, 4));
        assert_eq!(sunday.columns(), 53);
        // 2024 is a leap year starting on a Monday.
        let leap = Heatmap::new(date(2024, 1, 1), vec![0; 366], Weekday::Monday);
        assert_eq!(leap.cell(0), (0, 0));
        assert_eq!(leap.cell(365), (52, 1));
        assert_eq!(leap.columns(), 53);
        // 2012, a leap year, starts on a Sunday: Monday weeks need 54 columns.
        let wide = Heatmap::new(date(2012, 1, 1), vec![0; 366], Weekday::Monday);
        assert_eq!(wide.columns(), 54);
        // From a square back to its day, for the pointer.
        for h in [&monday, &sunday, &leap, &wide] {
            for i in [0, 1, 100, h.secs.len() - 1] {
                let (col, row) = h.cell(i);
                assert_eq!(h.index_at(col, row), Some(i));
            }
            assert_eq!(h.index_at(h.columns(), 0), None);
            assert_eq!(h.index_at(0, 7), None);
        }
        // Thursday's empty squares before 1 January.
        assert_eq!(monday.index_at(0, 2), None);
    }

    #[test]
    fn the_heatmap_shows_the_year_the_range_ends_in() {
        let today = date(2026, 11, 25);
        let year = |p: Period| heat_year(&p, today);
        assert_eq!(year(Period::month(today)), 2026);
        assert_eq!(year(Period::year(date(2024, 3, 1))), 2024);
        assert_eq!(year(custom(date(2025, 12, 20), date(2026, 1, 5))), 2026);
        assert_eq!(year(custom(date(2023, 12, 20), date(2024, 1, 5))), 2024);
        // Running into next year: up to today.
        assert_eq!(year(custom(date(2026, 11, 1), date(2027, 2, 1))), 2026);
        // Entirely ahead: its own year.
        assert_eq!(year(custom(date(2027, 3, 1), date(2027, 4, 1))), 2027);

        // Read from the range's own days when it holds the year, otherwise
        // on its own: the same numbers either way.
        let mut db = db();
        let web = db.create_project("Webapp").unwrap().id;
        add(&mut db, web, None, "2026-02-03T09:00", "2026-02-03T12:00");
        add(&mut db, web, None, "2026-11-24T23:00", "2026-11-25T01:00");
        let snap = Snapshot::load(&db).unwrap();
        let (_, from_year) = load(&db, Period::year(today), None);
        let (_, from_week) = load(&db, snap.week, None);
        let alone: Vec<i64> = db
            .daily_totals(&snap.cal, &Period::year(today), None)
            .unwrap()
            .into_iter()
            .map(|(_, s)| s)
            .collect();
        assert_eq!(from_year.heat.secs, alone);
        assert_eq!(from_week.heat.secs, alone);
        assert_eq!(from_year.heat.secs.len(), 365);
        let (_, all_time) = load(&db, custom(date(2017, 1, 1), today), None);
        assert_eq!(all_time.heat.secs, alone);
    }

    #[test]
    fn the_shades_are_the_years_quartiles() {
        let shades = |secs: Vec<i64>| {
            let h = Heatmap::new(date(2026, 1, 1), secs.clone(), Weekday::Monday);
            secs.iter().map(|&s| h.shade(s)).collect::<Vec<u8>>()
        };
        assert_eq!(
            shades(vec![0, 1, 2, 3, 4, 5, 6, 7, 8]),
            vec![0, 1, 1, 2, 2, 3, 3, 4, 4]
        );
        assert_eq!(shades(vec![0, 5]), vec![0, 4]);
        assert_eq!(shades(vec![5, 5, 5, 5]), vec![4, 4, 4, 4]);
        assert_eq!(shades(vec![1, 9]), vec![2, 4]);
        assert_eq!(shades(vec![0, 0]), vec![0, 0]);
        // A day without time before the read, grown since: the lightest.
        let empty = Heatmap::new(date(2026, 1, 1), vec![0; 3], Weekday::Monday);
        assert_eq!(empty.shade(60), 1);
    }

    #[test]
    fn top_tasks_are_the_ten_with_the_most_time() {
        let mut db = db();
        let web = db.create_project("Webapp").unwrap().id;
        let thesis = db.create_project("Thesis").unwrap().id;
        let mut ids = Vec::new();
        for i in 0..12 {
            let p = if i % 2 == 0 { web } else { thesis };
            let task = db.create_task(p, &format!("Task {i}"), None).unwrap().id;
            // Task 0 has the most time, task 11 the least.
            let minutes = 120 - i * 5;
            let start = at("2026-11-23T06:00") + (i as i64 * 2).hours();
            db.add_entry(&EntryInput {
                project_id: p,
                task_id: Some(task),
                start,
                end: Some(start + (minutes as i64).minutes()),
                note: String::new(),
            })
            .unwrap();
            ids.push(task);
        }
        add(&mut db, web, None, "2026-11-24T09:00", "2026-11-24T18:00");
        // Deleted: its time stays in the project, without the task.
        db.delete_task(ids[1]).unwrap();
        let snap = Snapshot::load(&db).unwrap();
        let (_, data) = load(&db, snap.week, None);
        let top = data.top_tasks(&Growth::default());
        assert_eq!(top.len(), TOP_TASKS);
        let titles: Vec<&str> = top.iter().map(|t| t.title.as_str()).collect();
        assert_eq!(
            titles,
            [
                "Task 0", "Task 2", "Task 3", "Task 4", "Task 5", "Task 6", "Task 7", "Task 8",
                "Task 9", "Task 10"
            ]
        );
        assert_eq!((top[0].project, top[0].secs), (web, 120 * 60));
        assert_eq!(top[1].project, web);
        assert_eq!(top[2].project, thesis);
    }

    #[test]
    fn percentages_and_hour_lines() {
        assert_eq!(percent(36, 100), "36%");
        assert_eq!(percent(1, 1), "100%");
        assert_eq!(percent(995, 1000), "100%");
        assert_eq!(percent(4, 1000), "<1%");
        assert_eq!(percent(5, 1000), "1%");
        assert_eq!(percent(0, 1000), "0%");
        assert_eq!(percent(5, 0), "0%");
        assert_eq!(hour_step(0), H);
        assert_eq!(hour_step(4 * H), H);
        assert_eq!(hour_step(4 * H + 1), 2 * H);
        assert_eq!(hour_step(9 * H), 3 * H);
        assert_eq!(hour_step(40 * H), 10 * H);
        assert_eq!(hour_step(170 * H), 50 * H);
    }
}
