//! What the main window shows, read from `core`, and what it writes back:
//! everything here is plain data and rules, without egui, so it's tested
//! on an in-memory database.
//!
//! The window keeps a read copy of what's on screen and redraws from it; it
//! re-reads after each of its own writes and when the background process
//! says "changed" (SPEC.md 7.1). Totals that include the running timer are
//! read once and grown with the clock between reads, so the per-second
//! repaint never touches the database.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use cook_core::jiff::civil::{Date, Weekday};
use cook_core::jiff::{Timestamp, tz::TimeZone};
use cook_core::{
    Calendar, Db, DeleteSummary, Entry, EntryId, EntryInput, Error, Period, Project, ProjectId,
    Result, Settings, Task, TaskId, format_hm,
};

use super::history::{History, Outcome, Step};
use crate::{background::HOTKEY_UNAVAILABLE, idle::Question, timer};

/// How many Log entries are read at a time (SPEC.md 6: the biggest
/// project's whole log at once takes 13–26 ms; 200 take 0.4 ms).
pub const LOG_PAGE: usize = 200;

// ---- the sidebar and everything shared -----------------------------------

/// The running timer, as the sidebar shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Running {
    pub entry: EntryId,
    pub project: ProjectId,
    pub task: Option<TaskId>,
    pub task_title: Option<String>,
    pub start: Timestamp,
    pub note: String,
    /// Set while an idle question waits for this entry: the timer then
    /// shows "idle since 14:05" instead of the elapsed time (SPEC.md 4.3).
    pub idle_since: Option<Timestamp>,
}

/// The sidebar's data, plus what every screen needs: settings, the calendar
/// and the projects.
pub struct Snapshot {
    pub settings: Settings,
    pub cal: Calendar,
    pub today: Date,
    pub week: Period,
    /// When this was read. Totals that include the running timer are up to
    /// this moment; [`Snapshot::week_secs`] adds the time since.
    pub loaded_at: Timestamp,
    /// All projects, archived ones too, in sidebar order.
    pub projects: Vec<Project>,
    week_secs: HashMap<ProjectId, i64>,
    pub running: Option<Running>,
    /// What Resume restarts while nothing runs, if its project is active.
    pub resume: Option<Entry>,
    /// The hotkey text when another program owns it (step 2's
    /// `app_state.hotkey_unavailable`).
    pub hotkey_unavailable: Option<String>,
}

impl Snapshot {
    pub fn load(db: &Db) -> Result<Snapshot> {
        let settings = db.settings()?;
        let cal = Calendar::new(
            db.time_zone().clone(),
            settings.day_start_minutes,
            settings.week_start,
        );
        let now = db.now();
        let today = cal.today(now);
        let week = cal.week(today);
        let projects = db.projects()?;
        let stats = db.stats(&cal, &week, None)?;
        let question = Question::load(db).ok().flatten();
        let running = db.running()?.map(|e| Running {
            idle_since: question
                .as_ref()
                .filter(|q| q.entry == e.id)
                .map(|q| q.from),
            entry: e.id,
            project: e.project_id,
            task: e.task_id,
            task_title: e.task_title,
            start: e.start,
            note: e.note,
        });
        let resume = match &running {
            Some(_) => None,
            None => db.last_entry()?.filter(|e| {
                projects
                    .iter()
                    .any(|p| p.id == e.project_id && !p.is_archived())
            }),
        };
        let hotkey_unavailable = db.state(HOTKEY_UNAVAILABLE)?.filter(|h| !h.is_empty());
        Ok(Snapshot {
            settings,
            cal,
            today,
            week,
            loaded_at: now,
            projects,
            week_secs: stats.by_project.into_iter().collect(),
            running,
            resume,
            hotkey_unavailable,
        })
    }

    pub fn tz(&self) -> &TimeZone {
        self.cal.time_zone()
    }

    pub fn project(&self, id: ProjectId) -> Option<&Project> {
        self.projects.iter().find(|p| p.id == id)
    }

    /// The sidebar list, in the order the user set.
    pub fn active(&self) -> impl Iterator<Item = &Project> {
        self.projects.iter().filter(|p| !p.is_archived())
    }

    pub fn archived(&self) -> impl Iterator<Item = &Project> {
        self.projects.iter().filter(|p| p.is_archived())
    }

    /// A project's time this week, with the running timer up to `now`.
    pub fn week_secs(&self, project: ProjectId, now: Timestamp) -> i64 {
        let base = self.week_secs.get(&project).copied().unwrap_or(0);
        match &self.running {
            Some(r) if r.project == project => {
                base + grown(self.loaded_at, now, self.cal.period_range(&self.week))
            }
            _ => base,
        }
    }

    /// Whether the day changed since this was read (the week totals and
    /// "today" are then out of date).
    pub fn is_stale(&self, now: Timestamp) -> bool {
        self.cal.today(now) != self.today
    }
}

/// Seconds a running timer added inside `range` between `loaded_at` and
/// `now`: what a total read at `loaded_at` has grown by.
pub fn grown(loaded_at: Timestamp, now: Timestamp, range: (Timestamp, Timestamp)) -> i64 {
    let from = loaded_at.max(range.0).as_second();
    let to = now.min(range.1).as_second();
    (to - from).max(0)
}

// ---- the Day view (SPEC.md 4.5) -------------------------------------------

pub struct DayData {
    pub date: Date,
    /// `[start, end)` of the logical day.
    pub range: (Timestamp, Timestamp),
    /// Entries that share time with the day, oldest first, whole.
    pub entries: Vec<Entry>,
    /// Tasks marked done during the day.
    pub finished: Vec<Task>,
}

/// The part of an entry inside a day, in Unix seconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Part {
    pub start: i64,
    pub end: i64,
    /// The entry started on an earlier day, or goes on past this one.
    pub cut_before: bool,
    pub cut_after: bool,
}

impl Part {
    pub fn secs(&self) -> i64 {
        (self.end - self.start).max(0)
    }
}

/// The Day view's totals.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DayTotals {
    pub total_secs: i64,
    /// Most time first.
    pub by_project: Vec<(ProjectId, i64)>,
}

impl DayData {
    pub fn load(db: &Db, cal: &Calendar, date: Date) -> Result<DayData> {
        let range = cal.day_range(date);
        Ok(DayData {
            date,
            range,
            entries: db.entries_between(range.0, range.1)?,
            finished: db.tasks_done_between(range.0, range.1)?,
        })
    }

    /// The part of `entry` inside this day, with a running entry ending
    /// `now`. Entries are stored whole and split only for display
    /// (SPEC.md 3, Days and weeks).
    pub fn part(&self, entry: &Entry, now: Timestamp) -> Part {
        let (day_start, day_end) = (self.range.0.as_second(), self.range.1.as_second());
        let start = entry.start.as_second();
        let end = entry.end.unwrap_or(now).as_second().max(start);
        Part {
            start: start.max(day_start),
            end: end.min(day_end),
            cut_before: start < day_start,
            cut_after: end > day_end,
        }
    }

    pub fn totals(&self, now: Timestamp) -> DayTotals {
        let mut by_project: Vec<(ProjectId, i64)> = Vec::new();
        let mut total = 0;
        for e in &self.entries {
            let secs = self.part(e, now).secs();
            total += secs;
            match by_project.iter_mut().find(|(p, _)| *p == e.project_id) {
                Some((_, t)) => *t += secs,
                None => by_project.push((e.project_id, secs)),
            }
        }
        by_project.retain(|&(_, s)| s > 0);
        by_project.sort_by(|a, b| b.1.cmp(&a.1));
        DayTotals {
            total_secs: total,
            by_project,
        }
    }
}

// ---- the project page (SPEC.md 4.7) -----------------------------------------

/// The header totals and the Tasks tab. Notes and the Log are read
/// separately: the notes may have unsaved typing, and the Log loads in pages.
pub struct ProjectData {
    pub id: ProjectId,
    pub week_secs: i64,
    pub all_secs: i64,
    pub loaded_at: Timestamp,
    /// Open tasks in checklist order, then done ones, most recently done
    /// first.
    pub tasks: Vec<Task>,
}

impl ProjectData {
    pub fn load(db: &Db, snap: &Snapshot, id: ProjectId) -> Result<ProjectData> {
        let week = snap.cal.period_range(&snap.week);
        Ok(ProjectData {
            id,
            week_secs: db.project_total(id, Some(week))?,
            all_secs: db.project_total(id, None)?,
            loaded_at: db.now(),
            tasks: db.tasks(id)?,
        })
    }

    pub fn open_tasks(&self) -> impl Iterator<Item = &Task> {
        self.tasks.iter().filter(|t| !t.is_done())
    }

    pub fn done_tasks(&self) -> impl Iterator<Item = &Task> {
        self.tasks.iter().filter(|t| t.is_done())
    }

    /// `(week, all time)` with the running timer up to `now`, if it runs
    /// on this project.
    pub fn totals(&self, snap: &Snapshot, now: Timestamp) -> (i64, i64) {
        match &snap.running {
            Some(r) if r.project == self.id => {
                let week = snap.cal.period_range(&snap.week);
                let all = (Timestamp::MIN, Timestamp::MAX);
                (
                    self.week_secs + grown(self.loaded_at, now, week),
                    self.all_secs + grown(self.loaded_at, now, all),
                )
            }
            _ => (self.week_secs, self.all_secs),
        }
    }

    /// A task's time spent, with the running timer up to `now`.
    pub fn spent(&self, task: &Task, snap: &Snapshot, now: Timestamp) -> i64 {
        match &snap.running {
            Some(r) if r.task == Some(task.id) => {
                task.spent_secs + grown(self.loaded_at, now, (Timestamp::MIN, Timestamp::MAX))
            }
            _ => task.spent_secs,
        }
    }
}

/// `2h 10m / 3h` (SPEC.md 3, Tasks), `2h 10m` without an estimate, and
/// nothing for a task without time or estimate.
pub fn spent_text(spent_secs: i64, estimate_secs: Option<i64>) -> String {
    match estimate_secs {
        Some(estimate) => format!("{} / {}", format_hm(spent_secs), format_hm(estimate)),
        None if spent_secs >= 60 => format_hm(spent_secs),
        None => String::new(),
    }
}

/// The delete confirmation (SPEC.md 3): "This permanently deletes 47
/// entries (31h) and 12 tasks."
pub fn delete_text(s: &DeleteSummary) -> String {
    let plural = |n: u64, one: &str, many: &str| {
        if n == 1 {
            format!("1 {one}")
        } else {
            format!("{n} {many}")
        }
    };
    let entries = (s.entries > 0).then(|| {
        format!(
            "{} ({})",
            plural(s.entries, "entry", "entries"),
            format_hm(s.secs)
        )
    });
    let tasks = (s.tasks > 0).then(|| plural(s.tasks, "task", "tasks"));
    match (entries, tasks) {
        (Some(e), Some(t)) => format!("This permanently deletes {e} and {t}."),
        (Some(one), None) | (None, Some(one)) => format!("This permanently deletes {one}."),
        (None, None) => "It has no entries or tasks.".to_owned(),
    }
}

// ---- the Log tab (SPEC.md 3, Notes) -----------------------------------------

/// A project's entries, newest first, read a page at a time.
pub struct LogData {
    pub project: ProjectId,
    pub entries: Vec<Entry>,
    /// Older entries exist beyond the ones read.
    pub more: bool,
    pub rows: Vec<LogRow>,
}

/// One line of the Log: a day heading or an entry. All lines are the same
/// height, so only the visible ones are laid out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogRow {
    Day { date: Date, secs: i64 },
    Entry(usize),
}

impl LogData {
    /// The newest entries: at least one page, or as many as `keep` (to keep
    /// what was scrolled to after a re-read).
    pub fn load(db: &Db, cal: &Calendar, project: ProjectId, keep: usize) -> Result<LogData> {
        let limit = keep.max(LOG_PAGE);
        let entries = db.project_entries(project, None, limit)?;
        let mut log = LogData {
            project,
            more: entries.len() == limit,
            entries,
            rows: Vec::new(),
        };
        log.rows = log_rows(&log.entries, cal, db.now());
        Ok(log)
    }

    /// Reads the next page of older entries.
    pub fn load_more(&mut self, db: &Db, cal: &Calendar) -> Result<()> {
        let before = self.entries.last().map(|e| e.start);
        let page = db.project_entries(self.project, before, LOG_PAGE)?;
        self.more = page.len() == LOG_PAGE;
        self.entries.extend(page);
        self.rows = log_rows(&self.entries, cal, db.now());
        Ok(())
    }
}

/// Groups entries (newest first) under the day each one started on. A
/// day's total is the time of the entries listed under it.
pub fn log_rows(entries: &[Entry], cal: &Calendar, now: Timestamp) -> Vec<LogRow> {
    let mut rows = Vec::with_capacity(entries.len() + entries.len() / 3 + 1);
    let mut heading: Option<usize> = None;
    for (i, e) in entries.iter().enumerate() {
        let date = cal.date_of(e.start);
        let secs = e.duration_secs(now);
        match heading.map(|h| &mut rows[h]) {
            Some(LogRow::Day { date: d, secs: s }) if *d == date => *s += secs,
            _ => {
                heading = Some(rows.len());
                rows.push(LogRow::Day { date, secs });
            }
        }
        rows.push(LogRow::Entry(i));
    }
    rows
}

// ---- writes ---------------------------------------------------------------------

/// Everything the main window writes. The screens push these; the window
/// applies them after drawing, then re-reads and tells the background
/// process "changed".
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Start {
        project: ProjectId,
        task: Option<TaskId>,
    },
    Stop,
    Resume,
    SetNote(EntryId, String),
    CreateProject(String),
    RenameProject(ProjectId, String),
    SetColor(ProjectId, u8),
    /// The new order of the active projects.
    ReorderProjects(Vec<ProjectId>),
    Archive(ProjectId),
    Unarchive(ProjectId),
    DeleteProject(ProjectId),
    SaveNotes(ProjectId, String),
    CreateTask {
        project: ProjectId,
        title: String,
        estimate: Option<i64>,
    },
    RenameTask(TaskId, String),
    SetEstimate(TaskId, Option<i64>),
    SetDone(TaskId, bool),
    /// The new order of a project's open tasks.
    ReorderTasks(Vec<TaskId>),
    DeleteTask(TaskId),
    /// All settings, with the one the Settings screen changed (SPEC.md 4.9).
    SaveSettings(Settings),
    /// Entry edits (SPEC.md 4.6): each one is a step in the undo history.
    AddEntry(EntryInput),
    UpdateEntry(EntryId, EntryInput),
    DeleteEntry(EntryId),
    Undo,
    Redo,
}

/// What an applied action leaves for the window to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Applied {
    Done,
    /// Open the new project's page.
    Created(ProjectId),
    /// Stopping (or starting another timer) threw away an entry under a
    /// minute (SPEC.md 3): worth saying, since it vanishes.
    Discarded,
    /// An entry was added, changed, deleted, or put back by undo or redo:
    /// select it if it's `alive`. `at` is its start, to show where it is.
    Entry {
        id: EntryId,
        at: cook_core::jiff::Timestamp,
        alive: bool,
    },
    /// Nothing was written: nothing to undo or redo.
    Nothing,
    /// Nothing was written: an undo or redo was refused, for this reason.
    Refused(String),
}

impl Applied {
    pub fn wrote(&self) -> bool {
        !matches!(self, Applied::Nothing | Applied::Refused(_))
    }
}

/// Applies `action` through `core`. Entry edits are recorded in `history`.
pub fn apply(db: &mut Db, history: &mut History, action: &Action) -> Result<Applied> {
    let discarded = |stopped: Option<&cook_core::Stopped>| {
        if stopped.is_some_and(|s| s.discarded) {
            Applied::Discarded
        } else {
            Applied::Done
        }
    };
    match action {
        Action::Start { project, task } => {
            let started = db.start(*project, *task, "")?;
            Ok(discarded(started.stopped.as_ref()))
        }
        Action::Stop => Ok(discarded(db.stop()?.as_ref())),
        Action::Resume => match timer::resume(db)? {
            Some(started) => Ok(discarded(started.stopped.as_ref())),
            None => Err(Error::NotFound),
        },
        Action::SetNote(entry, note) => db.set_note(*entry, note).map(|()| Applied::Done),
        Action::CreateProject(name) => db.create_project(name).map(|p| Applied::Created(p.id)),
        Action::RenameProject(id, name) => db.rename_project(*id, name).map(|()| Applied::Done),
        Action::SetColor(id, color) => db.set_project_color(*id, *color).map(|()| Applied::Done),
        Action::ReorderProjects(active) => {
            // Archived projects go after the active ones, so every project
            // keeps a position of its own.
            let mut ids = active.clone();
            ids.extend(
                db.projects()?
                    .into_iter()
                    .filter(|p| !active.contains(&p.id))
                    .map(|p| p.id),
            );
            db.reorder_projects(&ids).map(|()| Applied::Done)
        }
        Action::Archive(id) => Ok(discarded(db.archive_project(*id)?.as_ref())),
        Action::Unarchive(id) => db.unarchive_project(*id).map(|()| Applied::Done),
        Action::DeleteProject(id) => db.delete_project(*id).map(|()| Applied::Done),
        Action::SaveNotes(id, notes) => db.set_project_notes(*id, notes).map(|()| Applied::Done),
        Action::CreateTask {
            project,
            title,
            estimate,
        } => db
            .create_task(*project, title, *estimate)
            .map(|_| Applied::Done),
        Action::RenameTask(id, title) => db.rename_task(*id, title).map(|()| Applied::Done),
        Action::SetEstimate(id, secs) => db.set_task_estimate(*id, *secs).map(|()| Applied::Done),
        Action::SetDone(id, done) => db.set_task_done(*id, *done).map(|()| Applied::Done),
        Action::ReorderTasks(open) => {
            // Done tasks are listed by when they were finished, but keep
            // positions after the open ones in case they're reopened.
            let mut ids = open.clone();
            let project = db.task(*open.first().ok_or(Error::NotFound)?)?.project_id;
            ids.extend(
                db.tasks(project)?
                    .into_iter()
                    .filter(|t| !open.contains(&t.id))
                    .map(|t| t.id),
            );
            db.reorder_tasks(&ids).map(|()| Applied::Done)
        }
        Action::DeleteTask(id) => db.delete_task(*id).map(|()| Applied::Done),
        Action::SaveSettings(settings) => db.save_settings(settings).map(|()| Applied::Done),
        Action::AddEntry(input) => {
            let e = db.add_entry(input)?;
            let applied = entry_applied(&e, true);
            history.record(Step::Added(e));
            Ok(applied)
        }
        Action::UpdateEntry(id, input) => {
            let before = db.entry(*id)?;
            let after = db.update_entry(*id, input)?;
            let applied = entry_applied(&after, true);
            history.record(Step::Changed { before, after });
            Ok(applied)
        }
        Action::DeleteEntry(id) => {
            let e = db.entry(*id)?;
            db.delete_entry(*id)?;
            let applied = entry_applied(&e, false);
            history.record(Step::Deleted(e));
            Ok(applied)
        }
        Action::Undo => Ok(from_history(history.undo(db))),
        Action::Redo => Ok(from_history(history.redo(db))),
    }
}

fn entry_applied(e: &Entry, alive: bool) -> Applied {
    Applied::Entry {
        id: e.id,
        at: e.start,
        alive,
    }
}

fn from_history(outcome: Outcome) -> Applied {
    match outcome {
        Outcome::Nothing => Applied::Nothing,
        Outcome::Done { entry, at, alive } => Applied::Entry {
            id: entry,
            at,
            alive,
        },
        Outcome::Refused(why) => Applied::Refused(why),
    }
}

// ---- typing that saves itself ----------------------------------------------------

/// How long after the last keystroke typed text is saved (SPEC.md 3, Notes).
pub const SAVE_DELAY: Duration = Duration::from_millis(1000);

/// Text being typed that saves itself [`SAVE_DELAY`] after the user stops,
/// and when the window closes or moves on: a project's notes, or the
/// running timer's note. There's no save button.
pub struct Draft<K> {
    pub key: K,
    pub text: String,
    saved: String,
    edited_at: Option<Instant>,
}

impl<K: Copy> Draft<K> {
    pub fn new(key: K, text: String) -> Self {
        Draft {
            key,
            saved: text.clone(),
            text,
            edited_at: None,
        }
    }

    /// Call when the text field changed.
    pub fn edited(&mut self, now: Instant) {
        self.edited_at = Some(now);
    }

    pub fn is_dirty(&self) -> bool {
        self.text != self.saved
    }

    /// How long until the text is due for saving, if it has unsaved typing:
    /// for scheduling the repaint that saves it.
    pub fn wait(&self, now: Instant) -> Option<Duration> {
        if !self.is_dirty() {
            return None;
        }
        let since = self
            .edited_at
            .map_or(SAVE_DELAY, |t| now.saturating_duration_since(t));
        Some(SAVE_DELAY.saturating_sub(since))
    }

    /// The text to save, once the user has paused long enough. It then
    /// counts as saved.
    pub fn due(&mut self, now: Instant) -> Option<(K, String)> {
        if self.wait(now)? > Duration::ZERO {
            return None;
        }
        self.flush()
    }

    /// The text to save right now, if it has unsaved typing: the window is
    /// closing, or another page opens.
    pub fn flush(&mut self) -> Option<(K, String)> {
        if !self.is_dirty() {
            return None;
        }
        self.saved = self.text.clone();
        self.edited_at = None;
        Some((self.key, self.text.clone()))
    }

    /// What's stored now, after a re-read. Unsaved typing wins over it.
    pub fn reload(&mut self, stored: String) {
        if !self.is_dirty() {
            self.text = stored.clone();
        }
        self.saved = stored;
    }
}

/// Keeps the running timer's note draft (the sidebar's or the switcher's)
/// on the running entry after a re-read: the stored note comes in unless
/// there's unsaved typing. If the timer changed meanwhile, the draft moves
/// to the new entry, and typing left unsaved on the old one is handed back,
/// to be saved to that entry.
pub fn follow_running(
    draft: &mut Option<Draft<EntryId>>,
    running: Option<(EntryId, String)>,
) -> Option<(EntryId, String)> {
    match (running, draft.as_mut()) {
        (Some((entry, note)), Some(d)) if d.key == entry => {
            d.reload(note);
            None
        }
        (running, _) => {
            let unsaved = draft.as_mut().and_then(Draft::flush);
            *draft = running.map(|(entry, note)| Draft::new(entry, note));
            unsaved
        }
    }
}

// ---- small helpers ---------------------------------------------------------------

/// Moves `items[from]` so it lands where the insertion line was:
/// `insert_at` counts positions in the list as it was (0 = before the
/// first item, `len` = after the last). `false` if nothing moved.
pub fn move_item<T>(items: &mut Vec<T>, from: usize, insert_at: usize) -> bool {
    if from >= items.len() || insert_at > items.len() {
        return false;
    }
    let to = if insert_at > from {
        insert_at - 1
    } else {
        insert_at
    };
    if to == from {
        return false;
    }
    let item = items.remove(from);
    items.insert(to, item);
    true
}

/// Where a dragged row would be dropped: the number of rows whose middle is
/// above the pointer.
pub fn insertion_index(row_middles: &[f32], pointer_y: f32) -> usize {
    row_middles.iter().filter(|&&m| m < pointer_y).count()
}

/// The running timer's clock: `01:23:45` (SPEC.md 4.4).
pub fn elapsed(secs: i64) -> String {
    let s = secs.max(0);
    format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

const WEEKDAYS: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

pub fn weekday_name(w: Weekday) -> &'static str {
    WEEKDAYS[w.to_monday_zero_offset() as usize]
}

/// `November` for 11.
pub fn month_name(month: i8) -> &'static str {
    MONTHS[(month.clamp(1, 12) - 1) as usize]
}

/// `Wednesday, 25 November`, with the year when it isn't this year's.
pub fn long_date(date: Date, today: Date) -> String {
    let base = format!(
        "{}, {} {}",
        weekday_name(date.weekday()),
        date.day(),
        MONTHS[date.month() as usize - 1]
    );
    if date.year() == today.year() {
        base
    } else {
        format!("{base} {}", date.year())
    }
}

/// `Wed 25 Nov`, with the year when it isn't this year's.
pub fn short_date(date: Date, today: Date) -> String {
    let base = format!(
        "{} {} {}",
        &weekday_name(date.weekday())[..3],
        date.day(),
        &MONTHS[date.month() as usize - 1][..3]
    );
    if date.year() == today.year() {
        base
    } else {
        format!("{base} {}", date.year())
    }
}

/// `Mon 23`, a Week view column's heading.
pub fn column_date(date: Date) -> String {
    format!("{} {}", &weekday_name(date.weekday())[..3], date.day())
}

/// The Week view's heading: `23 – 29 Nov 2026`, `30 Nov – 6 Dec 2026`, or
/// `28 Dec 2026 – 3 Jan 2027`.
pub fn week_text(first: Date, last: Date) -> String {
    let month = |d: Date| &MONTHS[d.month() as usize - 1][..3];
    if first.year() != last.year() {
        format!(
            "{} {} {} \u{2013} {} {} {}",
            first.day(),
            month(first),
            first.year(),
            last.day(),
            month(last),
            last.year()
        )
    } else if first.month() != last.month() {
        format!(
            "{} {} \u{2013} {} {} {}",
            first.day(),
            month(first),
            last.day(),
            month(last),
            last.year()
        )
    } else {
        format!(
            "{} \u{2013} {} {} {}",
            first.day(),
            last.day(),
            month(last),
            last.year()
        )
    }
}

/// Where the main window was, kept in `app_state` (SPEC.md 4.4 and 7.3),
/// in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub maximized: bool,
}

pub const PLACEMENT_KEY: &str = "main_window";

impl Placement {
    pub fn encode(&self) -> String {
        format!(
            "{} {} {} {} {}",
            self.x.round(),
            self.y.round(),
            self.width.round(),
            self.height.round(),
            u8::from(self.maximized)
        )
    }

    pub fn decode(text: &str) -> Option<Placement> {
        let mut parts = text.split(' ').map(str::parse::<f32>);
        let mut next = || parts.next()?.ok().filter(|v| v.is_finite());
        let p = Placement {
            x: next()?,
            y: next()?,
            width: next()?,
            height: next()?,
            maximized: next()? != 0.0,
        };
        (p.width >= 200.0 && p.height >= 150.0).then_some(p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cook_core::jiff::{ToSpan, civil::date};

    /// A database in Central European time with the clock frozen at
    /// Wednesday 25 Nov 2026, 15:00 local.
    fn db() -> Db {
        let mut db = Db::open_in_memory().unwrap();
        db.set_time_zone(TimeZone::posix("CET-1CEST,M3.5.0,M10.5.0/3").unwrap());
        db.set_clock(Some(at("2026-11-25T15:00")));
        db
    }

    fn at(local: &str) -> Timestamp {
        let tz = TimeZone::posix("CET-1CEST,M3.5.0,M10.5.0/3").unwrap();
        local
            .parse::<cook_core::jiff::civil::DateTime>()
            .unwrap()
            .to_zoned(tz)
            .unwrap()
            .timestamp()
    }

    fn add(db: &mut Db, project: ProjectId, task: Option<TaskId>, from: &str, to: &str) -> Entry {
        db.add_entry(&cook_core::EntryInput {
            project_id: project,
            task_id: task,
            start: at(from),
            end: Some(at(to)),
            note: String::new(),
        })
        .unwrap()
    }

    #[test]
    fn the_sidebar_totals_grow_with_the_running_timer() {
        let mut db = db();
        let web = db.create_project("Webapp").unwrap();
        let thesis = db.create_project("Thesis").unwrap();
        // Last week, this week, and one across Sunday night into Monday.
        add(
            &mut db,
            web.id,
            None,
            "2026-11-20T09:00",
            "2026-11-20T10:00",
        );
        add(
            &mut db,
            web.id,
            None,
            "2026-11-22T23:00",
            "2026-11-23T01:00",
        );
        add(
            &mut db,
            thesis.id,
            None,
            "2026-11-24T09:00",
            "2026-11-24T09:30",
        );
        db.start(web.id, None, "").unwrap();

        let snap = Snapshot::load(&db).unwrap();
        assert_eq!(snap.today, date(2026, 11, 25));
        assert_eq!(snap.week.first, date(2026, 11, 23));
        assert_eq!(snap.week_secs(web.id, snap.loaded_at), 3600);
        assert_eq!(snap.week_secs(thesis.id, snap.loaded_at), 1800);
        let later = snap.loaded_at + 90.seconds();
        assert_eq!(snap.week_secs(web.id, later), 3600 + 90);
        assert_eq!(snap.week_secs(thesis.id, later), 1800);
        assert!(snap.resume.is_none());
        assert!(!snap.is_stale(later));
        assert!(snap.is_stale(at("2026-11-26T00:00")));
    }

    #[test]
    fn the_timer_shows_idle_since_while_a_question_waits_for_it() {
        let mut db = db();
        let web = db.create_project("Webapp").unwrap();
        let earlier = add(
            &mut db,
            web.id,
            None,
            "2026-11-25T09:00",
            "2026-11-25T10:00",
        );
        let started = db.start(web.id, None, "").unwrap().entry;
        assert_eq!(
            Snapshot::load(&db).unwrap().running.unwrap().idle_since,
            None
        );

        let from = at("2026-11-25T14:05");
        let q = Question {
            entry: started.id,
            kind: crate::idle::Kind::Idle,
            from,
            back: None,
        };
        q.save(&mut db).unwrap();
        let running = Snapshot::load(&db).unwrap().running.unwrap();
        assert_eq!(running.idle_since, Some(from));
        assert_eq!(
            crate::idle::idle_since(from, db.time_zone(), true),
            "idle since 14:05"
        );

        // A question about another entry doesn't count.
        Question {
            entry: earlier.id,
            ..q
        }
        .save(&mut db)
        .unwrap();
        assert_eq!(
            Snapshot::load(&db).unwrap().running.unwrap().idle_since,
            None
        );
        Question::clear(&mut db).unwrap();
        assert_eq!(
            Snapshot::load(&db).unwrap().running.unwrap().idle_since,
            None
        );
    }

    #[test]
    fn resume_is_offered_only_for_an_active_project() {
        let mut db = db();
        let web = db.create_project("Webapp").unwrap();
        add(
            &mut db,
            web.id,
            None,
            "2026-11-25T09:00",
            "2026-11-25T10:00",
        );
        assert_eq!(
            Snapshot::load(&db).unwrap().resume.unwrap().project_id,
            web.id
        );
        db.archive_project(web.id).unwrap();
        assert!(Snapshot::load(&db).unwrap().resume.is_none());
    }

    #[test]
    fn the_day_view_splits_entries_at_the_day_boundary() {
        let mut db = db();
        let web = db.create_project("Webapp").unwrap();
        let thesis = db.create_project("Thesis").unwrap();
        let task = db.create_task(web.id, "Fix login", None).unwrap();
        let night = add(
            &mut db,
            web.id,
            None,
            "2026-11-24T23:00",
            "2026-11-25T01:00",
        );
        add(
            &mut db,
            thesis.id,
            None,
            "2026-11-25T09:00",
            "2026-11-25T09:30",
        );
        add(
            &mut db,
            web.id,
            Some(task.id),
            "2026-11-25T10:00",
            "2026-11-25T11:00",
        );
        db.set_task_done(task.id, true).unwrap();
        db.start(thesis.id, None, "").unwrap();

        let snap = Snapshot::load(&db).unwrap();
        let day = DayData::load(&db, &snap.cal, snap.today).unwrap();
        assert_eq!(day.entries.len(), 4);
        let part = day.part(&night, snap.loaded_at);
        assert_eq!(part.secs(), 3600);
        assert!(part.cut_before && !part.cut_after);
        assert_eq!(day.finished.len(), 1);

        let now = snap.loaded_at + 600.seconds();
        let totals = day.totals(now);
        // Webapp: 1 h after midnight + 1 h; Thesis: 30 min + 10 min running.
        assert_eq!(totals.total_secs, 2 * 3600 + 40 * 60);
        assert_eq!(totals.by_project, vec![(web.id, 7200), (thesis.id, 2400)]);

        // The day before gets the evening part only.
        let yesterday = DayData::load(&db, &snap.cal, date(2026, 11, 24)).unwrap();
        let part = yesterday.part(&night, now);
        assert_eq!(part.secs(), 3600);
        assert!(!part.cut_before && part.cut_after);
    }

    #[test]
    fn a_day_start_setting_moves_late_work_to_the_day_before() {
        let mut db = db();
        let mut settings = db.settings().unwrap();
        settings.day_start_minutes = 4 * 60;
        db.save_settings(&settings).unwrap();
        let web = db.create_project("Webapp").unwrap();
        add(
            &mut db,
            web.id,
            None,
            "2026-11-25T01:00",
            "2026-11-25T02:00",
        );
        let snap = Snapshot::load(&db).unwrap();
        let tuesday = DayData::load(&db, &snap.cal, date(2026, 11, 24)).unwrap();
        assert_eq!(tuesday.totals(snap.loaded_at).total_secs, 3600);
        let wednesday = DayData::load(&db, &snap.cal, snap.today).unwrap();
        assert_eq!(wednesday.totals(snap.loaded_at).total_secs, 0);
    }

    #[test]
    fn the_project_page_counts_the_running_timer_on_the_task() {
        let mut db = db();
        let web = db.create_project("Webapp").unwrap();
        let task = db.create_task(web.id, "Fix login", Some(3 * 3600)).unwrap();
        add(
            &mut db,
            web.id,
            Some(task.id),
            "2026-11-16T09:00",
            "2026-11-16T11:00",
        );
        add(
            &mut db,
            web.id,
            Some(task.id),
            "2026-11-25T09:00",
            "2026-11-25T09:10",
        );
        db.start(web.id, Some(task.id), "").unwrap();

        let snap = Snapshot::load(&db).unwrap();
        let page = ProjectData::load(&db, &snap, web.id).unwrap();
        let now = page.loaded_at + 120.seconds();
        assert_eq!(page.totals(&snap, now), (600 + 120, 7200 + 600 + 120));
        let t = &page.tasks[0];
        assert_eq!(page.spent(t, &snap, now), 7200 + 600 + 120);
        assert_eq!(
            spent_text(page.spent(t, &snap, now), t.estimate_secs),
            "2h 12m / 3h"
        );
    }

    #[test]
    fn spent_and_delete_texts() {
        assert_eq!(spent_text(0, None), "");
        assert_eq!(spent_text(30, None), "");
        assert_eq!(spent_text(2 * 3600 + 600, None), "2h 10m");
        assert_eq!(spent_text(0, Some(5400)), "0m / 1h 30m");
        let s = |entries, tasks, secs| DeleteSummary {
            entries,
            tasks,
            secs,
        };
        assert_eq!(
            delete_text(&s(47, 12, 31 * 3600)),
            "This permanently deletes 47 entries (31h) and 12 tasks."
        );
        assert_eq!(
            delete_text(&s(1, 0, 600)),
            "This permanently deletes 1 entry (10m)."
        );
        assert_eq!(delete_text(&s(0, 1, 0)), "This permanently deletes 1 task.");
        assert_eq!(delete_text(&s(0, 0, 0)), "It has no entries or tasks.");
    }

    #[test]
    fn the_log_groups_entries_under_their_start_day() {
        let mut db = db();
        let web = db.create_project("Webapp").unwrap();
        add(
            &mut db,
            web.id,
            None,
            "2026-11-23T09:00",
            "2026-11-23T10:00",
        );
        add(
            &mut db,
            web.id,
            None,
            "2026-11-24T23:00",
            "2026-11-25T01:00",
        );
        add(
            &mut db,
            web.id,
            None,
            "2026-11-25T09:00",
            "2026-11-25T09:30",
        );
        let snap = Snapshot::load(&db).unwrap();
        let log = LogData::load(&db, &snap.cal, web.id, 0).unwrap();
        assert!(!log.more);
        assert_eq!(
            log.rows,
            vec![
                LogRow::Day {
                    date: date(2026, 11, 25),
                    secs: 1800
                },
                LogRow::Entry(0),
                LogRow::Day {
                    date: date(2026, 11, 24),
                    secs: 7200
                },
                LogRow::Entry(1),
                LogRow::Day {
                    date: date(2026, 11, 23),
                    secs: 3600
                },
                LogRow::Entry(2),
            ]
        );
    }

    #[test]
    fn the_log_reads_in_pages() {
        let mut db = db();
        let web = db.create_project("Webapp").unwrap();
        let mut t = at("2026-01-01T08:00");
        for _ in 0..LOG_PAGE + 5 {
            db.add_entry(&cook_core::EntryInput {
                project_id: web.id,
                task_id: None,
                start: t,
                end: Some(t + 5.minutes()),
                note: String::new(),
            })
            .unwrap();
            t += 1.hour();
        }
        let snap = Snapshot::load(&db).unwrap();
        let mut log = LogData::load(&db, &snap.cal, web.id, 0).unwrap();
        assert_eq!((log.entries.len(), log.more), (LOG_PAGE, true));
        log.load_more(&db, &snap.cal).unwrap();
        assert_eq!((log.entries.len(), log.more), (LOG_PAGE + 5, false));
        // A re-read keeps what was loaded.
        let again = LogData::load(&db, &snap.cal, web.id, log.entries.len()).unwrap();
        assert_eq!(again.entries.len(), LOG_PAGE + 5);
    }

    #[test]
    fn actions_write_through_core() {
        let mut db = db();
        let created = apply(
            &mut db,
            &mut History::default(),
            &Action::CreateProject("  Webapp ".into()),
        )
        .unwrap();
        let Applied::Created(web) = created else {
            panic!("{created:?}")
        };
        let Applied::Created(thesis) = apply(
            &mut db,
            &mut History::default(),
            &Action::CreateProject("Thesis".into()),
        )
        .unwrap() else {
            panic!()
        };
        let Applied::Created(old) = apply(
            &mut db,
            &mut History::default(),
            &Action::CreateProject("Old".into()),
        )
        .unwrap() else {
            panic!()
        };
        assert!(matches!(
            apply(
                &mut db,
                &mut History::default(),
                &Action::CreateProject("   ".into())
            ),
            Err(Error::EmptyName)
        ));
        apply(&mut db, &mut History::default(), &Action::Archive(old)).unwrap();
        apply(
            &mut db,
            &mut History::default(),
            &Action::ReorderProjects(vec![thesis, web]),
        )
        .unwrap();
        let order: Vec<_> = db.projects().unwrap().iter().map(|p| p.id).collect();
        assert_eq!(order, vec![thesis, web, old]);

        // Under a minute: starting another timer throws the first away.
        apply(
            &mut db,
            &mut History::default(),
            &Action::Start {
                project: web,
                task: None,
            },
        )
        .unwrap();
        assert_eq!(
            apply(
                &mut db,
                &mut History::default(),
                &Action::Start {
                    project: thesis,
                    task: None
                }
            )
            .unwrap(),
            Applied::Discarded
        );
        db.set_clock(Some(at("2026-11-25T15:30")));
        // Archiving stops the timer running on it.
        assert_eq!(
            apply(&mut db, &mut History::default(), &Action::Archive(thesis)).unwrap(),
            Applied::Done
        );
        assert!(db.running().unwrap().is_none());
        assert!(matches!(
            apply(
                &mut db,
                &mut History::default(),
                &Action::Start {
                    project: thesis,
                    task: None
                }
            ),
            Err(Error::ProjectArchived)
        ));
        assert!(matches!(
            apply(
                &mut db,
                &mut History::default(),
                &Action::DeleteProject(web)
            ),
            Err(Error::NotArchived)
        ));
        apply(
            &mut db,
            &mut History::default(),
            &Action::DeleteProject(old),
        )
        .unwrap();
        assert!(db.project(old).is_err());
        // Resume picks the last entry, on an archived project: refused.
        assert!(matches!(
            apply(&mut db, &mut History::default(), &Action::Resume),
            Err(Error::ProjectArchived)
        ));
    }

    #[test]
    fn task_actions_keep_done_tasks_after_the_open_ones() {
        let mut db = db();
        let web = db.create_project("Webapp").unwrap();
        let mut ids = Vec::new();
        for title in ["a", "b", "c", "d"] {
            apply(
                &mut db,
                &mut History::default(),
                &Action::CreateTask {
                    project: web.id,
                    title: title.into(),
                    estimate: None,
                },
            )
            .unwrap();
            ids.push(db.tasks(web.id).unwrap().last().unwrap().id);
        }
        apply(
            &mut db,
            &mut History::default(),
            &Action::SetDone(ids[1], true),
        )
        .unwrap();
        apply(
            &mut db,
            &mut History::default(),
            &Action::ReorderTasks(vec![ids[3], ids[0], ids[2]]),
        )
        .unwrap();
        apply(
            &mut db,
            &mut History::default(),
            &Action::SetDone(ids[1], false),
        )
        .unwrap();
        let titles: Vec<_> = db
            .tasks(web.id)
            .unwrap()
            .into_iter()
            .map(|t| t.title)
            .collect();
        assert_eq!(titles, ["d", "a", "c", "b"]);
        apply(
            &mut db,
            &mut History::default(),
            &Action::SetEstimate(ids[0], cook_core::parse_duration("1,5h")),
        )
        .unwrap();
        assert_eq!(db.task(ids[0]).unwrap().estimate_secs, Some(5400));
        apply(
            &mut db,
            &mut History::default(),
            &Action::SetEstimate(ids[0], None),
        )
        .unwrap();
        assert_eq!(db.task(ids[0]).unwrap().estimate_secs, None);
    }

    #[test]
    fn entry_actions_go_into_the_undo_history() {
        let mut db = db();
        let mut h = History::default();
        let web = db.create_project("Webapp").unwrap();
        let input = |from: &str, to: &str| EntryInput {
            project_id: web.id,
            task_id: None,
            start: at(from),
            end: Some(at(to)),
            note: String::new(),
        };
        let added = apply(
            &mut db,
            &mut h,
            &Action::AddEntry(input("2026-11-25T09:00", "2026-11-25T10:00")),
        )
        .unwrap();
        let Applied::Entry {
            id, alive: true, ..
        } = added
        else {
            panic!("{added:?}")
        };
        assert!(added.wrote());
        apply(
            &mut db,
            &mut h,
            &Action::UpdateEntry(id, input("2026-11-25T09:00", "2026-11-25T11:00")),
        )
        .unwrap();
        // core's refusal comes back as an error, and isn't a step.
        assert!(matches!(
            apply(
                &mut db,
                &mut h,
                &Action::UpdateEntry(id, input("2026-11-25T09:00", "2026-11-25T09:00:30"))
            ),
            Err(Error::EndBeforeStart | Error::TooShort)
        ));
        apply(&mut db, &mut h, &Action::DeleteEntry(id)).unwrap();
        assert!(db.entry(id).is_err());
        let undone = apply(&mut db, &mut h, &Action::Undo).unwrap();
        assert_eq!(
            undone,
            Applied::Entry {
                id,
                at: at("2026-11-25T09:00"),
                alive: true
            }
        );
        assert_eq!(db.entry(id).unwrap().end, Some(at("2026-11-25T11:00")));
        apply(&mut db, &mut h, &Action::Undo).unwrap();
        assert_eq!(db.entry(id).unwrap().end, Some(at("2026-11-25T10:00")));
        apply(&mut db, &mut h, &Action::Undo).unwrap();
        assert!(db.entry(id).is_err());
        let nothing = apply(&mut db, &mut h, &Action::Undo).unwrap();
        assert!(nothing == Applied::Nothing && !nothing.wrote());
        apply(&mut db, &mut h, &Action::Redo).unwrap();
        assert!(db.entry(id).is_ok());
        // A refused undo is said, not an error, and writes nothing.
        db.set_note(id, "elsewhere").unwrap();
        let refused = apply(&mut db, &mut h, &Action::Undo).unwrap();
        assert!(matches!(&refused, Applied::Refused(_)) && !refused.wrote());
    }

    #[test]
    fn drafts_save_a_second_after_the_last_keystroke() {
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        let mut d = Draft::new(7, "notes".to_owned());
        assert_eq!(d.wait(t0), None);
        assert_eq!(d.due(ms(5000)), None);

        d.text.push('!');
        d.edited(t0);
        assert_eq!(d.wait(ms(400)), Some(Duration::from_millis(600)));
        assert_eq!(d.due(ms(400)), None);
        // Typing again pushes the save back.
        d.text.push('!');
        d.edited(ms(800));
        assert_eq!(d.due(ms(1500)), None);
        assert_eq!(d.due(ms(1800)), Some((7, "notes!!".to_owned())));
        assert!(!d.is_dirty());
        assert_eq!(d.due(ms(9000)), None);

        // A re-read doesn't clobber unsaved typing, and replaces the rest.
        d.text.push('?');
        d.edited(ms(2000));
        d.reload("from elsewhere".to_owned());
        assert_eq!(d.text, "notes!!?");
        assert_eq!(d.flush(), Some((7, "notes!!?".to_owned())));
        d.reload("from elsewhere".to_owned());
        assert_eq!(d.text, "from elsewhere");
        assert_eq!(d.flush(), None);
    }

    #[test]
    fn moving_an_item_to_the_insertion_line() {
        let mv = |from, at| {
            let mut v = vec!['a', 'b', 'c', 'd'];
            let moved = move_item(&mut v, from, at);
            (v.into_iter().collect::<String>(), moved)
        };
        assert_eq!(mv(0, 2), ("bacd".into(), true));
        assert_eq!(mv(0, 4), ("bcda".into(), true));
        assert_eq!(mv(3, 0), ("dabc".into(), true));
        assert_eq!(mv(1, 1), ("abcd".into(), false));
        assert_eq!(mv(1, 2), ("abcd".into(), false));
        assert_eq!(mv(9, 0), ("abcd".into(), false));
        assert_eq!(insertion_index(&[10.0, 30.0, 50.0], 5.0), 0);
        assert_eq!(insertion_index(&[10.0, 30.0, 50.0], 31.0), 2);
        assert_eq!(insertion_index(&[10.0, 30.0, 50.0], 99.0), 3);
    }

    #[test]
    fn clocks_dates_and_placement() {
        assert_eq!(elapsed(0), "00:00:00");
        assert_eq!(elapsed(3600 + 23 * 60 + 45), "01:23:45");
        assert_eq!(elapsed(100 * 3600), "100:00:00");
        let today = date(2026, 11, 25);
        assert_eq!(long_date(today, today), "Wednesday, 25 November");
        assert_eq!(long_date(date(2025, 1, 6), today), "Monday, 6 January 2025");
        assert_eq!(short_date(date(2026, 11, 29), today), "Sun 29 Nov");
        assert_eq!(column_date(date(2026, 11, 23)), "Mon 23");
        assert_eq!(
            week_text(date(2026, 11, 23), date(2026, 11, 29)),
            "23 \u{2013} 29 Nov 2026"
        );
        assert_eq!(
            week_text(date(2026, 11, 30), date(2026, 12, 6)),
            "30 Nov \u{2013} 6 Dec 2026"
        );
        assert_eq!(
            week_text(date(2026, 12, 28), date(2027, 1, 3)),
            "28 Dec 2026 \u{2013} 3 Jan 2027"
        );
        let p = Placement {
            x: -8.0,
            y: 12.4,
            width: 1100.0,
            height: 720.0,
            maximized: true,
        };
        assert_eq!(p.encode(), "-8 12 1100 720 1");
        let back = Placement::decode(&p.encode()).unwrap();
        assert_eq!((back.x, back.y, back.maximized), (-8.0, 12.0, true));
        assert_eq!(Placement::decode("1 2 3"), None);
        assert_eq!(Placement::decode("0 0 50 50 0"), None);
        assert_eq!(Placement::decode("a b c d e"), None);
    }

    #[test]
    fn settings_are_saved_whole_and_read_back() {
        let mut db = db();
        let mut history = History::default();
        let mut s = db.settings().unwrap();
        s.hotkey = "Ctrl+Alt+Shift+K".into();
        s.idle_minutes = 5;
        s.day_start_minutes = 270;
        s.start_with_os = true;
        s.theme = cook_core::Theme::Light;
        s.week_start = Weekday::Sunday;
        s.clock_24h = false;
        let applied = apply(&mut db, &mut history, &Action::SaveSettings(s.clone())).unwrap();
        assert!(applied.wrote());
        assert_eq!(db.settings().unwrap(), s);
        // The window re-reads them: the calendar follows.
        let snap = Snapshot::load(&db).unwrap();
        assert_eq!(snap.settings, s);
        assert_eq!(snap.week.first.weekday(), Weekday::Sunday);
    }
}
