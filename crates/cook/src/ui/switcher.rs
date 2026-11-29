//! The quick switcher (SPEC.md 4.2): the running timer and its note on top,
//! then Stop or Resume, then the active projects and their open tasks, most
//! recently used first, filtered loosely as you type (`search.rs`).
//!
//! It opens on its own (the hotkey, `cook switch`) or over the main window
//! (`Ctrl+K`, or the hotkey while the main window is open). Either way, the
//! list and what running an item does are plain data, tested below, and
//! the window process applies the result through `core`: on its own with
//! its own connection, over the main window through the main window's,
//! which then re-reads. The window is drawn by [`Switcher::show`].

use std::time::{Duration, Instant};

use cook_core::jiff::Timestamp;
use cook_core::{Db, EntryId, Result};
use eframe::egui::{
    self, Align, Align2, CursorIcon, FontId, IconData, Id, Key, Label, Layout, Margin, Modifiers,
    Pos2, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, TextEdit, Ui, UiBuilder,
    ViewportBuilder, pos2, vec2,
};

use super::{
    data::{self, Action, Applied, Draft, Snapshot},
    history::History,
    repaint::NextRepaint,
    search::{self, Item},
    style::{self, project_color},
    widgets::{self, Icon},
};
use crate::idle::idle_since;

/// Window size in points: about eight rows in sight (Decision 7).
pub const SIZE: [f32; 2] = [560.0, 420.0];

pub fn viewport() -> ViewportBuilder {
    ViewportBuilder::default()
        .with_title("Just Let Me Cook! switcher")
        .with_inner_size(SIZE)
        .with_decorations(false)
        .with_always_on_top()
        .with_taskbar(false)
        .with_resizable(false)
        // No icon: skips decoding eframe's default one at startup.
        .with_icon(IconData::default())
}

// ---- the list and what it does (plain data) --------------------------------------

/// What the switcher shows, read from `core`.
pub struct Data {
    /// The running timer, Resume, the projects and the settings.
    pub snap: Snapshot,
    /// The active projects, each followed by its open tasks, most recently
    /// used first.
    pub items: Vec<Item>,
}

impl Data {
    pub fn load(db: &Db) -> Result<Data> {
        let snap = Snapshot::load(db)?;
        let items = search::items(&snap.projects, &db.open_tasks()?);
        Ok(Data { snap, items })
    }

    /// [`Data::load`], with `core`'s error as the text to show.
    pub fn read(db: &Db) -> std::result::Result<Data, String> {
        Data::load(db).map_err(|e| e.to_string())
    }
}

/// One row of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    /// Stops the running timer.
    Stop,
    /// Starts the last entry's project, task and note again.
    Resume,
    /// `Data::items[i]`: a project, or one of its open tasks.
    Item(usize),
    /// Creates a project by this name and starts its timer (Decision 1).
    Create(String),
}

/// The first row: Stop while a timer runs, or Resume when stopped, if the
/// last entry's project is active (the same as the sidebar and `cook toggle`).
fn first_row(data: &Data) -> Option<Row> {
    if data.snap.running.is_some() {
        Some(Row::Stop)
    } else {
        data.snap.resume.as_ref().map(|_| Row::Resume)
    }
}

/// The rows for what's typed. With nothing typed: the first row, then
/// every project and task (Decision 7). Typing filters the projects and
/// tasks loosely; Stop or Resume stays only if the words match it too
/// ("stop"), after them. Text that matches nothing offers to create a
/// project by that name.
pub fn rows(data: &Data, query: &str) -> Vec<Row> {
    let first = first_row(data);
    let words = search::words(query);
    if words.is_empty() {
        return first
            .into_iter()
            .chain((0..data.items.len()).map(Row::Item))
            .collect();
    }
    let mut out: Vec<Row> = data
        .items
        .iter()
        .enumerate()
        .filter(|(_, item)| item.matches(&words))
        .map(|(i, _)| Row::Item(i))
        .collect();
    if let Some(first) = first
        && search::matches(&label(data, &first), &words)
    {
        out.push(first);
    }
    if out.is_empty() {
        out.push(Row::Create(query.trim().to_owned()));
    }
    out
}

/// A row's text: `Stop`, `Resume Webapp › Fix login`, `Webapp`,
/// `Webapp › Fix login`, `Create project “Garden”`.
pub fn label(data: &Data, row: &Row) -> String {
    match row {
        Row::Stop => "Stop".to_owned(),
        Row::Resume => {
            let last = data.snap.resume.as_ref();
            let project = last
                .and_then(|e| data.snap.project(e.project_id))
                .map_or("?", |p| p.name.as_str());
            let task = last.and_then(|e| e.task_title.as_deref());
            format!("Resume {}", search::label(project, task))
        }
        Row::Item(i) => data.items.get(*i).map_or_else(String::new, |item| {
            search::label(&item.project_name, item.task_title.as_deref())
        }),
        Row::Create(name) => format!("Create project \u{201c}{name}\u{201d}"),
    }
}

/// Whether a row is what the timer runs on now: the running task, or its
/// project when the timer has no task.
pub fn is_running(data: &Data, row: &Row) -> bool {
    match (row, &data.snap.running) {
        (Row::Item(i), Some(r)) => data
            .items
            .get(*i)
            .is_some_and(|item| item.project == r.project && item.task == r.task),
        _ => false,
    }
}

/// What running a row asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Run {
    /// `Stop`, `Resume` or `Start`.
    Action(Action),
    /// Create the project, then start its timer.
    Create(String),
    /// What was picked is already running: it keeps running rather than
    /// being split into a new entry (Decision 3).
    Nothing,
}

pub fn run_of(data: &Data, row: &Row) -> Run {
    match row {
        Row::Stop => Run::Action(Action::Stop),
        Row::Resume => Run::Action(Action::Resume),
        Row::Item(_) if is_running(data, row) => Run::Nothing,
        Row::Item(i) => match data.items.get(*i) {
            Some(item) => Run::Action(Action::Start {
                project: item.project,
                task: item.task,
            }),
            None => Run::Nothing,
        },
        Row::Create(name) => Run::Create(name.clone()),
    }
}

/// Says the stopped timer was thrown away: it vanishes otherwise.
pub const DISCARDED: &str = "The timer ran for under a minute, so it wasn't kept.";

/// What running a row did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ran {
    /// Something was written: re-read, and tell the other process.
    pub wrote: bool,
    /// For the user: `core`'s refusal, or [`DISCARDED`]. The switcher then
    /// stays open to show it; otherwise it closes (Decision 2).
    pub message: Option<String>,
}

impl Ran {
    #[cfg(test)]
    pub fn closes(&self) -> bool {
        self.message.is_none()
    }
}

/// Runs `run` through `core`. Starting a timer stops the running one, under
/// `core`'s one-minute rule. None of this is an undo step.
pub fn apply(db: &mut Db, run: &Run) -> Ran {
    let mut history = History::default();
    let mut wrote = false;
    let mut step = |db: &mut Db, action: Action| {
        let applied = data::apply(db, &mut history, &action).map_err(|e| e.to_string())?;
        wrote |= applied.wrote();
        Ok::<Applied, String>(applied)
    };
    let outcome = match run {
        Run::Nothing => Ok(Applied::Nothing),
        Run::Action(action) => step(db, action.clone()),
        Run::Create(name) => match step(db, Action::CreateProject(name.clone())) {
            Ok(Applied::Created(project)) => step(
                db,
                Action::Start {
                    project,
                    task: None,
                },
            ),
            other => other,
        },
    };
    let message = match outcome {
        Ok(Applied::Discarded) => Some(DISCARDED.to_owned()),
        Ok(_) => None,
        Err(e) => Some(e),
    };
    Ran { wrote, message }
}

/// Whether `run` would stop a timer that has run for under a minute, which
/// `core` then throws away (and the switcher says so). The switcher on its
/// own hides before writing, except then: it stays to show the message.
pub fn may_discard(data: &Data, run: &Run, now: Timestamp) -> bool {
    let stops = matches!(run, Run::Action(_) | Run::Create(_));
    stops
        && data
            .snap
            .running
            .as_ref()
            .is_some_and(|r| now.as_second() - r.start.as_second() < cook_core::MIN_ENTRY_SECS)
}

/// The top line: `Webapp · Fix login · 1:23:45`, `Webapp · idle since
/// 14:05` while an idle question waits, or `No timer running`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TopLine {
    /// The running project's color.
    pub color: Option<u8>,
    pub text: String,
    pub idle: bool,
}

pub fn top_line(data: &Data, now: Timestamp) -> TopLine {
    let snap = &data.snap;
    let Some(r) = &snap.running else {
        return TopLine {
            color: None,
            text: "No timer running".to_owned(),
            idle: false,
        };
    };
    let project = snap.project(r.project);
    let mut parts = vec![project.map_or("?", |p| p.name.as_str()).to_owned()];
    if let Some(task) = &r.task_title {
        parts.push(task.clone());
    }
    parts.push(match r.idle_since {
        Some(from) => idle_since(from, snap.tz(), snap.settings.clock_24h),
        None => clock(now.as_second() - r.start.as_second()),
    });
    TopLine {
        color: project.map(|p| p.color),
        text: parts.join(" \u{b7} "),
        idle: r.idle_since.is_some(),
    }
}

/// `1:23:45`.
pub fn clock(secs: i64) -> String {
    let s = secs.max(0);
    format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

// ---- the window --------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Field {
    Search,
    Note,
}

/// What the switcher asks the window process to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Stay,
    /// `Esc`, clicking outside, or `Enter` in the note.
    Close,
    /// Run the selected row (`Enter`, or a click).
    Run(Run),
}

pub struct Switcher {
    /// `None` until read (on its own, on a thread while the window starts),
    /// or `core`'s error.
    data: Option<std::result::Result<Data, String>>,
    query: String,
    selected: usize,
    /// The running timer's note, as typed.
    note: Option<Draft<EntryId>>,
    /// Give this field the keyboard on the next frame.
    focus: Option<Field>,
    /// `core`'s refusal, or that the stopped timer was thrown away.
    pub message: Option<String>,
    /// Close on focus loss only after the window had focus once.
    had_focus: bool,
    /// Clicking outside closes it; the developer tour turns this off with
    /// `COOK_TOUR_NO_FOCUS_CLOSE`, so a person using the PC meanwhile
    /// can't cut a script short.
    pub close_on_focus_loss: bool,
    /// Where the switcher shows as a second window (points).
    pub position: Option<Pos2>,
    /// Whether that second window has been painted once.
    pub shown: bool,
}

const ROW: f32 = 28.0;
const SEARCH_ID: &str = "switcher_search";
const NOTE_ID: &str = "switcher_note";

impl Switcher {
    pub fn new() -> Self {
        Self {
            data: None,
            query: String::new(),
            selected: 0,
            note: None,
            focus: Some(Field::Search),
            message: None,
            had_focus: false,
            close_on_focus_loss: true,
            position: None,
            shown: false,
        }
    }

    /// Opened again while it's open: back to an empty search.
    pub fn reset(&mut self) {
        self.query.clear();
        self.selected = 0;
        self.message = None;
        self.focus = Some(Field::Search);
    }

    pub fn data(&self) -> Option<&Data> {
        self.data.as_ref()?.as_ref().ok()
    }

    /// After reading the data, the first time or again. Returns typing left
    /// unsaved on a note whose timer stopped meanwhile, to be saved to it.
    pub fn set_data(
        &mut self,
        data: std::result::Result<Data, String>,
    ) -> Option<(EntryId, String)> {
        let running = data
            .as_ref()
            .ok()
            .and_then(|d| d.snap.running.as_ref())
            .map(|r| (r.entry, r.note.clone()));
        let unsaved = data::follow_running(&mut self.note, running);
        self.data = Some(data);
        unsaved
    }

    /// The note to save now: typing stopped a second ago.
    pub fn note_due(&mut self, now: Instant) -> Option<(EntryId, String)> {
        self.note.as_mut()?.due(now)
    }

    /// The note to save right away: the switcher closes or runs something.
    pub fn flush_note(&mut self) -> Option<(EntryId, String)> {
        self.note.as_mut()?.flush()
    }

    /// The repaints it needs: once a second for the clock (not while it
    /// shows "idle since"), and when the note is due.
    pub fn next_repaint(&self, now: Instant) -> NextRepaint {
        let mut next = NextRepaint::default();
        if let Some(r) = self.data().and_then(|d| d.snap.running.as_ref())
            && r.idle_since.is_none()
        {
            next.clock(1000);
        }
        if let Some(wait) = self.note.as_ref().and_then(|d| d.wait(now)) {
            next.at(wait + Duration::from_millis(5));
        }
        next
    }

    pub fn show(&mut self, ui: &mut Ui, now: Timestamp) -> Outcome {
        let note_id = Id::new(NOTE_ID);
        let in_note = ui.memory(|m| m.has_focus(note_id));
        let (escape, tab, up, down, focused, close_requested) = ui.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::Escape),
                // Also Shift+Tab: egui's consume_key ignores Shift.
                i.consume_key(Modifiers::NONE, Key::Tab),
                !in_note && i.consume_key(Modifiers::NONE, Key::ArrowUp),
                !in_note && i.consume_key(Modifiers::NONE, Key::ArrowDown),
                i.viewport().focused,
                i.viewport().close_requested(),
            )
        });
        if focused == Some(true) {
            self.had_focus = true;
        }
        // Esc or clicking outside closes it (SPEC.md 4.2).
        let focus_lost = self.had_focus && focused == Some(false) && self.close_on_focus_loss;
        if escape || close_requested || focus_lost {
            crate::trace::mark(match (escape, focus_lost) {
                (true, _) => "ui_switcher_esc",
                (false, true) => "ui_switcher_focus_lost",
                (false, false) => "ui_switcher_closed",
            });
            return Outcome::Close;
        }
        if tab {
            let running = self.note.is_some();
            self.focus = Some(if in_note || !running {
                Field::Search
            } else {
                Field::Note
            });
        }

        let t = style::tokens(ui.visuals().dark_mode);
        // The whole window: an immediate viewport isn't cleared to the panel
        // color, and this works the same embedded in the tour's screenshots.
        let rect = ui.max_rect();
        ui.painter().rect(
            rect,
            0.0,
            ui.visuals().window_fill,
            Stroke::new(1.0, t.faint),
            StrokeKind::Inside,
        );
        let mut outcome = Outcome::Stay;
        let inner = rect.shrink(14.0);
        ui.scope_builder(
            UiBuilder::new()
                .max_rect(inner)
                .layout(Layout::top_down(Align::Min)),
            |ui| {
                outcome = self.contents(ui, now, (up, down), &t);
            },
        );
        outcome
    }

    fn contents(
        &mut self,
        ui: &mut Ui,
        now: Timestamp,
        (up, down): (bool, bool),
        t: &style::Tokens,
    ) -> Outcome {
        let data = match &self.data {
            Some(Ok(data)) => data,
            Some(Err(e)) => {
                ui.label(RichText::new(format!("Can't read the data.\n\n{e}")).color(t.danger));
                return Outcome::Stay;
            }
            None => return Outcome::Stay,
        };
        let mut outcome = Outcome::Stay;

        // The top line and the running timer's note. The fields have fixed
        // ids: what's above and below them comes and goes, and egui's
        // automatic ids would change with it, which drops the keyboard.
        let top = top_line(data, now);
        ui.horizontal(|ui| {
            if let Some(color) = top.color {
                widgets::dot(ui, project_color(color));
            }
            let text = if top.color.is_some() {
                widgets::strong(&top.text, 15.0).color(if top.idle { t.warn } else { t.text })
            } else {
                RichText::new(&top.text).color(t.weak).size(15.0)
            };
            ui.add(Label::new(text).truncate());
        });
        if let Some(draft) = &mut self.note {
            let note = ui.add(
                TextEdit::singleline(&mut draft.text)
                    .id(Id::new(NOTE_ID))
                    .hint_text(RichText::new("Add a note (Tab)").color(t.weak))
                    .lock_focus(true)
                    .desired_width(f32::INFINITY),
            );
            if note.changed() {
                draft.edited(Instant::now());
            }
            if self.focus == Some(Field::Note) {
                note.request_focus();
                self.focus = None;
            }
            // Enter in the note: done. It's saved as the switcher closes.
            if note.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                outcome = Outcome::Close;
            }
        }
        ui.add_space(4.0);
        ui.separator();
        ui.add_space(2.0);

        let search = ui.add(
            TextEdit::singleline(&mut self.query)
                .id(Id::new(SEARCH_ID))
                .hint_text(
                    RichText::new("Search projects and tasks, or type a new name").color(t.weak),
                )
                .lock_focus(true)
                .desired_width(f32::INFINITY),
        );
        if search.changed() {
            self.selected = 0;
            self.message = None;
        }
        if self.focus == Some(Field::Search) {
            search.request_focus();
            self.focus = None;
        }
        let enter_in_search = search.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        let enter_free = ui.memory(|m| m.focused()).is_none()
            && outcome == Outcome::Stay
            && ui.input(|i| i.key_pressed(Key::Enter));
        ui.add_space(4.0);

        let rows = rows(data, &self.query);
        if down {
            self.selected = (self.selected + 1).min(rows.len().saturating_sub(1));
        }
        if up {
            self.selected = self.selected.saturating_sub(1);
        }
        self.selected = self.selected.min(rows.len().saturating_sub(1));
        let footer = 22.0 + if self.message.is_some() { 34.0 } else { 0.0 };
        let mut clicked = None;
        ScrollArea::vertical()
            .max_height((ui.available_height() - footer).max(ROW))
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for (i, row) in rows.iter().enumerate() {
                    // A task shows under its project's row, or with its
                    // project's name when that row isn't listed.
                    let under = match row {
                        Row::Item(n) => data.items.get(*n).is_some_and(|item| {
                            item.task.is_some()
                                && rows[..i].iter().any(|r| {
                                    matches!(r, Row::Item(m) if data.items.get(*m)
                                        .is_some_and(|p| p.project == item.project && p.task.is_none()))
                                })
                        }),
                        _ => false,
                    };
                    let response = row_ui(ui, data, row, under, i == self.selected, t);
                    if i == self.selected && (up || down) {
                        response.scroll_to_me(None);
                    }
                    if response.clicked() {
                        clicked = Some(i);
                    }
                }
            });
        if let Some(message) = &self.message {
            ui.add_space(4.0);
            egui::Frame::new()
                .fill(t.danger.gamma_multiply(0.18))
                .corner_radius(6)
                .inner_margin(Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(message).color(t.text));
                });
        }
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            let hint = if self.note.is_some() {
                "\u{2191}\u{2193} move \u{b7} Enter choose \u{b7} Tab note \u{b7} Esc close"
            } else {
                "\u{2191}\u{2193} move \u{b7} Enter choose \u{b7} Esc close"
            };
            ui.label(RichText::new(hint).color(t.weak).size(12.0));
        });

        let picked = clicked.or_else(|| (enter_in_search || enter_free).then_some(self.selected));
        if let Some(row) = picked.and_then(|i| rows.get(i))
            && outcome == Outcome::Stay
        {
            outcome = Outcome::Run(run_of(data, row));
        }
        if enter_in_search && outcome == Outcome::Stay {
            // Enter took the keyboard from the search; give it back.
            self.focus = Some(Field::Search);
        }
        outcome
    }

    /// After a run that stays open (a message): the search keeps the keyboard.
    pub fn ran(&mut self, message: Option<String>) {
        self.message = message;
        self.focus = Some(Field::Search);
    }
}

/// One row: an icon or the project's dot, and its text; the running item
/// says so on the right.
fn row_ui(
    ui: &mut Ui,
    data: &Data,
    row: &Row,
    under_project: bool,
    selected: bool,
    t: &style::Tokens,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
    if ui.is_rect_visible(rect) {
        #[cfg(any(debug_assertions, feature = "tour"))]
        super::tour::note_spot(ui.ctx(), &label(data, row), rect.center());
        let v = ui.visuals();
        if selected {
            ui.painter().rect_filled(rect, 5.0, v.selection.bg_fill);
        } else if response.hovered() {
            ui.painter()
                .rect_filled(rect, 5.0, v.widgets.hovered.weak_bg_fill);
        }
        let x = rect.left() + if under_project { 22.0 } else { 8.0 };
        let icon_rect = Rect::from_center_size(pos2(x + 4.0, rect.center().y), vec2(20.0, 20.0));
        let font = FontId::proportional(14.0);
        let (text, font, color) = match row {
            Row::Stop => {
                widgets::paint_icon(ui, icon_rect, Icon::Stop, t.danger);
                (label(data, row), font, t.text)
            }
            Row::Resume => {
                widgets::paint_icon(ui, icon_rect, Icon::Play, t.accent);
                (label(data, row), font, t.text)
            }
            Row::Create(_) => {
                widgets::paint_icon(ui, icon_rect, Icon::Plus, t.accent);
                (label(data, row), font, t.text)
            }
            Row::Item(i) => {
                let Some(item) = data.items.get(*i) else {
                    return response;
                };
                let color = data
                    .snap
                    .project(item.project)
                    .map_or(t.weak, |p| project_color(p.color));
                widgets::dot_at(ui, icon_rect.center(), color);
                // A project in the semibold face, its tasks indented under it.
                match &item.task_title {
                    Some(task) if under_project => (task.clone(), font, t.text),
                    Some(task) => (search::label(&item.project_name, Some(task)), font, t.text),
                    None => (
                        item.project_name.clone(),
                        FontId::new(14.0, style::strong()),
                        t.text,
                    ),
                }
            }
        };
        // On the right: "running" for what the timer runs on, else "Enter"
        // on the selected row.
        let tag = if is_running(data, row) {
            Some(("running", t.accent))
        } else {
            selected.then_some(("Enter", t.weak))
        };
        let mut right = rect.right() - 8.0;
        if let Some((tag, tag_color)) = tag {
            let tag_rect = ui.painter().text(
                pos2(right, rect.center().y),
                Align2::RIGHT_CENTER,
                tag,
                FontId::proportional(12.0),
                tag_color,
            );
            right = tag_rect.left() - 12.0;
        }
        let text_rect = Rect::from_min_max(pos2(x + 16.0, rect.top()), pos2(right, rect.bottom()));
        widgets::clipped_text(ui, text_rect, &text, font, color);
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cook_core::jiff::{ToSpan, tz::TimeZone};
    use cook_core::{EntryInput, ProjectId, TaskId};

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

    /// Central European time, the clock frozen at Wed 25 Nov 2026 15:00.
    fn db() -> Db {
        let mut db = Db::open_in_memory().unwrap();
        db.set_time_zone(cet());
        db.set_clock(Some(at("2026-11-25T15:00")));
        db
    }

    fn add(db: &mut Db, project: ProjectId, task: Option<TaskId>, from: &str, to: &str) {
        db.add_entry(&EntryInput {
            project_id: project,
            task_id: task,
            start: at(from),
            end: Some(at(to)),
            note: String::new(),
        })
        .unwrap();
    }

    fn labels(data: &Data, query: &str) -> Vec<String> {
        rows(data, query).iter().map(|r| label(data, r)).collect()
    }

    /// Webapp (Fix login, Code review), Thesis (Chapter 3), an archived
    /// project with a task, and a done task; Webapp › Fix login last used.
    struct Seed {
        web: ProjectId,
        login: TaskId,
        thesis: ProjectId,
        old: ProjectId,
    }

    fn seed(db: &mut Db) -> Seed {
        let web = db.create_project("Webapp").unwrap().id;
        let login = db.create_task(web, "Fix login", None).unwrap().id;
        let review = db.create_task(web, "Code review", None).unwrap().id;
        let done = db.create_task(web, "Old task", None).unwrap().id;
        db.set_task_done(done, true).unwrap();
        let thesis = db.create_project("Thesis").unwrap().id;
        db.create_task(thesis, "Chapter 3", None).unwrap();
        let old = db.create_project("Old").unwrap().id;
        db.create_task(old, "Hidden", None).unwrap();
        add(db, thesis, None, "2026-11-25T08:00", "2026-11-25T09:00");
        add(
            db,
            web,
            Some(review),
            "2026-11-25T09:00",
            "2026-11-25T10:00",
        );
        add(db, old, None, "2026-11-25T10:00", "2026-11-25T11:00");
        add(db, web, Some(login), "2026-11-25T11:00", "2026-11-25T12:00");
        db.archive_project(old).unwrap();
        Seed {
            web,
            login,
            thesis,
            old,
        }
    }

    #[test]
    fn the_list_starts_with_stop_or_resume_then_projects_and_open_tasks() {
        let mut db = db();
        let s = seed(&mut db);
        let data = Data::load(&db).unwrap();
        // Stopped: Resume the last entry, then everything, most recently
        // used first, without archived projects or done tasks.
        assert_eq!(
            labels(&data, ""),
            [
                "Resume Webapp › Fix login",
                "Webapp",
                "Webapp › Fix login",
                "Webapp › Code review",
                "Thesis",
                "Thesis › Chapter 3",
            ]
        );
        // Running: Stop first.
        db.start(s.thesis, None, "").unwrap();
        let data = Data::load(&db).unwrap();
        assert_eq!(rows(&data, "")[0], Row::Stop);
        assert_eq!(labels(&data, "")[1], "Thesis");

        // No Resume when the last entry's project is archived, or when
        // there are no entries at all.
        let mut db2 = self::db();
        let gone = db2.create_project("Gone").unwrap().id;
        let kept = db2.create_project("Kept").unwrap().id;
        add(&mut db2, kept, None, "2026-11-25T09:00", "2026-11-25T10:00");
        add(&mut db2, gone, None, "2026-11-25T13:00", "2026-11-25T14:00");
        db2.archive_project(gone).unwrap();
        assert_eq!(labels(&Data::load(&db2).unwrap(), ""), ["Kept"]);
        let empty = self::db();
        assert!(rows(&Data::load(&empty).unwrap(), "").is_empty());
        let _ = s.old;
    }

    #[test]
    fn typing_filters_loosely_and_offers_create_only_when_nothing_matches() {
        let mut db = db();
        let s = seed(&mut db);
        let data = Data::load(&db).unwrap();
        // Resume matches too (with its note), after the task itself.
        assert_eq!(
            labels(&data, "web log"),
            ["Webapp › Fix login", "Resume Webapp › Fix login"]
        );
        assert_eq!(
            run_of(&data, &rows(&data, "web log")[0]),
            Run::Action(Action::Start {
                project: s.web,
                task: Some(s.login)
            })
        );
        assert_eq!(
            labels(&data, "WEB"),
            [
                "Webapp",
                "Webapp › Fix login",
                "Webapp › Code review",
                "Resume Webapp › Fix login",
            ]
        );
        // Archived projects and their tasks don't match either.
        assert_eq!(labels(&data, "hidden"), ["Create project “hidden”"]);
        assert_eq!(rows(&data, "  Garden "), [Row::Create("Garden".into())]);
        assert_eq!(
            run_of(&data, &Row::Create("Garden".into())),
            Run::Create("Garden".into())
        );
        // "stop" finds Stop while a timer runs.
        db.start(s.web, None, "").unwrap();
        let data = Data::load(&db).unwrap();
        assert_eq!(rows(&data, "stop"), [Row::Stop]);
    }

    #[test]
    fn running_each_kind_of_row_through_core() {
        let mut db = db();
        let s = seed(&mut db);
        let data = Data::load(&db).unwrap();

        // Resume restarts Webapp › Fix login.
        assert_eq!(
            apply(&mut db, &run_of(&data, &Row::Resume)),
            Ran {
                wrote: true,
                message: None
            }
        );
        let running = db.running().unwrap().unwrap();
        assert_eq!(
            (running.project_id, running.task_id),
            (s.web, Some(s.login))
        );

        // A project starts a timer with no task, and stops the running one
        // (kept: it ran 20 minutes).
        db.set_clock(Some(at("2026-11-25T15:20")));
        let data = Data::load(&db).unwrap();
        let thesis = rows(&data, "thesis")[0].clone();
        let ran = apply(&mut db, &run_of(&data, &thesis));
        assert!(ran.closes() && ran.wrote);
        let running = db.running().unwrap().unwrap();
        assert_eq!((running.project_id, running.task_id), (s.thesis, None));
        assert_eq!(
            db.entry(data.snap.running.as_ref().unwrap().entry)
                .unwrap()
                .end,
            Some(at("2026-11-25T15:20"))
        );

        // A task 30 seconds later: the Thesis timer is thrown away, and the
        // switcher says so (and stays open).
        db.set_clock(Some(at("2026-11-25T15:20:30")));
        let data = Data::load(&db).unwrap();
        let run = run_of(&data, &rows(&data, "web log")[0]);
        assert!(may_discard(&data, &run, db.now()));
        let ran = apply(&mut db, &run);
        assert_eq!(
            ran,
            Ran {
                wrote: true,
                message: Some(DISCARDED.into())
            }
        );
        assert!(!ran.closes());
        assert!(db.entry(running.id).is_err());
        assert_eq!(db.running().unwrap().unwrap().task_id, Some(s.login));

        // Picking what's already running leaves it running (Decision 3):
        // the task, not its project.
        db.set_clock(Some(at("2026-11-25T15:40")));
        let data = Data::load(&db).unwrap();
        let entry = db.running().unwrap().unwrap().id;
        let login_row = rows(&data, "web log")[0].clone();
        assert!(is_running(&data, &login_row));
        assert_eq!(run_of(&data, &login_row), Run::Nothing);
        assert_eq!(
            apply(&mut db, &Run::Nothing),
            Ran {
                wrote: false,
                message: None
            }
        );
        assert_eq!(db.running().unwrap().unwrap().id, entry);
        let web_row = rows(&data, "webapp")[0].clone();
        assert!(!is_running(&data, &web_row));
        assert!(!may_discard(&data, &run_of(&data, &web_row), db.now()));

        // Stop.
        let ran = apply(&mut db, &run_of(&data, &rows(&data, "")[0]));
        assert!(ran.closes() && ran.wrote);
        assert!(db.running().unwrap().is_none());

        // Create makes the project and starts its timer (Decision 1).
        db.set_clock(Some(at("2026-11-25T16:00")));
        let ran = apply(&mut db, &Run::Create("Garden".into()));
        assert!(ran.closes() && ran.wrote);
        let running = db.running().unwrap().unwrap();
        assert_eq!(db.project(running.project_id).unwrap().name, "Garden");
        assert_eq!(running.start, at("2026-11-25T16:00"));
        // An empty name is refused with core's message.
        let ran = apply(&mut db, &Run::Create("  ".into()));
        assert!(!ran.wrote && !ran.closes());

        // A refused start: the project was archived meanwhile.
        let data = Data::load(&db).unwrap();
        db.archive_project(s.thesis).unwrap();
        let ran = apply(&mut db, &run_of(&data, &rows(&data, "thesis")[0]));
        assert_eq!(
            ran.message.as_deref(),
            Some(cook_core::Error::ProjectArchived.to_string().as_str())
        );
    }

    #[test]
    fn the_top_line() {
        let mut db = db();
        let s = seed(&mut db);
        assert_eq!(
            top_line(&Data::load(&db).unwrap(), db.now()).text,
            "No timer running"
        );
        db.set_clock(Some(at("2026-11-25T13:36:15")));
        db.start(s.web, Some(s.login), "").unwrap();
        db.set_clock(Some(at("2026-11-25T15:00")));
        let data = Data::load(&db).unwrap();
        let top = top_line(&data, db.now());
        assert_eq!(top.text, "Webapp · Fix login · 1:23:45");
        assert!(top.color.is_some() && !top.idle);
        assert_eq!(
            top_line(&data, db.now() + 2.hours()).text,
            "Webapp · Fix login · 3:23:45"
        );

        // While an idle question waits for it: "idle since".
        crate::idle::Question {
            entry: db.running().unwrap().unwrap().id,
            kind: crate::idle::Kind::Idle,
            from: at("2026-11-25T14:05"),
            back: Some(at("2026-11-25T14:47")),
        }
        .save(&mut db)
        .unwrap();
        let top = top_line(&Data::load(&db).unwrap(), db.now());
        assert_eq!(top.text, "Webapp · Fix login · idle since 14:05");
        assert!(top.idle);
        assert_eq!(clock(0), "0:00:00");
        assert_eq!(clock(100 * 3600 + 7), "100:00:07");
    }

    #[test]
    fn the_note_saves_after_typing_stops_and_survives_the_timer_changing() {
        let mut db = db();
        let s = seed(&mut db);
        db.start(s.web, Some(s.login), "staging").unwrap();
        let mut sw = Switcher::new();
        assert_eq!(sw.set_data(Data::read(&db)), None);
        let first = db.running().unwrap().unwrap().id;
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);

        // Typing saves a second after it stops.
        let draft = sw.note.as_mut().unwrap();
        assert_eq!(draft.text, "staging");
        draft.text.push_str(" repro");
        draft.edited(t0);
        assert_eq!(sw.note_due(ms(500)), None);
        assert!(sw.next_repaint(ms(500)).get().is_some());
        assert_eq!(sw.note_due(ms(1000)), Some((first, "staging repro".into())));
        assert_eq!(sw.flush_note(), None);

        // Typing, then the note changes elsewhere: the typing wins.
        sw.note.as_mut().unwrap().text.push('!');
        db.set_note(first, "from the sidebar").unwrap();
        assert_eq!(sw.set_data(Data::read(&db)), None);
        assert_eq!(sw.note.as_ref().unwrap().text, "staging repro!");

        // Typing, then the tray starts another timer: the typing goes to
        // the entry it was typed on, and the note field follows the new one.
        db.set_clock(Some(at("2026-11-25T15:10")));
        db.start(s.thesis, None, "").unwrap();
        assert_eq!(
            sw.set_data(Data::read(&db)),
            Some((first, "staging repro!".into()))
        );
        assert_eq!(sw.note.as_ref().unwrap().text, "");
        // Closing saves what's typed.
        sw.note.as_mut().unwrap().text.push_str("outline");
        let second = db.running().unwrap().unwrap().id;
        assert_eq!(sw.flush_note(), Some((second, "outline".into())));
        // No timer: no note field.
        db.stop().unwrap();
        assert_eq!(sw.set_data(Data::read(&db)), None);
        assert!(sw.note.is_none());
    }
}
