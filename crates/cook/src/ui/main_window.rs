//! The main window (SPEC.md 4.4): the sidebar, and the Day view, the Week
//! view, Stats, a project page or Settings.
//!
//! It holds a read copy of what's on screen (`data`), draws from it, and
//! collects what the user does as [`Action`]s. After drawing, it applies
//! them through `core`, re-reads, and tells the background process
//! "changed" (SPEC.md 7.1). When the background process says "changed", it
//! re-reads too. Entry edits, from the Week view, the Day view and the
//! entry popup they share, go into one undo history (SPEC.md 4.6).

use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use cook_core::jiff::{Timestamp, civil::Date};
use cook_core::{Db, Entry, EntryId, ProjectId, TaskId, Theme};
use eframe::egui::{
    self, Align, CentralPanel, Frame, IconData, Key, Layout, Margin, Modifiers, Panel, RichText,
    ViewportBuilder,
};

use super::{
    data::{
        self, Action, Applied, DayData, Draft, LogData, Placement, ProjectData, Snapshot,
        delete_text,
    },
    day_view,
    entry_popup::{self, EntryPopup},
    history::History,
    notifier::Notifier,
    project_page::{self, PageState, Tab},
    repaint::NextRepaint,
    settings::{self, Backup, SettingsState},
    sidebar::{self, SidebarState},
    stats::{StatsData, StatsState},
    stats_view, style,
    week::WeekData,
    week_view::{self, WeekState},
    widgets,
};
use crate::{backup, paths, platform, trace};

pub fn viewport(placement: Option<Placement>) -> ViewportBuilder {
    let mut builder = ViewportBuilder::default()
        .with_title(super::title())
        .with_inner_size([1100.0, 720.0])
        .with_min_inner_size([720.0, 480.0])
        // No icon here: that would decode eframe's default one. The window
        // gets the exe's icon on its first frame (`platform::set_window_icons`).
        .with_icon(IconData::default());
    if let Some(p) = placement {
        builder = builder
            .with_position([p.x, p.y])
            .with_inner_size([p.width, p.height])
            .with_maximized(p.maximized);
    }
    builder
}

/// The saved window position, if it's still on a monitor.
pub fn placement(db: &Db) -> Option<Placement> {
    let p = Placement::decode(&db.state(data::PLACEMENT_KEY).ok()??)?;
    platform::title_bar_visible(p.x, p.y, p.width).then_some(p)
}

/// What the main area shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Day(Date),
    /// The week starting on this date.
    Week(Date),
    Stats,
    Project(ProjectId),
    Settings,
}

/// What a screen asks for while it's drawn.
#[derive(Default)]
pub struct Out {
    pub actions: Vec<Action>,
    pub go: Option<View>,
    /// A message for the user, such as an estimate that didn't parse.
    pub message: Option<String>,
    /// The running timer's note field lost the keyboard: save it now.
    pub flush_note: bool,
    pub ask_delete: Option<ProjectId>,
    pub ask_delete_task: Option<TaskId>,
    pub load_more_log: bool,
    /// Select an entry, or (`Some(None)`) nothing.
    pub select: Option<Option<EntryId>>,
    /// Open the entry popup for this entry.
    pub edit: Option<Entry>,
    /// Open the entry popup for a new entry over this time.
    pub create: Option<(Timestamp, Timestamp)>,
    /// Settings' buttons.
    pub open_data_folder: bool,
    pub backup_now: bool,
}

enum Confirm {
    DeleteProject {
        id: ProjectId,
        name: String,
        text: String,
    },
    DeleteTask {
        id: TaskId,
        title: String,
    },
}

/// How long a message stays up.
const MESSAGE_SECS: u64 = 6;

pub struct MainWindow {
    state: Result<Open, String>,
    /// `Ctrl+K`: the window process opens the switcher over this window.
    pub wants_switcher: bool,
}

struct Open {
    db: Db,
    snap: Snapshot,
    view: View,
    day: Option<DayData>,
    week: Option<WeekData>,
    week_state: WeekState,
    page: Option<ProjectData>,
    notes: Option<Draft<ProjectId>>,
    log: Option<LogData>,
    /// The running timer's note, as typed.
    note: Option<Draft<EntryId>>,
    sidebar: SidebarState,
    page_state: PageState,
    confirm: Option<Confirm>,
    message: Option<(String, Instant)>,
    notifier: Notifier,
    placement: Option<Placement>,
    /// The entry `Delete` deletes, in the Day or Week view.
    selected: Option<EntryId>,
    popup: Option<EntryPopup>,
    /// Undo and redo for entry edits, while the window is open.
    history: History,
    settings: SettingsState,
    /// The Stats screen's range and narrowing, kept while the window is
    /// open (step 6, Decision 1), and what it read.
    stats_state: StatsState,
    stats: Option<StatsData>,
    /// The theme on screen, to follow the setting live.
    theme: Theme,
    data_dir: Option<PathBuf>,
}

impl MainWindow {
    pub fn open(db: Result<Db, String>) -> Self {
        let state = db.and_then(|db| {
            let snap = Snapshot::load(&db).map_err(|e| e.to_string())?;
            let view = View::Day(snap.today);
            let theme = snap.settings.theme;
            let mut open = Open {
                db,
                snap,
                view,
                day: None,
                week: None,
                week_state: WeekState::default(),
                page: None,
                notes: None,
                log: None,
                note: None,
                sidebar: SidebarState::default(),
                page_state: PageState::default(),
                confirm: None,
                message: None,
                notifier: Notifier::default(),
                placement: None,
                selected: None,
                popup: None,
                history: History::default(),
                settings: SettingsState::default(),
                stats_state: StatsState::default(),
                stats: None,
                theme,
                data_dir: paths::data_dir(),
            };
            open.sync_note();
            open.load_view();
            Ok(open)
        });
        trace::mark("ui_data_loaded");
        MainWindow {
            state,
            wants_switcher: false,
        }
    }

    /// The window's database, if it opened: the switcher and the idle
    /// popup over this window read through it.
    pub fn db(&self) -> Option<&Db> {
        self.state.as_ref().ok().map(|open| &open.db)
    }

    /// For a write from the switcher or the idle popup over this window:
    /// typing waiting to be saved goes first, so the re-read after the
    /// write can't lose it. Call [`Self::wrote`] afterwards.
    pub fn begin_write(&mut self) -> Option<&mut Db> {
        let open = self.state.as_mut().ok()?;
        open.flush_drafts();
        Some(&mut open.db)
    }

    /// After such a write: re-reads, and tells the background process.
    pub fn wrote(&mut self) {
        if let Ok(open) = &mut self.state {
            open.reload();
            open.notifier.changed();
        }
    }

    /// After "changed" from the background process.
    pub fn reload(&mut self) {
        if let Ok(open) = &mut self.state {
            open.reload();
        }
    }

    /// The window closes: saves typing and where the window was.
    pub fn exit(&mut self) {
        let Ok(open) = &mut self.state else { return };
        open.flush_drafts();
        if let Some(p) = open.placement {
            let _ = open.db.set_state(data::PLACEMENT_KEY, &p.encode());
        }
        open.notifier.finish();
    }

    /// Remembers the window's position and size, for [`Self::exit`].
    pub fn track_placement(&mut self, ctx: &egui::Context) {
        let Ok(open) = &mut self.state else { return };
        let (outer, inner, maximized, minimized) = ctx.input(|i| {
            let v = i.viewport();
            (v.outer_rect, v.inner_rect, v.maximized, v.minimized)
        });
        if minimized == Some(true) {
            return;
        }
        let maximized = maximized == Some(true);
        match (outer, inner) {
            // While maximized, keep the size it had before, to come back to.
            (Some(_), Some(_)) if maximized => {
                if let Some(p) = &mut open.placement {
                    p.maximized = true;
                }
            }
            (Some(outer), Some(inner)) => {
                open.placement = Some(Placement {
                    x: outer.min.x,
                    y: outer.min.y,
                    width: inner.width(),
                    height: inner.height(),
                    maximized: false,
                });
            }
            _ => {}
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui) {
        let open = match &mut self.state {
            Ok(open) => open,
            Err(e) => {
                CentralPanel::default_margins().show(ui, |ui| {
                    ui.centered_and_justified(|ui| {
                        ui.label(format!("Just Let Me Cook! can't open its data.\n\n{e}"));
                    });
                });
                return;
            }
        };
        let ctx = ui.ctx().clone();
        let now = open.db.now();
        if open.snap.settings.theme != open.theme {
            // Changed in Settings, or by the other process.
            open.theme = open.snap.settings.theme;
            style::set_theme(&ctx, open.theme);
        }
        if open.snap.is_stale(now) {
            // A new day: "today" and the week totals move on.
            let old_today = open.snap.today;
            let today_shown = open.view == View::Day(old_today);
            let week_shown = open.view == View::Week(open.snap.week.first);
            open.reload();
            if today_shown {
                open.go(View::Day(open.snap.today));
            }
            if week_shown {
                open.go(View::Week(open.snap.week.first));
            }
            // A Stats range with yesterday in it moves on too.
            let before = open.stats_state.current();
            open.stats_state.new_day(old_today, &open.snap);
            if open.view == View::Stats && open.stats_state.current() != before {
                open.load_stats(false);
            }
        }

        let mut out = Out::default();
        if shortcuts(&ctx, open, &mut out) {
            self.wants_switcher = true;
        }

        let t = style::tokens(ui.visuals().dark_mode);
        Panel::left("sidebar")
            .resizable(false)
            .exact_size(sidebar::WIDTH)
            .frame(
                Frame::new()
                    .fill(t.sidebar)
                    .inner_margin(Margin::symmetric(10, 0)),
            )
            .show(ui, |ui| {
                sidebar::show(
                    ui,
                    &open.snap,
                    now,
                    open.view,
                    &mut open.note,
                    &mut open.sidebar,
                    &mut out,
                );
            });
        CentralPanel::default()
            .frame(Frame::central_panel(ui.style()).inner_margin(Margin::symmetric(24, 16)))
            .show(ui, |ui| {
                open.message_bar(ui);
                open.central(ui, now, &mut out);
            });
        open.confirm_dialog(&ctx);
        open.entry_popup(&ctx, now);
        open.finish_frame(&ctx, out);
    }

    /// A tour stop on this window (developer builds).
    #[cfg(any(debug_assertions, feature = "tour"))]
    pub fn tour_go(&mut self, stop: super::tour::Stop) {
        if let Ok(open) = &mut self.state {
            open.tour_go(stop);
        }
    }

    /// Where a tour spot in the Week view is on screen.
    #[cfg(any(debug_assertions, feature = "tour"))]
    pub fn tour_spot(&self, spot: super::tour::Spot) -> Option<egui::Pos2> {
        self.state.as_ref().ok()?.tour_spot(spot)
    }

    /// For the tour: moving the frozen clock on (`COOK_TOUR_NOW`).
    #[cfg(any(debug_assertions, feature = "tour"))]
    pub fn db_mut(&mut self) -> Option<&mut Db> {
        self.state.as_mut().ok().map(|open| &mut open.db)
    }
}

/// The keyboard shortcuts of SPEC.md 4.12. Single keys, and undo and redo,
/// do nothing while typing (a text field has its own undo). Returns
/// whether `Ctrl+K` was pressed.
fn shortcuts(ctx: &egui::Context, open: &mut Open, out: &mut Out) -> bool {
    if open.settings.recording {
        // The keys are for the hotkey being recorded.
        return false;
    }
    let typing = ctx.text_edit_focused();
    let busy = open.confirm.is_some() || open.popup.is_some() || egui::Popup::is_any_open(ctx);
    let free = !typing && !busy;
    let (switcher, day, week, stats, new, left, right, today) = ctx.input_mut(|i| {
        (
            i.consume_key(Modifiers::COMMAND, Key::K),
            i.consume_key(Modifiers::COMMAND, Key::Num1),
            i.consume_key(Modifiers::COMMAND, Key::Num2),
            i.consume_key(Modifiers::COMMAND, Key::Num3),
            i.consume_key(Modifiers::COMMAND, Key::N),
            free && i.consume_key(Modifiers::NONE, Key::ArrowLeft),
            free && i.consume_key(Modifiers::NONE, Key::ArrowRight),
            free && i.consume_key(Modifiers::NONE, Key::T),
        )
    });
    // Ctrl+Shift+Z before Ctrl+Z: egui matches Ctrl+Z with Shift held too.
    // Not in the middle of a drag, which would then land on stale limits.
    let free = free && open.week_state.drag.is_none();
    let (redo, undo, delete) = ctx.input_mut(|i| {
        (
            free && (i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z)
                || i.consume_key(Modifiers::COMMAND, Key::Y)),
            free && i.consume_key(Modifiers::COMMAND, Key::Z),
            free && i.consume_key(Modifiers::NONE, Key::Delete),
        )
    });
    if busy {
        return false;
    }
    if undo {
        out.actions.push(Action::Undo);
    }
    if redo {
        out.actions.push(Action::Redo);
    }
    if delete
        && matches!(open.view, View::Day(_) | View::Week(_))
        && let Some(id) = open.selected
    {
        out.actions.push(Action::DeleteEntry(id));
    }
    if day {
        out.go = Some(View::Day(open.snap.today));
    }
    if week {
        out.go = Some(View::Week(open.snap.week.first));
    }
    if stats {
        out.go = Some(View::Stats);
    }
    if new {
        match open.view {
            View::Project(id)
                if open.page_state.tab == Tab::Tasks
                    && open.snap.project(id).is_some_and(|p| !p.is_archived()) =>
            {
                open.page_state.focus_new_task = true;
            }
            _ => open.sidebar.new_project = Some(widgets::LineEdit::new("")),
        }
    }
    if let View::Day(date) = open.view {
        if left {
            out.go = Some(View::Day(date.yesterday().unwrap_or(date)));
        }
        if right {
            out.go = Some(View::Day(date.tomorrow().unwrap_or(date)));
        }
        if today {
            out.go = Some(View::Day(open.snap.today));
        }
    }
    if open.view == View::Stats {
        if left {
            open.stats_state.step(&open.snap, -1);
        }
        if right {
            open.stats_state.step(&open.snap, 1);
        }
        if today {
            open.stats_state.back_to_today(&open.snap);
        }
    }
    if let View::Week(first) = open.view {
        let week = open.snap.cal.week(first);
        if left {
            out.go = Some(View::Week(week.step(-1).first));
        }
        if right {
            out.go = Some(View::Week(week.step(1).first));
        }
        if today {
            out.go = Some(View::Week(open.snap.week.first));
        }
    }
    switcher
}

impl Open {
    fn reload(&mut self) {
        match Snapshot::load(&self.db) {
            Ok(snap) => self.snap = snap,
            Err(e) => self.say(e.to_string()),
        }
        self.sync_note();
        if let View::Project(id) = self.view
            && self.snap.project(id).is_none()
        {
            // Deleted elsewhere.
            self.view = View::Day(self.snap.today);
        }
        self.load_view();
        // The selection and the popup follow what's there now.
        if let Some(id) = self.selected
            && !self.shows_entry(id)
        {
            self.selected = None;
        }
        if let Some(popup) = &mut self.popup
            && let Some(id) = popup.id
        {
            let now = self.db.entry(id).ok();
            if !popup.refresh(&self.snap, now.as_ref()) {
                self.popup = None;
                self.say("That entry was deleted elsewhere.");
            }
        }
    }

    /// Whether the Day or Week view on screen has this entry.
    fn shows_entry(&self, id: EntryId) -> bool {
        match self.view {
            View::Day(_) => self
                .day
                .as_ref()
                .is_some_and(|d| d.entries.iter().any(|e| e.id == id)),
            View::Week(_) => self.week.as_ref().is_some_and(|w| w.index_of(id).is_some()),
            _ => false,
        }
    }

    /// Reads what the current view shows.
    fn load_view(&mut self) {
        let result = match self.view {
            View::Day(date) => DayData::load(&self.db, &self.snap.cal, date).map(|d| {
                self.day = Some(d);
            }),
            View::Week(first) => WeekData::load(
                &self.db,
                &self.snap.cal,
                self.snap.settings.day_start_minutes,
                first,
            )
            .map(|w| {
                self.week = Some(w);
            }),
            View::Project(id) => self.load_project(id),
            View::Stats => {
                self.load_stats(false);
                Ok(())
            }
            View::Settings => Ok(()),
        };
        if let Err(e) = result {
            self.say(e.to_string());
        }
    }

    /// Reads the Stats screen's range (fitted to the settings first).
    /// `same_data` when only the range or narrowing changed since the read
    /// on screen: a narrowing then reuses its project list.
    fn load_stats(&mut self, same_data: bool) {
        let (period, project) = self.stats_state.fit(&self.snap);
        let earlier = self.stats.as_ref().filter(|_| same_data);
        match StatsData::load(&self.db, &self.snap, period, project, earlier) {
            Ok(data) => {
                trace::mark(&data.trace_name(&self.snap));
                self.stats = Some(data);
            }
            Err(e) => self.say(e.to_string()),
        }
    }

    fn load_project(&mut self, id: ProjectId) -> cook_core::Result<()> {
        self.page = Some(ProjectData::load(&self.db, &self.snap, id)?);
        let stored = self.db.project_notes(id)?;
        match &mut self.notes {
            Some(draft) if draft.key == id => draft.reload(stored),
            _ => self.notes = Some(Draft::new(id, stored)),
        }
        if self.page_state.tab == Tab::Log {
            let keep = self
                .log
                .as_ref()
                .filter(|l| l.project == id)
                .map_or(0, |l| l.entries.len());
            self.log = Some(LogData::load(&self.db, &self.snap.cal, id, keep)?);
        }
        Ok(())
    }

    /// Keeps the running note's draft on the running entry. Typing on an
    /// entry that's no longer running still goes to it.
    fn sync_note(&mut self) {
        let running = self
            .snap
            .running
            .as_ref()
            .map(|r| (r.entry, r.note.clone()));
        if let Some((id, text)) = data::follow_running(&mut self.note, running) {
            self.write(&Action::SetNote(id, text));
        }
    }

    fn go(&mut self, view: View) {
        if view == self.view {
            return;
        }
        if let View::Project(old) = self.view
            && view != View::Project(old)
        {
            self.flush_notes();
            self.page_state.switched();
        }
        if self.view == View::Settings {
            self.settings.left();
        }
        // The Week view opens scrolled to the working hours, and keeps the
        // hours in sight from week to week.
        let shown_hours = match self.view {
            View::Week(_) => self.week_state.geometry.map(|g| g.top_y()),
            _ => None,
        };
        self.view = view;
        self.selected = None;
        self.week_state.drag = None;
        self.load_view();
        if let (View::Week(_), Some(week)) = (view, &self.week) {
            self.week_state.scroll_to =
                Some(shown_hours.unwrap_or_else(|| week.opening_position()));
        }
    }

    /// Shows where an entry that an undo or redo touched is: its week or day.
    fn show_entry(&mut self, at: Timestamp) {
        let date = self.snap.cal.date_of(at);
        match self.view {
            View::Week(first) if !self.snap.cal.week(first).contains(date) => {
                self.go(View::Week(self.snap.cal.week(date).first));
            }
            View::Day(day) if day != date => self.go(View::Day(date)),
            _ => {}
        }
    }

    fn say(&mut self, text: impl Into<String>) {
        self.message = Some((text.into(), Instant::now()));
    }

    fn message_bar(&mut self, ui: &mut egui::Ui) {
        let Some((text, at)) = &self.message else {
            return;
        };
        if at.elapsed() > Duration::from_secs(MESSAGE_SECS) {
            self.message = None;
            return;
        }
        let t = style::tokens(ui.visuals().dark_mode);
        let mut close = false;
        Frame::new()
            .fill(t.danger.gamma_multiply(0.18))
            .corner_radius(6)
            .inner_margin(Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(text.as_str()).color(t.text));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        close = ui.small_button("Dismiss").clicked();
                    });
                });
            });
        ui.add_space(8.0);
        if close {
            self.message = None;
        }
    }

    fn central(&mut self, ui: &mut egui::Ui, now: Timestamp, out: &mut Out) {
        let t = style::tokens(ui.visuals().dark_mode);
        if self.snap.projects.is_empty() && self.view != View::Settings {
            first_project_hint(ui, &self.snap, out);
        }
        match self.view {
            View::Day(_) => {
                if let Some(day) = &self.day {
                    day_view::show(ui, &self.snap, day, self.selected, now, out);
                }
            }
            View::Week(_) => {
                if let Some(week) = &self.week {
                    let ghost = self.popup.as_ref().and_then(EntryPopup::new_span);
                    week_view::show(
                        ui,
                        &self.snap,
                        week,
                        &mut self.week_state,
                        self.selected,
                        ghost,
                        now,
                        out,
                    );
                }
            }
            View::Stats => {
                if let Some(data) = &self.stats {
                    stats_view::show(ui, &self.snap, data, &mut self.stats_state, now, out);
                }
            }
            View::Settings => {
                let dir = self
                    .data_dir
                    .as_ref()
                    .map_or_else(String::new, |d| d.display().to_string());
                let cx = settings::Context {
                    data_dir: &dir,
                    demo: paths::is_demo(),
                };
                settings::show(ui, &self.snap, &cx, &mut self.settings, out);
            }
            View::Project(id) => {
                let project = self.snap.project(id).cloned();
                match (project, &self.page, &mut self.notes) {
                    (Some(project), Some(page), Some(notes)) if page.id == id => {
                        project_page::show(
                            ui,
                            &self.snap,
                            &project,
                            page,
                            notes,
                            self.log.as_ref(),
                            &mut self.page_state,
                            now,
                            out,
                        );
                    }
                    _ => {
                        ui.label(
                            RichText::new("This project doesn't exist any more.").color(t.weak),
                        );
                    }
                }
            }
        }
    }

    fn confirm_dialog(&mut self, ctx: &egui::Context) {
        let Some(confirm) = &self.confirm else { return };
        let t = style::tokens(ctx.theme() == egui::Theme::Dark);
        let mut answer = None;
        let frame = Frame::window(&ctx.style_of(ctx.theme()));
        let modal = egui::Modal::new(egui::Id::new("confirm"))
            .frame(frame)
            .show(ctx, |ui| {
                ui.set_width(380.0);
                let (title, text) = match confirm {
                    Confirm::DeleteProject { name, text, .. } => {
                        (format!("Delete \u{201c}{name}\u{201d}?"), text.clone())
                    }
                    Confirm::DeleteTask { title, .. } => (
                        format!("Delete the task \u{201c}{title}\u{201d}?"),
                        "Its time entries stay in the project, without the task.".to_owned(),
                    ),
                };
                ui.label(widgets::strong(title, 16.0));
                ui.add_space(4.0);
                ui.label(text);
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    let delete = ui.button(RichText::new("Delete").color(t.danger));
                    if delete.clicked() {
                        answer = Some(true);
                    }
                    if ui.button("Cancel").clicked() {
                        answer = Some(false);
                    }
                });
                if ui.input(|i| i.key_pressed(Key::Enter)) {
                    answer = Some(true);
                }
            });
        if modal.should_close() {
            answer = answer.or(Some(false));
        }
        match answer {
            Some(true) => {
                let action = match self.confirm.take() {
                    Some(Confirm::DeleteProject { id, .. }) => Action::DeleteProject(id),
                    Some(Confirm::DeleteTask { id, .. }) => Action::DeleteTask(id),
                    None => return,
                };
                self.apply(vec![action]);
            }
            Some(false) => self.confirm = None,
            None => {}
        }
    }

    /// The entry popup, if it's open, and what it asks for.
    fn entry_popup(&mut self, ctx: &egui::Context, now: Timestamp) {
        let Some(mut popup) = self.popup.take() else {
            return;
        };
        match popup.show(ctx, &self.snap, now) {
            entry_popup::Outcome::Stay => self.popup = Some(popup),
            entry_popup::Outcome::Close => {}
            entry_popup::Outcome::Save(action) => {
                if let Err(e) = self.write_entry(&action) {
                    popup.error = Some(e);
                    self.popup = Some(popup);
                }
            }
            entry_popup::Outcome::Delete(id) => self.apply(vec![Action::DeleteEntry(id)]),
            entry_popup::Outcome::CreateProject(name) => {
                let created = data::apply(
                    &mut self.db,
                    &mut self.history,
                    &Action::CreateProject(name),
                );
                match created {
                    Ok(Applied::Created(id)) => {
                        self.reload();
                        self.notifier.changed();
                        popup.picked_new_project(id);
                    }
                    Ok(_) => {}
                    Err(e) => popup.error = Some(e.to_string()),
                }
                self.popup = Some(popup);
            }
        }
    }

    /// Saves the popup's entry; `core`'s refusal goes back to the popup.
    fn write_entry(&mut self, action: &Action) -> Result<(), String> {
        self.flush_drafts();
        let applied =
            data::apply(&mut self.db, &mut self.history, action).map_err(|e| e.to_string())?;
        self.reload();
        self.notifier.changed();
        if let Applied::Entry {
            id, alive: true, ..
        } = applied
        {
            self.selected = Some(id);
        }
        Ok(())
    }

    fn open_popup(&mut self, popup: impl FnOnce(&Snapshot, &[cook_core::Task]) -> EntryPopup) {
        match self.db.open_tasks() {
            Ok(tasks) => self.popup = Some(popup(&self.snap, &tasks)),
            Err(e) => self.say(e.to_string()),
        }
    }

    /// After drawing: moves, writes, saves typing, and schedules the next
    /// repaint the clock or a pending save needs.
    fn finish_frame(&mut self, ctx: &egui::Context, out: Out) {
        if let Some(text) = out.message {
            self.say(text);
        }
        if let Some(selected) = out.select {
            self.selected = selected;
        }
        if let Some(entry) = out.edit {
            self.open_popup(|snap, tasks| EntryPopup::edit(snap, tasks, &entry));
        }
        if let Some((start, end)) = out.create {
            self.open_popup(|snap, tasks| EntryPopup::new_entry(snap, tasks, start, end));
        }
        if let Some(popup) = &mut self.popup
            && popup.clear_of.is_none()
        {
            // It opens beside what was clicked, not over it.
            popup.clear_of = ctx.input(|i| i.pointer.latest_pos()).map(|p| p.x);
        }
        if let Some(id) = out.ask_delete {
            self.ask_delete_project(id);
        }
        if let Some(id) = out.ask_delete_task {
            let title = self
                .page
                .as_ref()
                .and_then(|p| p.tasks.iter().find(|t| t.id == id))
                .map(|t| t.title.clone())
                .unwrap_or_default();
            self.confirm = Some(Confirm::DeleteTask { id, title });
        }
        if out.load_more_log
            && let Some(log) = &mut self.log
            && let Err(e) = log.load_more(&self.db, &self.snap.cal)
        {
            self.say(e.to_string());
        }
        if self.page_state.tab == Tab::Log
            && let View::Project(id) = self.view
            && self.log.as_ref().is_none_or(|l| l.project != id)
        {
            match LogData::load(&self.db, &self.snap.cal, id, 0) {
                Ok(log) => self.log = Some(log),
                Err(e) => self.say(e.to_string()),
            }
            ctx.request_repaint();
        }
        if out.flush_note {
            self.flush_note();
        }
        if out.open_data_folder {
            self.open_data_folder();
        }
        if out.backup_now {
            self.back_up_now(ctx);
        }
        if let Backup::Running(done) = &self.settings.backup
            && let Ok(result) = done.try_recv()
        {
            if result.is_ok() {
                // `last_backup` changed.
                self.notifier.changed();
            }
            self.settings.backup = Backup::Done(result);
        }
        if !out.actions.is_empty() {
            self.apply(out.actions);
        }
        if let Some(view) = out.go {
            self.go(view);
        }
        // The Stats range or narrowing changed (a click, ←, →, T).
        if self.stats_state.take_changed() && self.view == View::Stats {
            self.load_stats(true);
        }

        let now = Instant::now();
        if let Some((id, text)) = self.notes.as_mut().and_then(|d| d.due(now)) {
            self.write(&Action::SaveNotes(id, text));
        }
        if let Some((id, text)) = self.note.as_mut().and_then(|d| d.due(now)) {
            self.write(&Action::SetNote(id, text));
        }
        self.schedule_repaint(ctx, now);
    }

    fn schedule_repaint(&self, ctx: &egui::Context, now: Instant) {
        let mut next = NextRepaint::default();
        let minimized = ctx.input(|i| i.viewport().minimized) == Some(true);
        if let Some(r) = &self.snap.running
            && !minimized
        {
            // Once a second while the clock shows seconds (SPEC.md 7.1);
            // once a minute while it shows "idle since", for the totals.
            next.clock(if r.idle_since.is_some() { 60_000 } else { 1000 });
        }
        for wait in [
            self.notes.as_ref().and_then(|d| d.wait(now)),
            self.note.as_ref().and_then(|d| d.wait(now)),
        ]
        .into_iter()
        .flatten()
        {
            next.at(wait + Duration::from_millis(5));
        }
        if let Some((_, shown)) = &self.message {
            next.at(
                Duration::from_secs(MESSAGE_SECS).saturating_sub(shown.elapsed())
                    + Duration::from_millis(50),
            );
        }
        next.request(ctx);
    }

    fn open_data_folder(&mut self) {
        let Some(dir) = self.data_dir.clone() else {
            return;
        };
        trace::mark("ui_open_data_folder");
        // The tour checks the button without opening Explorer windows.
        #[cfg(any(debug_assertions, feature = "tour"))]
        if std::env::var_os("COOK_TOUR_DRY_OPEN").is_some() {
            return;
        }
        if let Err(e) = platform::open_folder(&dir) {
            self.say(e);
        }
    }

    /// Back up now (SPEC.md 4.9, 4.10): today's backup, written on a thread
    /// with a connection of its own, since copying the database takes a
    /// moment on a spinning disk (step 7, Decision 10). It asks for a frame
    /// when it's done.
    fn back_up_now(&mut self, ctx: &egui::Context) {
        let Some(dir) = self.data_dir.clone() else {
            return;
        };
        self.flush_drafts();
        let (send, done) = mpsc::channel();
        let today = self.snap.today;
        let ctx = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("backup".into())
            .spawn(move || {
                let result = Db::open(paths::db_file(&dir))
                    .map_err(|e| e.to_string())
                    .and_then(|mut db| {
                        backup::run(&mut db, &paths::backups(&dir), today)
                            .map_err(|e| e.to_string())
                    })
                    .map(|()| backup::file_name(today));
                trace::mark("ui_backup_done");
                let _ = send.send(result);
                ctx.request_repaint();
            });
        self.settings.backup = match spawned {
            Ok(_) => Backup::Running(done),
            Err(e) => Backup::Done(Err(e.to_string())),
        };
    }

    fn ask_delete_project(&mut self, id: ProjectId) {
        let Some(name) = self.snap.project(id).map(|p| p.name.clone()) else {
            return;
        };
        match self.db.project_delete_summary(id) {
            Ok(summary) => {
                self.confirm = Some(Confirm::DeleteProject {
                    id,
                    name,
                    text: delete_text(&summary),
                });
            }
            Err(e) => self.say(e.to_string()),
        }
    }

    /// Applies the frame's actions, then re-reads once and tells the
    /// background process.
    fn apply(&mut self, actions: Vec<Action>) {
        // Typing that's waiting to save goes first, so a re-read can't lose it.
        self.flush_drafts();
        let mut wrote = false;
        // An entry to select afterwards, and for undo and redo, where it is.
        let mut select = None;
        let mut show = None;
        for action in &actions {
            match data::apply(&mut self.db, &mut self.history, action) {
                Ok(applied) => {
                    wrote |= applied.wrote();
                    match applied {
                        Applied::Created(id) => {
                            self.reload();
                            self.go(View::Project(id));
                        }
                        Applied::Discarded => {
                            self.say("The timer ran for under a minute, so it wasn't kept.");
                        }
                        Applied::Entry { id, at, alive } => {
                            select = Some(alive.then_some(id));
                            if matches!(action, Action::Undo | Action::Redo) {
                                show = Some(at);
                            }
                        }
                        Applied::Refused(why) => self.say(why),
                        Applied::Done | Applied::Nothing => {}
                    }
                    if let Action::DeleteProject(_) = action {
                        self.go(View::Day(self.snap.today));
                    }
                }
                Err(e) => self.say(e.to_string()),
            }
        }
        if wrote {
            self.reload();
            self.notifier.changed();
        }
        if let Some(at) = show {
            self.show_entry(at);
        }
        if let Some(selected) = select {
            self.selected = selected;
        }
    }

    /// One write outside the action list (saving typing).
    fn write(&mut self, action: &Action) {
        match data::apply(&mut self.db, &mut self.history, action) {
            Ok(_) => self.notifier.changed(),
            Err(e) => self.say(e.to_string()),
        }
    }

    fn flush_notes(&mut self) {
        if let Some((id, text)) = self.notes.as_mut().and_then(Draft::flush) {
            self.write(&Action::SaveNotes(id, text));
        }
    }

    fn flush_note(&mut self) {
        if let Some((id, text)) = self.note.as_mut().and_then(Draft::flush) {
            self.write(&Action::SetNote(id, text));
        }
    }

    fn flush_drafts(&mut self) {
        self.flush_notes();
        self.flush_note();
    }

    #[cfg(any(debug_assertions, feature = "tour"))]
    fn tour_go(&mut self, stop: super::tour::Stop) {
        use super::tour::Stop;
        use cook_core::jiff::ToSpan;
        match stop {
            Stop::Day(back) => {
                let today = self.snap.today;
                self.go(View::Day(today.checked_sub(back.days()).unwrap_or(today)));
            }
            Stop::Project(n, tab) => {
                let Some(id) = self.snap.active().nth(n).map(|p| p.id) else {
                    return;
                };
                self.page_state.tab = tab;
                if self.view == View::Project(id) {
                    self.load_view();
                } else {
                    self.go(View::Project(id));
                }
            }
            Stop::ConfirmDelete => {
                let archived = self.snap.archived().next().map(|p| p.id);
                if let Some(id) = archived {
                    self.go(View::Project(id));
                    self.ask_delete_project(id);
                }
            }
            Stop::Week(back) => {
                let first = self.snap.week.step(-back).first;
                if self.view == View::Week(first) {
                    self.load_view();
                } else {
                    self.go(View::Week(first));
                }
            }
            Stop::WeekOf(date) => self.go(View::Week(self.snap.cal.week(date).first)),
            Stop::DayOf(date) => self.go(View::Day(date)),
            Stop::Edit(n) => {
                // The `n`th entry on screen, as if it was clicked.
                let entry = match self.view {
                    View::Day(_) => self.day.as_ref().and_then(|d| d.entries.get(n).cloned()),
                    View::Week(_) => self.week.as_ref().and_then(|w| w.entries.get(n).cloned()),
                    _ => None,
                };
                if let Some(entry) = entry {
                    self.selected = Some(entry.id);
                    self.open_popup(|snap, tasks| EntryPopup::edit(snap, tasks, &entry));
                }
            }
            Stop::EditRunning => {
                if let Ok(Some(entry)) = self.db.running() {
                    self.selected = Some(entry.id);
                    self.open_popup(|snap, tasks| EntryPopup::edit(snap, tasks, &entry));
                }
            }
            Stop::ScrollToNow => {
                let now = self.db.now().as_second();
                if let Some(week) = &self.week
                    && let Some(col) = week.col_of(now)
                {
                    let y = week.columns[col].y_of(now);
                    self.week_state.scroll_to = Some(y - 4 * super::week::HOUR);
                }
            }
            // The window process does these.
            Stop::Clock(_) | Stop::Embed(_) => {}
        }
    }

    /// Where a tour spot is on screen, from the Week view's last frame.
    #[cfg(any(debug_assertions, feature = "tour"))]
    fn tour_spot(&self, spot: super::tour::Spot) -> Option<egui::Pos2> {
        use super::tour::Spot;
        let week = self.week.as_ref()?;
        let geo = self.week_state.geometry?;
        let t = match spot {
            Spot::At(col, hour, minute) => {
                let date = week.columns.get(col)?.date;
                let time = cook_core::jiff::civil::Time::new(hour, minute, 0, 0).ok()?;
                let day_start = self.snap.settings.day_start_minutes;
                super::timeparse::on_day(self.snap.tz(), day_start, date, time).as_second()
            }
            Spot::Running(minutes) => {
                self.snap.running.as_ref()?.start.as_second() + i64::from(minutes) * 60
            }
        };
        let col = week.col_of(t)?;
        Some(geo.pos(week, col, t))
    }
}

/// SPEC.md 4.11's message on the first launch (no projects yet). When the
/// hotkey can't be used, it says so and links to Settings (step 7,
/// Decision 13); demo mode has none.
fn first_project_hint(ui: &mut egui::Ui, snap: &Snapshot, out: &mut Out) {
    let t = style::tokens(ui.visuals().dark_mode);
    let hotkey = &snap.settings.hotkey;
    let taken = snap.hotkey_unavailable.as_deref() == Some(hotkey.as_str());
    Frame::new()
        .fill(t.accent.gamma_multiply(0.15))
        .corner_radius(6)
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            if paths::is_demo() {
                ui.label(
                    RichText::new("Create your first project with + New project").color(t.text),
                );
            } else if !taken {
                let text = format!("Create your first project, or press {hotkey} anywhere");
                ui.label(RichText::new(text).color(t.text));
            } else {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    let text = format!(
                        "Create your first project with + New project. {hotkey} is used by \
                         another program: choose another hotkey in "
                    );
                    ui.label(RichText::new(text).color(t.text));
                    let link = ui.link("Settings");
                    #[cfg(any(debug_assertions, feature = "tour"))]
                    super::tour::note_spot(ui.ctx(), "Settings link", link.rect.center());
                    if link.clicked() {
                        out.go = Some(View::Settings);
                    }
                    ui.label(RichText::new(".").color(t.text));
                });
            }
        });
    ui.add_space(12.0);
}
