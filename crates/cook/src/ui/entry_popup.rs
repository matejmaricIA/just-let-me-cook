//! The entry popup (SPEC.md 4.5 and 4.6), shared by the Week view (a new
//! entry dragged out, a clicked block) and the Day view (a clicked entry):
//! the project and task picked with the switcher's loose search, a one-line
//! note, the start and end as typed times, and Delete.
//!
//! `Enter` saves and `Esc` closes without saving. A save `core` refuses
//! (an overlap, under a minute, in the future) shows its message here and
//! keeps the popup open. The form's rules are plain data, tested below; the
//! window is drawn by [`EntryPopup::show`].

use cook_core::jiff::{Timestamp, civil::Date};
use cook_core::{Entry, EntryId, EntryInput, ProjectId, Task, TaskId, format_hm};
use eframe::egui::{
    self, Align, Align2, CursorIcon, FontId, Frame, Id, Key, Layout, Margin, Modifiers, RichText,
    Sense, TextEdit, Ui, pos2, vec2,
};

use super::{
    data::{Action, Snapshot, long_date},
    search::{self, Item, Offer},
    style::{self, project_color},
    timeparse::TypedTimes,
    widgets,
};
use crate::idle::clock_time;

/// How many search results show at once.
const RESULTS: usize = 6;

/// What the project field is set to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pick {
    pub project: ProjectId,
    pub task: Option<TaskId>,
    pub task_title: Option<String>,
}

/// The values the fields started from. A field the user doesn't touch keeps
/// its value exactly (an entry's start to the second, say), and follows the
/// database when the other process changes the entry meanwhile.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Base {
    pick: Option<Pick>,
    note: String,
    start: Timestamp,
    end: Option<Timestamp>,
    start_text: String,
    end_text: String,
}

pub struct EntryPopup {
    /// The entry being edited, or `None` for a new one.
    pub id: Option<EntryId>,
    /// The logical day the typed times are read on: the start's.
    day: Date,
    base: Base,
    pub pick: Option<Pick>,
    pub query: String,
    items: Vec<Item>,
    selected: usize,
    pub note: String,
    pub start_text: String,
    pub end_text: String,
    /// `core`'s message for a refused save.
    pub error: Option<String>,
    /// Keep clear of this x (the block or row clicked): the popup opens on
    /// the other side of the window.
    pub clear_of: Option<f32>,
    focus: Option<Field>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Field {
    Search,
    Note,
}

/// What the popup asks the window to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Stay,
    Close,
    /// `AddEntry` or `UpdateEntry`; the popup closes once it's applied.
    Save(Action),
    Delete(EntryId),
    /// "Create project …" was picked: the window creates it, then calls
    /// [`EntryPopup::picked_new_project`].
    CreateProject(String),
}

impl EntryPopup {
    /// For a new entry over `[start, end)`, dragged out in the Week view.
    pub fn new_entry(snap: &Snapshot, tasks: &[Task], start: Timestamp, end: Timestamp) -> Self {
        Self::from_base(
            snap,
            tasks,
            None,
            Base {
                pick: None,
                note: String::new(),
                start,
                end: Some(end),
                start_text: String::new(),
                end_text: String::new(),
            },
        )
    }

    /// For an existing entry, the running one included.
    pub fn edit(snap: &Snapshot, tasks: &[Task], entry: &Entry) -> Self {
        Self::from_base(snap, tasks, Some(entry.id), base_of(entry))
    }

    fn from_base(snap: &Snapshot, tasks: &[Task], id: Option<EntryId>, mut base: Base) -> Self {
        base.start_text = clock(snap, base.start);
        base.end_text = base.end.map_or_else(String::new, |e| clock(snap, e));
        EntryPopup {
            id,
            day: snap.cal.date_of(base.start),
            pick: base.pick.clone(),
            query: String::new(),
            items: search::items(&snap.projects, tasks),
            selected: 0,
            note: base.note.clone(),
            start_text: base.start_text.clone(),
            end_text: base.end_text.clone(),
            error: None,
            clear_of: None,
            focus: Some(if base.pick.is_none() {
                Field::Search
            } else {
                Field::Note
            }),
            base,
        }
    }

    pub fn is_running(&self) -> bool {
        self.base.end.is_none()
    }

    /// The times of a new entry, for the Week view to draw it while the
    /// popup asks about it.
    pub fn new_span(&self) -> Option<(Timestamp, Timestamp)> {
        match (self.id, self.base.end) {
            (None, Some(end)) => Some((self.base.start, end)),
            _ => None,
        }
    }

    /// What typing in the project field offers.
    #[cfg(test)]
    fn offer(&self) -> Offer<'_> {
        search::offer(&self.items, &self.query)
    }

    pub fn pick_item(&mut self, item: &Item) {
        self.pick = Some(Pick {
            project: item.project,
            task: item.task,
            task_title: item.task_title.clone(),
        });
        self.query.clear();
        self.selected = 0;
        self.error = None;
    }

    /// The project "Create project …" made.
    pub fn picked_new_project(&mut self, id: ProjectId) {
        self.pick = Some(Pick {
            project: id,
            task: None,
            task_title: None,
        });
        self.query.clear();
        self.selected = 0;
        self.focus = Some(Field::Note);
    }

    /// What saving writes, or why it can't yet.
    pub fn input(&self, snap: &Snapshot) -> Result<EntryInput, String> {
        let pick = self
            .pick
            .as_ref()
            .ok_or_else(|| "Pick a project.".to_owned())?;
        let (start, end) = TypedTimes {
            tz: snap.tz(),
            day_start_minutes: snap.settings.day_start_minutes,
            day: self.day,
            start: self.base.start,
            end: self.base.end,
            start_text: touched(&self.start_text, &self.base.start_text),
            end_text: touched(&self.end_text, &self.base.end_text),
        }
        .resolve()?;
        Ok(EntryInput {
            project_id: pick.project,
            task_id: pick.task,
            start,
            end,
            note: self.note.clone(),
        })
    }

    /// The action Save sends.
    pub fn save(&self, snap: &Snapshot) -> Result<Action, String> {
        let input = self.input(snap)?;
        Ok(match self.id {
            Some(id) => Action::UpdateEntry(id, input),
            None => Action::AddEntry(input),
        })
    }

    /// After a re-read: the entry as it is now (`None` if it's gone). Fields
    /// the user hasn't touched take the new values. Returns `false` if the
    /// entry no longer exists, so the popup should close.
    pub fn refresh(&mut self, snap: &Snapshot, now: Option<&Entry>) -> bool {
        let Some(id) = self.id else { return true };
        let Some(entry) = now.filter(|e| e.id == id) else {
            return false;
        };
        let mut new = base_of(entry);
        new.start_text = clock(snap, new.start);
        new.end_text = new.end.map_or_else(String::new, |e| clock(snap, e));
        if new == self.base {
            return true;
        }
        if self.pick == self.base.pick {
            self.pick = new.pick.clone();
        }
        if self.note == self.base.note {
            self.note = new.note.clone();
        }
        if self.start_text.trim() == self.base.start_text.trim() {
            self.start_text = new.start_text.clone();
        }
        if self.end_text.trim() == self.base.end_text.trim() || new.end.is_none() {
            self.end_text = new.end_text.clone();
        }
        self.day = snap.cal.date_of(new.start);
        self.base = new;
        true
    }

    /// The length the fields add up to, if they read.
    fn length(&self, snap: &Snapshot, now: Timestamp) -> Option<i64> {
        let input = self.input(snap).ok()?;
        let end = input.end.unwrap_or(now);
        (end > input.start).then(|| end.as_second() - input.start.as_second())
    }
}

/// The typed text, if it isn't what the field started with.
fn touched<'a>(now: &'a str, base: &str) -> Option<&'a str> {
    (now.trim() != base.trim()).then_some(now)
}

fn base_of(entry: &Entry) -> Base {
    Base {
        pick: Some(Pick {
            project: entry.project_id,
            task: entry.task_id,
            task_title: entry.task_title.clone(),
        }),
        note: entry.note.clone(),
        start: entry.start,
        end: entry.end,
        start_text: String::new(),
        end_text: String::new(),
    }
}

fn clock(snap: &Snapshot, t: Timestamp) -> String {
    clock_time(t, snap.tz(), snap.settings.clock_24h)
}

// ---- the window ---------------------------------------------------------------

impl EntryPopup {
    pub fn show(&mut self, ctx: &egui::Context, snap: &Snapshot, now: Timestamp) -> Outcome {
        let t = style::tokens(ctx.theme() == egui::Theme::Dark);
        let mut outcome = Outcome::Stay;
        let screen = ctx.content_rect();
        let anchor = match self.clear_of {
            Some(x) if x > screen.center().x => (Align2::LEFT_TOP, vec2(260.0, 110.0)),
            Some(_) => (Align2::RIGHT_TOP, vec2(-30.0, 110.0)),
            None => (Align2::CENTER_TOP, vec2(0.0, 110.0)),
        };
        let area = egui::Modal::default_area(Id::new("entry_popup")).anchor(anchor.0, anchor.1);
        let modal = egui::Modal::new(Id::new("entry_popup"))
            .area(area)
            .frame(Frame::window(&ctx.style_of(ctx.theme())).inner_margin(Margin::same(16)))
            .show(ctx, |ui| {
                ui.set_width(420.0);
                outcome = self.contents(ui, snap, now, &t);
            });
        if outcome == Outcome::Stay && modal.should_close() {
            outcome = Outcome::Close;
        }
        outcome
    }

    fn contents(
        &mut self,
        ui: &mut Ui,
        snap: &Snapshot,
        now: Timestamp,
        t: &style::Tokens,
    ) -> Outcome {
        let mut outcome = Outcome::Stay;
        let mut save = false;
        ui.horizontal(|ui| {
            let title = match (self.id, self.is_running()) {
                (None, _) => "New entry",
                (Some(_), true) => "Running timer",
                (Some(_), false) => "Edit entry",
            };
            ui.label(widgets::strong(title, 17.0));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(long_date(self.day, snap.today)).color(t.weak));
            });
        });
        ui.add_space(8.0);

        // The project and task: what's picked, and the search to change it.
        // The fields have fixed ids: the results list above some of them
        // comes and goes, and egui's automatic ids would change with it,
        // which drops the keyboard focus.
        let (label, color) = match &self.pick {
            Some(p) => {
                let project = snap.project(p.project);
                let name = project.map_or("?", |p| p.name.as_str());
                (
                    search::label(name, p.task_title.as_deref()),
                    project.map_or(t.weak, |p| project_color(p.color)),
                )
            }
            None => ("No project yet".to_owned(), t.faint),
        };
        ui.horizontal(|ui| {
            widgets::dot(ui, color);
            let text = if self.pick.is_some() {
                widgets::strong(label, 15.0).color(t.text)
            } else {
                RichText::new(label).color(t.weak)
            };
            ui.add(egui::Label::new(text).truncate());
        });
        let search_id = Id::new("entry_popup_search");
        // ↑ and ↓ move through the results while the search has the keyboard.
        let (up, down) = if ui.memory(|m| m.has_focus(search_id)) {
            ui.input_mut(|i| {
                (
                    i.consume_key(Modifiers::NONE, Key::ArrowUp),
                    i.consume_key(Modifiers::NONE, Key::ArrowDown),
                )
            })
        } else {
            (false, false)
        };
        let hint = if self.pick.is_some() {
            "Change project or task"
        } else {
            "Search projects and tasks"
        };
        let search = ui.add(
            TextEdit::singleline(&mut self.query)
                .id(search_id)
                .hint_text(RichText::new(hint).color(t.weak))
                .desired_width(f32::INFINITY),
        );
        if search.changed() {
            self.selected = 0;
            self.error = None;
        }
        let searching = search.has_focus() || !self.query.is_empty();
        let enter_in_search = search.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        let mut picked: Option<Item> = None;
        let mut create: Option<String> = None;
        if searching || enter_in_search {
            match search::offer(&self.items, &self.query) {
                Offer::Matches(matches) => {
                    let shown = matches.len().min(RESULTS);
                    if down {
                        self.selected = (self.selected + 1).min(shown.saturating_sub(1));
                    }
                    if up {
                        self.selected = self.selected.saturating_sub(1);
                    }
                    self.selected = self.selected.min(shown.saturating_sub(1));
                    for (i, item) in matches.iter().take(RESULTS).enumerate() {
                        // A task shows under its project's row, or with its
                        // project's name when that row isn't in the list.
                        let under = matches[..i]
                            .iter()
                            .any(|m| m.project == item.project && m.task.is_none());
                        let row = result_row(ui, snap, item, under, i == self.selected, t);
                        if row.clicked() {
                            picked = Some((*item).clone());
                        }
                    }
                    if matches.len() > RESULTS {
                        ui.label(
                            RichText::new(format!(
                                "{} more: type to narrow",
                                matches.len() - RESULTS
                            ))
                            .color(t.weak)
                            .size(12.0),
                        );
                    }
                    if enter_in_search && picked.is_none() {
                        match matches.get(self.selected) {
                            // Enter on an empty search with a pick: save.
                            Some(_) if self.query.trim().is_empty() && self.pick.is_some() => {
                                save = true;
                            }
                            Some(item) => picked = Some((*item).clone()),
                            None => {}
                        }
                    }
                }
                Offer::Create(name) => {
                    let row = ui.add(
                        egui::Button::selectable(
                            true,
                            format!("Create project \u{201c}{name}\u{201d}"),
                        )
                        .min_size(vec2(ui.available_width(), 24.0)),
                    );
                    if row.clicked() || enter_in_search {
                        create = Some(name);
                    }
                }
            }
        }
        if let Some(item) = picked {
            self.pick_item(&item);
            self.focus = Some(Field::Note);
        }
        if let Some(name) = create {
            outcome = Outcome::CreateProject(name);
        }
        if self.focus == Some(Field::Search) {
            search.request_focus();
            self.focus = None;
        }
        ui.add_space(8.0);

        // The note, and the times.
        ui.label(RichText::new("Note").color(t.weak).size(12.0));
        let note = ui.add(
            TextEdit::singleline(&mut self.note)
                .id(Id::new("entry_popup_note"))
                .hint_text(RichText::new("What you did (optional)").color(t.weak))
                .desired_width(f32::INFINITY),
        );
        if self.focus == Some(Field::Note) {
            note.request_focus();
            self.focus = None;
        }
        let enter =
            |r: &egui::Response| r.lost_focus() && r.ctx.input(|i| i.key_pressed(Key::Enter));
        save |= enter(&note);
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Start").color(t.weak));
            let start = ui.add(
                TextEdit::singleline(&mut self.start_text)
                    .id(Id::new("entry_popup_start"))
                    .desired_width(76.0),
            );
            save |= enter(&start);
            ui.add_space(8.0);
            ui.label(RichText::new("End").color(t.weak));
            if self.is_running() {
                ui.add_enabled(
                    false,
                    TextEdit::singleline(&mut "now".to_owned()).desired_width(76.0),
                )
                .on_disabled_hover_text("The running timer ends when you stop it.");
            } else {
                let end = ui.add(
                    TextEdit::singleline(&mut self.end_text)
                        .id(Id::new("entry_popup_end"))
                        .desired_width(76.0),
                );
                save |= enter(&end);
            }
            if let Some(secs) = self.length(snap, now) {
                ui.add_space(8.0);
                ui.label(RichText::new(format_hm(secs)).color(t.weak));
            }
        });
        if let Some(error) = &self.error {
            ui.add_space(6.0);
            ui.label(RichText::new(error).color(t.danger));
        }
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            if ui.button(widgets::strong("Save", 14.0)).clicked() {
                save = true;
            }
            if ui.button("Cancel").clicked() {
                outcome = Outcome::Close;
            }
            if let Some(id) = self.id {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let delete = ui
                        .button(RichText::new("Delete").color(t.danger))
                        .on_hover_text("Delete this entry (Ctrl+Z undoes it)");
                    if delete.clicked() {
                        outcome = Outcome::Delete(id);
                    }
                });
            }
        });
        // Enter with nothing taking the keyboard saves too.
        if !save
            && outcome == Outcome::Stay
            && ui.memory(|m| m.focused()).is_none()
            && !enter_in_search
            && ui.input(|i| i.key_pressed(Key::Enter))
        {
            save = true;
        }
        if save && outcome == Outcome::Stay {
            match self.save(snap) {
                Ok(action) => outcome = Outcome::Save(action),
                Err(e) => self.error = Some(e),
            }
        }
        outcome
    }
}

/// One search result: the project's dot and `Project › Task`.
fn result_row(
    ui: &mut Ui,
    snap: &Snapshot,
    item: &Item,
    under_project: bool,
    selected: bool,
    t: &style::Tokens,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let v = ui.visuals();
        if selected {
            ui.painter().rect_filled(rect, 5.0, v.selection.bg_fill);
        } else if response.hovered() {
            ui.painter()
                .rect_filled(rect, 5.0, v.widgets.hovered.weak_bg_fill);
        }
        let color = snap
            .project(item.project)
            .map_or(t.weak, |p| project_color(p.color));
        let x = rect.left() + if under_project { 22.0 } else { 8.0 };
        widgets::dot_at(ui, pos2(x + 4.0, rect.center().y), color);
        let text_rect = egui::Rect::from_min_max(
            pos2(x + 16.0, rect.top()),
            pos2(rect.right() - 6.0, rect.bottom()),
        );
        // A project in the semibold face, its tasks indented under it.
        let (text, font) = match &item.task_title {
            Some(task) if under_project => (task.clone(), FontId::proportional(14.0)),
            Some(task) => (
                search::label(&item.project_name, Some(task)),
                FontId::proportional(14.0),
            ),
            None => (
                item.project_name.clone(),
                FontId::new(14.0, style::strong()),
            ),
        };
        widgets::clipped_text(ui, text_rect, &text, font, t.text);
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cook_core::Db;
    use cook_core::jiff::tz::TimeZone;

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

    fn db() -> Db {
        let mut db = Db::open_in_memory().unwrap();
        db.set_time_zone(cet());
        db.set_clock(Some(at("2026-11-25T15:00")));
        db
    }

    #[test]
    fn a_new_entry_needs_a_project_and_picking_a_task_picks_its_project() {
        let mut db = db();
        let web = db.create_project("Webapp").unwrap();
        let login = db.create_task(web.id, "Fix login", None).unwrap();
        db.create_project("Thesis").unwrap();
        let snap = Snapshot::load(&db).unwrap();
        let tasks = db.open_tasks().unwrap();
        let mut p = EntryPopup::new_entry(
            &snap,
            &tasks,
            at("2026-11-25T09:00"),
            at("2026-11-25T10:30"),
        );
        assert_eq!(
            p.new_span(),
            Some((at("2026-11-25T09:00"), at("2026-11-25T10:30")))
        );
        assert_eq!(
            (p.start_text.as_str(), p.end_text.as_str()),
            ("09:00", "10:30")
        );
        assert_eq!(p.save(&snap).unwrap_err(), "Pick a project.");
        p.query = "web log".into();
        let Offer::Matches(m) = p.offer() else {
            panic!()
        };
        let item = m[0].clone();
        p.pick_item(&item);
        assert!(p.query.is_empty());
        p.note = "repro".into();
        assert_eq!(
            p.save(&snap).unwrap(),
            Action::AddEntry(EntryInput {
                project_id: web.id,
                task_id: Some(login.id),
                start: at("2026-11-25T09:00"),
                end: Some(at("2026-11-25T10:30")),
                note: "repro".into(),
            })
        );
        p.query = "Garden".into();
        assert_eq!(p.offer(), Offer::Create("Garden".into()));
    }

    #[test]
    fn editing_keeps_untouched_times_exact_and_reads_typed_ones() {
        let mut db = db();
        let web = db.create_project("Webapp").unwrap();
        let e = db
            .add_entry(&EntryInput {
                project_id: web.id,
                task_id: None,
                start: at("2026-11-24T22:03:27"),
                end: Some(at("2026-11-25T00:41:05")),
                note: "late".into(),
            })
            .unwrap();
        let snap = Snapshot::load(&db).unwrap();
        let mut p = EntryPopup::edit(&snap, &[], &e);
        assert_eq!(p.new_span(), None);
        assert_eq!(
            (p.start_text.as_str(), p.end_text.as_str()),
            ("22:03", "00:41")
        );
        let Action::UpdateEntry(id, input) = p.save(&snap).unwrap() else {
            panic!()
        };
        assert_eq!((id, input.start, input.end), (e.id, e.start, e.end));
        // A typed end before the start is the next day.
        p.end_text = "1:15".into();
        let input = p.input(&snap).unwrap();
        assert_eq!(input.end, Some(at("2026-11-25T01:15")));
        assert_eq!(input.start, e.start);
        p.start_text = "25:00".into();
        assert_eq!(
            p.save(&snap).unwrap_err(),
            "\u{201c}25:00\u{201d} isn't a time. Type it like 9:30."
        );
    }

    #[test]
    fn the_running_entry_has_no_end_and_untouched_fields_follow_the_database() {
        let mut db = db();
        let web = db.create_project("Webapp").unwrap();
        db.set_clock(Some(at("2026-11-25T14:00")));
        let running = db.start(web.id, None, "").unwrap().entry;
        db.set_clock(Some(at("2026-11-25T15:00")));
        let snap = Snapshot::load(&db).unwrap();
        let mut p = EntryPopup::edit(&snap, &[], &running);
        assert!(p.is_running());
        p.start_text = "13:30".into();
        assert_eq!(p.input(&snap).unwrap().end, None);

        // The tray stops it, and someone types a note elsewhere: the start
        // stays as typed, the rest follows.
        db.set_note(running.id, "from the switcher").unwrap();
        db.stop().unwrap();
        let now = db.entry(running.id).unwrap();
        assert!(p.refresh(&snap, Some(&now)));
        assert!(!p.is_running());
        assert_eq!(p.note, "from the switcher");
        assert_eq!(
            (p.start_text.as_str(), p.end_text.as_str()),
            ("13:30", "15:00")
        );
        let input = p.input(&snap).unwrap();
        assert_eq!(
            (input.start, input.end),
            (at("2026-11-25T13:30"), Some(at("2026-11-25T15:00")))
        );
        // Deleted elsewhere: the popup closes.
        assert!(!p.refresh(&snap, None));
    }
}
