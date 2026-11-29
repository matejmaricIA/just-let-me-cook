//! A project's page (SPEC.md 4.7): the header with its name, color and
//! hours, a menu to rename, recolor, archive or delete it, and the Notes,
//! Tasks and Log tabs.

use std::time::Instant;

use cook_core::jiff::Timestamp;
use cook_core::{Project, ProjectId, Task, TaskId, format_hm, parse_duration};
use eframe::egui::{
    self, Align, Align2, CursorIcon, FontId, Key, Layout, Rect, RichText, ScrollArea, Sense,
    Stroke, TextEdit, Ui, pos2, vec2,
};

use super::{
    data::{
        Action, Draft, LogData, LogRow, ProjectData, Snapshot, insertion_index, move_item,
        short_date, spent_text,
    },
    main_window::Out,
    markdown,
    style::{self, PALETTE, project_color},
    widgets::{self, Edit, Icon, LineEdit},
};
use crate::idle::clock_time;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    Notes,
    #[default]
    Tasks,
    Log,
}

#[derive(Default)]
pub struct PageState {
    pub tab: Tab,
    rename: Option<LineEdit>,
    pub new_task: String,
    pub new_estimate: String,
    /// Put the keyboard in the new-task field (`Ctrl+N` on the Tasks tab).
    pub focus_new_task: bool,
    rename_task: Option<(TaskId, LineEdit)>,
    estimate: Option<(TaskId, LineEdit)>,
    /// The open task being dragged, by its index among the open tasks.
    drag: Option<usize>,
    done_open: bool,
}

impl PageState {
    /// A different project is shown: drop edits that belong to the old one.
    pub fn switched(&mut self) {
        self.rename = None;
        self.rename_task = None;
        self.estimate = None;
        self.drag = None;
        self.new_task.clear();
        self.new_estimate.clear();
    }
}

#[allow(clippy::too_many_arguments)]
pub fn show(
    ui: &mut Ui,
    snap: &Snapshot,
    project: &Project,
    data: &ProjectData,
    notes: &mut Draft<ProjectId>,
    log: Option<&LogData>,
    state: &mut PageState,
    now: Timestamp,
    out: &mut Out,
) {
    header(ui, snap, project, data, state, now, out);
    ui.add_space(6.0);
    if project.is_archived() {
        let t = style::tokens(ui.visuals().dark_mode);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Archived. Its time still counts in Stats.").color(t.weak));
            if ui.button("Unarchive").clicked() {
                out.actions.push(Action::Unarchive(project.id));
            }
            if ui.button("Delete…").clicked() {
                out.ask_delete = Some(project.id);
            }
        });
        ui.add_space(4.0);
    }
    tabs(ui, state);
    ui.add_space(8.0);
    match state.tab {
        Tab::Notes => notes_tab(ui, notes),
        Tab::Tasks => tasks_tab(ui, snap, project, data, state, now, out),
        Tab::Log => match log {
            Some(log) if log.project == project.id => log_tab(ui, snap, log, now, out),
            _ => {
                ui.spinner();
            }
        },
    }
}

fn header(
    ui: &mut Ui,
    snap: &Snapshot,
    project: &Project,
    data: &ProjectData,
    state: &mut PageState,
    now: Timestamp,
    out: &mut Out,
) {
    let t = style::tokens(ui.visuals().dark_mode);
    let (week, all) = data.totals(snap, now);
    let running_here = snap
        .running
        .as_ref()
        .is_some_and(|r| r.project == project.id && r.task.is_none());
    ui.horizontal(|ui| {
        let (dot_rect, dot) = ui.allocate_exact_size(vec2(18.0, 28.0), Sense::click());
        ui.painter()
            .circle_filled(dot_rect.center(), 7.0, project_color(project.color));
        let dot = dot
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text("Change the color");
        egui::Popup::menu(&dot).show(|ui| color_grid(ui, project, out));

        match &mut state.rename {
            Some(edit) => match edit.show(ui, "Project name", 320.0) {
                Edit::Commit => {
                    let name = edit.text.trim().to_owned();
                    if !name.is_empty() && name != project.name {
                        out.actions.push(Action::RenameProject(project.id, name));
                    }
                    state.rename = None;
                }
                Edit::Cancel => state.rename = None,
                Edit::Typing => {}
            },
            None => {
                let name = ui
                    .add(
                        egui::Label::new(widgets::strong(&project.name, 21.0))
                            .sense(Sense::click()),
                    )
                    .on_hover_text("Double-click to rename");
                if name.double_clicked() {
                    state.rename = Some(LineEdit::new(project.name.clone()));
                }
            }
        }

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let more = widgets::icon_button(ui, Icon::More, None, "More");
            egui::Popup::menu(&more).show(|ui| {
                ui.set_min_width(150.0);
                if ui.button("Rename").clicked() {
                    state.rename = Some(LineEdit::new(project.name.clone()));
                    ui.close();
                }
                ui.menu_button("Color", |ui| color_grid(ui, project, out));
                ui.separator();
                if project.is_archived() {
                    if ui.button("Unarchive").clicked() {
                        out.actions.push(Action::Unarchive(project.id));
                        ui.close();
                    }
                    if ui.button("Delete…").clicked() {
                        out.ask_delete = Some(project.id);
                        ui.close();
                    }
                } else if ui.button("Archive").clicked() {
                    out.actions.push(Action::Archive(project.id));
                    ui.close();
                }
            });
            if !project.is_archived() {
                if running_here {
                    if ui.button(RichText::new("Stop").color(t.danger)).clicked() {
                        out.actions.push(Action::Stop);
                    }
                } else if ui
                    .button("Start")
                    .on_hover_text("Start a timer on this project")
                    .clicked()
                {
                    out.actions.push(Action::Start {
                        project: project.id,
                        task: None,
                    });
                }
            }
            ui.add_space(8.0);
            ui.label(
                RichText::new(format!("{} week · {} all", format_hm(week), format_hm(all)))
                    .color(t.weak),
            );
        });
    });
}

fn color_grid(ui: &mut Ui, project: &Project, out: &mut Out) {
    egui::Grid::new("colors")
        .spacing(vec2(4.0, 4.0))
        .min_col_width(24.0)
        .show(ui, |ui| {
            for (i, color) in PALETTE.iter().enumerate() {
                let (rect, response) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());
                ui.painter().circle_filled(rect.center(), 9.0, *color);
                if i == usize::from(project.color) {
                    ui.painter().circle_stroke(
                        rect.center(),
                        11.0,
                        Stroke::new(1.5, ui.visuals().text_color()),
                    );
                } else if response.hovered() {
                    ui.painter().circle_stroke(
                        rect.center(),
                        11.0,
                        Stroke::new(1.0, ui.visuals().weak_text_color()),
                    );
                }
                if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    if i != usize::from(project.color) {
                        out.actions.push(Action::SetColor(project.id, i as u8));
                    }
                    ui.close();
                }
                if i % 6 == 5 {
                    ui.end_row();
                }
            }
        });
}

fn tabs(ui: &mut Ui, state: &mut PageState) {
    let t = style::tokens(ui.visuals().dark_mode);
    ui.horizontal(|ui| {
        for (tab, label) in [
            (Tab::Notes, "Notes"),
            (Tab::Tasks, "Tasks"),
            (Tab::Log, "Log"),
        ] {
            let selected = state.tab == tab;
            let text = if selected {
                widgets::strong(label, 14.0)
            } else {
                RichText::new(label).color(t.weak)
            };
            let response = ui.add(egui::Label::new(text).sense(Sense::click()));
            if selected {
                let r = response.rect;
                ui.painter()
                    .hline(r.x_range(), r.bottom() + 3.0, Stroke::new(2.0, t.accent));
            }
            if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                state.tab = tab;
            }
            ui.add_space(10.0);
        }
    });
    let y = ui.cursor().top() + 1.0;
    ui.painter()
        .hline(ui.max_rect().x_range(), y, Stroke::new(1.0, t.faint));
}

// ---- Notes ------------------------------------------------------------------------

fn notes_tab(ui: &mut Ui, notes: &mut Draft<ProjectId>) {
    let t = style::tokens(ui.visuals().dark_mode);
    let look = markdown::Look {
        size: 14.0,
        text: t.text,
        weak: t.weak,
        accent: t.accent,
        strong_family: style::strong(),
    };
    let mut layouter = |ui: &Ui, text: &dyn egui::TextBuffer, wrap_width: f32| {
        ui.painter()
            .layout_job(markdown::layout_job(text.as_str(), &look, wrap_width))
    };
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        let response = ui.add(
            TextEdit::multiline(&mut notes.text)
                .hint_text(
                    RichText::new(
                        "Notes for this project. # headings, - lists and [ ] checkboxes \
                         are highlighted. They save as you type.",
                    )
                    .color(t.weak),
                )
                .desired_width(f32::INFINITY)
                .desired_rows(24)
                .frame(egui::Frame::new())
                .layouter(&mut layouter),
        );
        if response.changed() {
            notes.edited(Instant::now());
        }
    });
}

// ---- Tasks ------------------------------------------------------------------------

const TASK_ROW: f32 = 30.0;

fn tasks_tab(
    ui: &mut Ui,
    snap: &Snapshot,
    project: &Project,
    data: &ProjectData,
    state: &mut PageState,
    now: Timestamp,
    out: &mut Out,
) {
    let t = style::tokens(ui.visuals().dark_mode);
    if !project.is_archived() {
        new_task_row(ui, project.id, state, out);
        ui.add_space(6.0);
    }
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        let open: Vec<&Task> = data.open_tasks().collect();
        if open.is_empty() {
            ui.label(RichText::new("No open tasks.").color(t.weak));
        }
        let mut rects = Vec::with_capacity(open.len());
        let mut dropped = false;
        for (i, task) in open.iter().enumerate() {
            let grip = task_row(ui, snap, project, data, task, state, now, out);
            if let Some(grip) = grip {
                if grip.drag_started() {
                    state.drag = Some(i);
                }
                if grip.drag_stopped() {
                    dropped = true;
                }
                rects.push(grip.rect.with_max_x(ui.max_rect().right()));
            }
        }
        if let Some(from) = state.drag {
            let middles: Vec<f32> = rects.iter().map(|r| r.center().y).collect();
            if let (Some(pointer), Some(first), Some(last)) =
                (ui.ctx().pointer_latest_pos(), rects.first(), rects.last())
            {
                let at = insertion_index(&middles, pointer.y);
                if dropped {
                    let mut ids: Vec<TaskId> = open.iter().map(|t| t.id).collect();
                    if move_item(&mut ids, from, at) {
                        out.actions.push(Action::ReorderTasks(ids));
                    }
                } else {
                    let y = rects.get(at).map_or(last.bottom(), |r| r.top());
                    ui.painter().hline(
                        first.left()..=ui.max_rect().right(),
                        y,
                        Stroke::new(2.0, t.accent),
                    );
                    ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                }
            }
            if dropped || !ui.input(|i| i.pointer.any_down()) {
                state.drag = None;
            }
        }

        let done: Vec<&Task> = data.done_tasks().collect();
        if !done.is_empty() {
            ui.add_space(10.0);
            let label = format!("Done ({})", done.len());
            let icon = if state.done_open {
                Icon::Down
            } else {
                Icon::Right
            };
            let (rect, response) =
                ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::click());
            widgets::paint_icon(
                ui,
                Rect::from_center_size(pos2(rect.left() + 10.0, rect.center().y), vec2(20.0, 20.0)),
                icon,
                t.weak,
            );
            ui.painter().text(
                pos2(rect.left() + 24.0, rect.center().y),
                Align2::LEFT_CENTER,
                label,
                FontId::proportional(14.0),
                t.weak,
            );
            if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                state.done_open = !state.done_open;
            }
            if state.done_open {
                for task in done {
                    done_row(ui, snap, data, task, now, out);
                }
            }
        }
    });
}

fn new_task_row(ui: &mut Ui, project: ProjectId, state: &mut PageState, out: &mut Out) {
    let t = style::tokens(ui.visuals().dark_mode);
    ui.horizontal(|ui| {
        let estimate_width = 110.0;
        let title_width = (ui.available_width() - estimate_width - 50.0).max(120.0);
        let title = ui.add(
            TextEdit::singleline(&mut state.new_task)
                .hint_text(RichText::new("Add a task").color(t.weak))
                .desired_width(title_width),
        );
        if std::mem::take(&mut state.focus_new_task) {
            title.request_focus();
        }
        let estimate = ui
            .add(
                TextEdit::singleline(&mut state.new_estimate)
                    .hint_text(RichText::new("Estimate").color(t.weak))
                    .desired_width(estimate_width),
            )
            .on_hover_text("Optional: 90m, 1h30m or 1.5h");
        let enter = ui.input(|i| i.key_pressed(Key::Enter));
        let submitted = (title.lost_focus() || estimate.lost_focus()) && enter;
        let clicked = widgets::icon_button(ui, Icon::Plus, None, "Add the task").clicked();
        if submitted || clicked {
            let title_text = state.new_task.trim().to_owned();
            let estimate_text = state.new_estimate.trim();
            let estimate_secs = parse_duration(estimate_text);
            if title_text.is_empty() {
                // Nothing to add.
            } else if !estimate_text.is_empty() && estimate_secs.is_none() {
                out.message = Some(bad_estimate(estimate_text));
            } else {
                out.actions.push(Action::CreateTask {
                    project,
                    title: title_text,
                    estimate: estimate_secs,
                });
                state.new_task.clear();
                state.new_estimate.clear();
                // Keep typing the next one.
                state.focus_new_task = true;
            }
        }
    });
}

fn bad_estimate(text: &str) -> String {
    format!("\"{text}\" isn't an estimate. Type it like 90m, 1h30m or 1.5h.")
}

/// An open task. Returns the grip's response, for dragging.
#[allow(clippy::too_many_arguments)]
fn task_row(
    ui: &mut Ui,
    snap: &Snapshot,
    project: &Project,
    data: &ProjectData,
    task: &Task,
    state: &mut PageState,
    now: Timestamp,
    out: &mut Out,
) -> Option<egui::Response> {
    let t = style::tokens(ui.visuals().dark_mode);
    let running = snap
        .running
        .as_ref()
        .is_some_and(|r| r.task == Some(task.id));
    let archived = project.is_archived();
    let row = ui.horizontal(|ui| {
        ui.set_min_height(TASK_ROW);
        let (grip_rect, grip) = ui.allocate_exact_size(
            vec2(16.0, TASK_ROW),
            if archived {
                Sense::hover()
            } else {
                Sense::drag()
            },
        );
        if !archived && (grip.hovered() || grip.dragged()) {
            widgets::paint_icon(ui, grip_rect, Icon::Grip, t.weak);
        }
        let grip = grip.on_hover_cursor(CursorIcon::Grab);

        let mut done = false;
        if ui.checkbox(&mut done, "").on_hover_text("Done").changed() {
            out.actions.push(Action::SetDone(task.id, true));
        }

        let right = 3.0 * ui.spacing().interact_size.y + 120.0;
        let title_width = (ui.available_width() - right).max(60.0);
        match &mut state.rename_task {
            Some((id, edit)) if *id == task.id => match edit.show(ui, "Task", title_width) {
                Edit::Commit => {
                    let title = edit.text.trim().to_owned();
                    if !title.is_empty() && title != task.title {
                        out.actions.push(Action::RenameTask(task.id, title));
                    }
                    state.rename_task = None;
                }
                Edit::Cancel => state.rename_task = None,
                Edit::Typing => {}
            },
            _ => {
                let text = if running {
                    widgets::strong(&task.title, 14.0)
                } else {
                    RichText::new(&task.title)
                };
                let (rect, title) =
                    ui.allocate_exact_size(vec2(title_width, TASK_ROW), Sense::click());
                let color = if running { t.accent } else { t.text };
                let galley = egui::WidgetText::from(text).into_galley(
                    ui,
                    Some(egui::TextWrapMode::Truncate),
                    rect.width(),
                    egui::TextStyle::Body,
                );
                ui.painter().galley(
                    pos2(rect.left(), rect.center().y - galley.size().y / 2.0),
                    galley,
                    color,
                );
                if title.double_clicked() && !archived {
                    state.rename_task = Some((task.id, LineEdit::new(task.title.clone())));
                }
                title.on_hover_text(&task.title);
            }
        }

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let more = widgets::icon_button(ui, Icon::More, None, "More");
            egui::Popup::menu(&more).show(|ui| {
                ui.set_min_width(150.0);
                if ui.button("Rename").clicked() {
                    state.rename_task = Some((task.id, LineEdit::new(task.title.clone())));
                    ui.close();
                }
                if ui.button("Set estimate").clicked() {
                    state.estimate = Some((task.id, LineEdit::new(estimate_text(task))));
                    ui.close();
                }
                ui.separator();
                if ui.button("Delete…").clicked() {
                    out.ask_delete_task = Some(task.id);
                    ui.close();
                }
            });
            if !archived {
                if running {
                    if widgets::icon_button(ui, Icon::Stop, Some(t.danger), "Stop the timer")
                        .clicked()
                    {
                        out.actions.push(Action::Stop);
                    }
                } else if widgets::icon_button(
                    ui,
                    Icon::Play,
                    Some(t.accent),
                    "Start a timer on this task",
                )
                .clicked()
                {
                    out.actions.push(Action::Start {
                        project: project.id,
                        task: Some(task.id),
                    });
                }
            }
            estimate_cell(ui, snap, data, task, state, now, out);
        });
        grip
    });
    if running {
        let r = row.response.rect;
        ui.painter().rect_filled(
            Rect::from_min_size(
                pos2(r.left() - 6.0, r.top() + 4.0),
                vec2(3.0, r.height() - 8.0),
            ),
            1.5,
            t.accent,
        );
    }
    Some(row.inner)
}

/// `spent / estimate`, which opens the estimate for typing when clicked.
fn estimate_cell(
    ui: &mut Ui,
    snap: &Snapshot,
    data: &ProjectData,
    task: &Task,
    state: &mut PageState,
    now: Timestamp,
    out: &mut Out,
) {
    let t = style::tokens(ui.visuals().dark_mode);
    if let Some((id, edit)) = &mut state.estimate
        && *id == task.id
    {
        match edit.show(ui, "e.g. 1h30m", 100.0) {
            Edit::Commit => {
                let text = edit.text.trim().to_owned();
                if text.is_empty() {
                    if task.estimate_secs.is_some() {
                        out.actions.push(Action::SetEstimate(task.id, None));
                    }
                } else {
                    match parse_duration(&text) {
                        Some(secs) => {
                            if task.estimate_secs != Some(secs) {
                                out.actions.push(Action::SetEstimate(task.id, Some(secs)));
                            }
                        }
                        None => out.message = Some(bad_estimate(&text)),
                    }
                }
                state.estimate = None;
            }
            Edit::Cancel => state.estimate = None,
            Edit::Typing => {}
        }
        return;
    }
    let spent = data.spent(task, snap, now);
    let text = spent_text(spent, task.estimate_secs);
    let over = task.estimate_secs.is_some_and(|e| spent > e);
    let (label, color) = if text.is_empty() {
        ("add estimate".to_owned(), t.weak.gamma_multiply(0.7))
    } else {
        (text, if over { t.warn } else { t.weak })
    };
    let response = ui
        .add(egui::Label::new(RichText::new(label).color(color).size(13.0)).sense(Sense::click()))
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(if over {
            "Over the estimate. Click to change it."
        } else {
            "Click to set the estimate"
        });
    if response.clicked()
        && !snap
            .project(task.project_id)
            .is_some_and(Project::is_archived)
    {
        state.estimate = Some((task.id, LineEdit::new(estimate_text(task))));
    }
}

fn estimate_text(task: &Task) -> String {
    task.estimate_secs.map(format_hm).unwrap_or_default()
}

/// A done task: when it was finished and how long it took (SPEC.md 3).
fn done_row(
    ui: &mut Ui,
    snap: &Snapshot,
    data: &ProjectData,
    task: &Task,
    now: Timestamp,
    out: &mut Out,
) {
    let t = style::tokens(ui.visuals().dark_mode);
    ui.horizontal(|ui| {
        ui.set_min_height(TASK_ROW);
        ui.add_space(16.0 + ui.spacing().item_spacing.x);
        let mut done = true;
        if ui.checkbox(&mut done, "").on_hover_text("Reopen").changed() {
            out.actions.push(Action::SetDone(task.id, false));
        }
        let title_width = (ui.available_width() - 240.0).max(60.0);
        let (rect, _) = ui.allocate_exact_size(vec2(title_width, TASK_ROW), Sense::hover());
        let mut job = egui::text::LayoutJob::default();
        job.append(
            &task.title,
            0.0,
            egui::TextFormat {
                strikethrough: Stroke::new(1.0, t.weak),
                ..egui::TextFormat::simple(FontId::proportional(14.0), t.weak)
            },
        );
        job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width());
        let galley = ui.painter().layout_job(job);
        ui.painter().galley(
            pos2(rect.left(), rect.center().y - galley.size().y / 2.0),
            galley,
            t.weak,
        );

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let more = widgets::icon_button(ui, Icon::More, None, "More");
            egui::Popup::menu(&more).show(|ui| {
                if ui.button("Reopen").clicked() {
                    out.actions.push(Action::SetDone(task.id, false));
                    ui.close();
                }
                if ui.button("Delete…").clicked() {
                    out.ask_delete_task = Some(task.id);
                    ui.close();
                }
            });
            let spent = data.spent(task, snap, now);
            let finished = task
                .done_at
                .map(|d| short_date(snap.cal.date_of(d), snap.today))
                .unwrap_or_default();
            ui.label(RichText::new(format_hm(spent)).color(t.weak).size(13.0));
            ui.label(RichText::new(finished).color(t.weak).size(13.0));
        });
    });
}

// ---- Log ----------------------------------------------------------------------------

const LOG_ROW: f32 = 24.0;

fn log_tab(ui: &mut Ui, snap: &Snapshot, log: &LogData, now: Timestamp, out: &mut Out) {
    let t = style::tokens(ui.visuals().dark_mode);
    if log.rows.is_empty() {
        ui.label(RichText::new("No entries yet. They show up here, grouped by day.").color(t.weak));
        return;
    }
    let tz = snap.tz();
    let h24 = snap.settings.clock_24h;
    let total = log.rows.len();
    ScrollArea::vertical()
        .auto_shrink(false)
        .show_rows(ui, LOG_ROW, total, |ui, range| {
            if log.more && range.end + 40 >= total {
                out.load_more_log = true;
            }
            for row in &log.rows[range] {
                let (rect, response) =
                    ui.allocate_exact_size(vec2(ui.available_width(), LOG_ROW), Sense::hover());
                match *row {
                    LogRow::Day { date, secs } => {
                        let p = ui.painter();
                        p.text(
                            pos2(rect.left(), rect.bottom() - 4.0),
                            Align2::LEFT_BOTTOM,
                            super::data::long_date(date, snap.today),
                            FontId::new(14.0, style::strong()),
                            t.text,
                        );
                        p.text(
                            pos2(rect.right() - 6.0, rect.bottom() - 4.0),
                            Align2::RIGHT_BOTTOM,
                            format_hm(secs),
                            FontId::new(14.0, style::strong()),
                            t.text,
                        );
                    }
                    LogRow::Entry(i) => {
                        let e = &log.entries[i];
                        let start = clock_time(e.start, tz, h24);
                        let end = e
                            .end
                            .map_or_else(|| "now".to_owned(), |end| clock_time(end, tz, h24));
                        let p = ui.painter();
                        let font = FontId::proportional(13.5);
                        p.text(
                            pos2(rect.left() + 12.0, rect.center().y),
                            Align2::LEFT_CENTER,
                            format!("{start} – {end}"),
                            font.clone(),
                            t.weak,
                        );
                        let duration = format_hm(e.duration_secs(now));
                        p.text(
                            pos2(rect.right() - 6.0, rect.center().y),
                            Align2::RIGHT_CENTER,
                            duration,
                            font.clone(),
                            t.weak,
                        );
                        let mut job = egui::text::LayoutJob::default();
                        if let Some(task) = &e.task_title {
                            job.append(task, 0.0, egui::TextFormat::simple(font.clone(), t.text));
                        }
                        if !e.note.is_empty() {
                            let gap = if job.text.is_empty() { 0.0 } else { 10.0 };
                            job.append(
                                &e.note,
                                gap,
                                egui::TextFormat::simple(font.clone(), t.weak),
                            );
                        }
                        if job.text.is_empty() {
                            job.append(
                                "No task",
                                0.0,
                                egui::TextFormat::simple(font, t.weak.gamma_multiply(0.7)),
                            );
                        }
                        let text_rect = Rect::from_min_max(
                            pos2(rect.left() + 130.0, rect.top()),
                            pos2(rect.right() - 80.0, rect.bottom()),
                        );
                        job.wrap = egui::text::TextWrapping::truncate_at_width(text_rect.width());
                        let galley = ui.painter().layout_job(job);
                        ui.painter_at(text_rect).galley(
                            pos2(
                                text_rect.left(),
                                text_rect.center().y - galley.size().y / 2.0,
                            ),
                            galley,
                            t.text,
                        );
                        if !e.note.is_empty() {
                            response.on_hover_text(&e.note);
                        }
                    }
                }
            }
        });
}
