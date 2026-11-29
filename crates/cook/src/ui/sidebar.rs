//! The sidebar (SPEC.md 4.4): the running timer with its note and a stop
//! button, the Day, Week and Stats links, then the projects with their hours
//! this week in the order the user dragged them into, "+ New project", and
//! the archived projects in a collapsed group. Settings sits at the bottom
//! (step 7, Decision 1).

use std::time::Instant;

use cook_core::jiff::Timestamp;
use cook_core::{EntryId, Project, ProjectId, format_hm};
use eframe::egui::{
    Align, Align2, CursorIcon, FontId, Layout, Rect, Response, RichText, ScrollArea, Sense, Stroke,
    TextEdit, Ui, pos2, vec2,
};

use super::{
    data::{Action, Draft, Snapshot, elapsed, insertion_index, move_item},
    main_window::{Out, View},
    style::{self, project_color},
    widgets::{self, Edit, Icon, LineEdit},
};

#[derive(Default)]
pub struct SidebarState {
    pub new_project: Option<LineEdit>,
    /// The project row being dragged, by its index in the active list.
    drag: Option<usize>,
    archived_open: bool,
}

const ROW: f32 = 26.0;

pub fn show(
    ui: &mut Ui,
    snap: &Snapshot,
    now: Timestamp,
    view: View,
    note: &mut Option<Draft<EntryId>>,
    state: &mut SidebarState,
    out: &mut Out,
) {
    let t = style::tokens(ui.visuals().dark_mode);
    ui.add_space(10.0);
    timer(ui, snap, now, note, out);
    ui.add_space(6.0);
    ui.separator();

    for (label, target, key) in [
        ("Day", View::Day(snap.today), "Ctrl+1"),
        ("Week", View::Week(snap.week.first), "Ctrl+2"),
        ("Stats", View::Stats, "Ctrl+3"),
    ] {
        let selected = std::mem::discriminant(&view) == std::mem::discriminant(&target);
        let response = nav_row(ui, label, key, selected);
        if response.clicked() {
            out.go = Some(target);
        }
    }
    ui.separator();

    // Settings at the bottom; the projects scroll above it.
    let bottom = ROW + 14.0;
    ScrollArea::vertical()
        .auto_shrink([false, true])
        .max_height((ui.available_height() - bottom).max(ROW))
        .show(ui, |ui| {
            projects(ui, snap, now, view, state, out);
            ui.add_space(2.0);
            match &mut state.new_project {
                Some(edit) => match edit.show(ui, "Project name", ui.available_width()) {
                    Edit::Commit => {
                        let name = edit.text.trim().to_owned();
                        if !name.is_empty() {
                            out.actions.push(Action::CreateProject(name));
                        }
                        state.new_project = None;
                    }
                    Edit::Cancel => state.new_project = None,
                    Edit::Typing => {}
                },
                None => {
                    if plain_row(ui, Some(Icon::Plus), "New project", t.weak, "Ctrl+N").clicked() {
                        state.new_project = Some(LineEdit::new(""));
                    }
                }
            }
            archived(ui, snap, view, state, out);
        });
    ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
        ui.add_space(8.0);
        if nav_row(ui, "Settings", "", view == View::Settings).clicked() {
            out.go = Some(View::Settings);
        }
    });
}

/// The running timer, or Resume when stopped.
fn timer(
    ui: &mut Ui,
    snap: &Snapshot,
    now: Timestamp,
    note: &mut Option<Draft<EntryId>>,
    out: &mut Out,
) {
    let t = style::tokens(ui.visuals().dark_mode);
    let Some(running) = &snap.running else {
        ui.label(RichText::new("No timer running").color(t.weak));
        if let Some(last) = &snap.resume
            && let Some(project) = snap.project(last.project_id)
        {
            let name = match &last.task_title {
                Some(task) => format!("Resume {} › {task}", project.name),
                None => format!("Resume {}", project.name),
            };
            if plain_row(ui, Some(Icon::Play), &name, t.text, "").clicked() {
                out.actions.push(Action::Resume);
            }
        }
        return;
    };
    let project = snap.project(running.project);
    let (name, color) =
        project.map_or(("?", t.weak), |p| (p.name.as_str(), project_color(p.color)));
    ui.horizontal(|ui| {
        widgets::dot(ui, color);
        let name = ui.add(
            eframe::egui::Label::new(widgets::strong(name, 15.0))
                .truncate()
                .sense(Sense::click()),
        );
        if name.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            out.go = Some(View::Project(running.project));
        }
    });
    if let Some(task) = &running.task_title {
        ui.add(eframe::egui::Label::new(RichText::new(task).color(t.weak)).truncate());
    }
    ui.horizontal(|ui| {
        match running.idle_since {
            Some(from) => {
                let text = crate::idle::idle_since(from, snap.tz(), snap.settings.clock_24h);
                ui.label(RichText::new(text).color(t.warn).size(15.0));
            }
            None => {
                let secs = now.as_second() - running.start.as_second();
                ui.label(widgets::strong(elapsed(secs), 22.0));
            }
        }
        ui.with_layout(
            eframe::egui::Layout::right_to_left(eframe::egui::Align::Center),
            |ui| {
                if widgets::icon_button(ui, Icon::Stop, Some(t.danger), "Stop the timer").clicked()
                {
                    out.actions.push(Action::Stop);
                }
            },
        );
    });
    if let Some(draft) = note.as_mut().filter(|d| d.key == running.entry) {
        let response = ui.add(
            TextEdit::singleline(&mut draft.text)
                .hint_text(RichText::new("Add a note").color(t.weak))
                .background_color(t.faint)
                .desired_width(f32::INFINITY),
        );
        if response.changed() {
            draft.edited(Instant::now());
        }
        if response.lost_focus() {
            out.flush_note = true;
        }
    }
}

fn projects(
    ui: &mut Ui,
    snap: &Snapshot,
    now: Timestamp,
    view: View,
    state: &mut SidebarState,
    out: &mut Out,
) {
    let t = style::tokens(ui.visuals().dark_mode);
    let active: Vec<&Project> = snap.active().collect();
    let mut rects = Vec::with_capacity(active.len());
    let mut dropped = false;
    for (i, p) in active.iter().enumerate() {
        let running = snap.running.as_ref().is_some_and(|r| r.project == p.id);
        let secs = snap.week_secs(p.id, now);
        let hours = if secs >= 60 {
            format_hm(secs)
        } else {
            String::new()
        };
        let selected = view == View::Project(p.id);
        let response = project_row(ui, p, &hours, selected, running, false);
        if response.drag_started() {
            state.drag = Some(i);
        }
        if response.drag_stopped() {
            dropped = true;
        }
        if response.clicked() {
            out.go = Some(View::Project(p.id));
        }
        response.context_menu(|ui| {
            if !running && ui.button("Start timer").clicked() {
                out.actions.push(Action::Start {
                    project: p.id,
                    task: None,
                });
                ui.close();
            }
            if ui.button("Archive").clicked() {
                out.actions.push(Action::Archive(p.id));
                ui.close();
            }
        });
        rects.push(response.rect);
    }

    // Dragging: a line where the project would land, and the new order on release.
    let Some(from) = state.drag else { return };
    let middles: Vec<f32> = rects.iter().map(|r| r.center().y).collect();
    let pointer = ui.ctx().pointer_latest_pos();
    if let (Some(pointer), Some(first), Some(last)) = (pointer, rects.first(), rects.last()) {
        let at = insertion_index(&middles, pointer.y);
        if dropped {
            let mut ids: Vec<ProjectId> = active.iter().map(|p| p.id).collect();
            if move_item(&mut ids, from, at) {
                out.actions.push(Action::ReorderProjects(ids));
            }
        } else {
            let y = rects.get(at).map_or(last.bottom(), Rect::top);
            ui.painter()
                .hline(first.x_range(), y, Stroke::new(2.0, t.accent));
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        }
    }
    if dropped || !ui.input(|i| i.pointer.any_down()) {
        state.drag = None;
    }
}

fn archived(ui: &mut Ui, snap: &Snapshot, view: View, state: &mut SidebarState, out: &mut Out) {
    let t = style::tokens(ui.visuals().dark_mode);
    let archived: Vec<&Project> = snap.archived().collect();
    if archived.is_empty() {
        return;
    }
    // Showing an archived project's page: show where it is, too.
    if let View::Project(id) = view
        && archived.iter().any(|p| p.id == id)
    {
        state.archived_open = true;
    }
    let icon = if state.archived_open {
        Icon::Down
    } else {
        Icon::Right
    };
    let label = format!("Archived ({})", archived.len());
    if plain_row(ui, Some(icon), &label, t.weak, "").clicked() {
        state.archived_open = !state.archived_open;
    }
    if !state.archived_open {
        return;
    }
    for p in archived {
        let selected = view == View::Project(p.id);
        let response = project_row(ui, p, "", selected, false, true);
        if response.clicked() {
            out.go = Some(View::Project(p.id));
        }
        response.context_menu(|ui| {
            if ui.button("Unarchive").clicked() {
                out.actions.push(Action::Unarchive(p.id));
                ui.close();
            }
            if ui.button("Delete…").clicked() {
                out.ask_delete = Some(p.id);
                ui.close();
            }
        });
    }
}

/// A project: its dot, its name and its hours this week.
fn project_row(
    ui: &mut Ui,
    p: &Project,
    hours: &str,
    selected: bool,
    running: bool,
    archived: bool,
) -> Response {
    let t = style::tokens(ui.visuals().dark_mode);
    let sense = if archived {
        Sense::click()
    } else {
        Sense::click_and_drag()
    };
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), sense);
    if ui.is_rect_visible(rect) {
        row_background(ui, rect, &response, selected);
        let color = project_color(p.color);
        widgets::dot_at(ui, pos2(rect.left() + 11.0, rect.center().y), color);
        let font = FontId::proportional(14.0);
        let hours_width = if hours.is_empty() {
            0.0
        } else {
            let color = if running { t.accent } else { t.weak };
            let galley = ui
                .painter()
                .layout_no_wrap(hours.to_owned(), font.clone(), color);
            let w = galley.size().x;
            let pos = pos2(
                rect.right() - 8.0 - w,
                rect.center().y - galley.size().y / 2.0,
            );
            ui.painter().galley(pos, galley, color);
            w + 12.0
        };
        let name_rect = Rect::from_min_max(
            pos2(rect.left() + 24.0, rect.top()),
            pos2(rect.right() - 8.0 - hours_width, rect.bottom()),
        );
        let color = if archived { t.weak } else { t.text };
        widgets::clipped_text(ui, name_rect, &p.name, font, color);
    }
    response
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text_at_pointer(&p.name)
}

fn nav_row(ui: &mut Ui, label: &str, key: &str, selected: bool) -> Response {
    let t = style::tokens(ui.visuals().dark_mode);
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
    #[cfg(any(debug_assertions, feature = "tour"))]
    super::tour::note_spot(ui.ctx(), label, rect.center());
    if ui.is_rect_visible(rect) {
        row_background(ui, rect, &response, selected);
        let p = ui.painter();
        p.text(
            pos2(rect.left() + 10.0, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(14.0),
            t.text,
        );
        if response.hovered() {
            p.text(
                pos2(rect.right() - 8.0, rect.center().y),
                Align2::RIGHT_CENTER,
                key,
                FontId::proportional(12.0),
                t.weak,
            );
        }
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// "+ New project", "Resume …", "▸ Archived".
fn plain_row(
    ui: &mut Ui,
    icon: Option<Icon>,
    label: &str,
    color: eframe::egui::Color32,
    key: &str,
) -> Response {
    let t = style::tokens(ui.visuals().dark_mode);
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
    if ui.is_rect_visible(rect) {
        row_background(ui, rect, &response, false);
        if let Some(icon) = icon {
            let r =
                Rect::from_center_size(pos2(rect.left() + 11.0, rect.center().y), vec2(20.0, 20.0));
            widgets::paint_icon(ui, r, icon, color);
        }
        let text_rect = Rect::from_min_max(
            pos2(rect.left() + 24.0, rect.top()),
            pos2(
                rect.right() - if key.is_empty() { 8.0 } else { 60.0 },
                rect.bottom(),
            ),
        );
        widgets::clipped_text(ui, text_rect, label, FontId::proportional(14.0), color);
        if response.hovered() && !key.is_empty() {
            ui.painter().text(
                pos2(rect.right() - 8.0, rect.center().y),
                Align2::RIGHT_CENTER,
                key,
                FontId::proportional(12.0),
                t.weak,
            );
        }
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

fn row_background(ui: &Ui, rect: Rect, response: &Response, selected: bool) {
    let v = ui.visuals();
    let fill = if selected {
        v.selection.bg_fill
    } else if response.hovered() || response.dragged() {
        v.widgets.hovered.weak_bg_fill
    } else {
        return;
    };
    ui.painter().rect_filled(rect, 5.0, fill);
}

/// The width the sidebar gets.
pub const WIDTH: f32 = 230.0;
