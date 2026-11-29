//! The Week view (SPEC.md 4.6): seven day columns with the entries as
//! blocks in their projects' colors, the day and week totals, and editing
//! by dragging. The rules (layout, snapping, how far a drag goes) are in
//! `week.rs`; this draws them and turns the pointer into drags.
//!
//! - Drag across empty space to make an entry; the entry popup asks what it
//!   was. Drag a block to move it, or its top or bottom edge to resize it.
//!   Times snap to 5 minutes; `Alt` gives exact minutes. `Esc` drops a drag.
//! - Click a block to select it and open the popup (`Delete` deletes the
//!   selected entry). The running entry grows with the clock; its start
//!   can be dragged, its end can't.
//! - `←` / `→` move a week, `T` comes back to this one.

use cook_core::jiff::Timestamp;
use cook_core::{Entry, EntryId, EntryInput, format_hm};
use eframe::egui::{
    self, Align, Align2, Color32, CursorIcon, FontId, Layout, PointerButton, Pos2, Rect,
    ScrollArea, Sense, Shape, Stroke, Ui, pos2, text::LayoutJob, vec2,
};

use super::{
    data::{Action, Snapshot, column_date, week_text},
    main_window::{Out, View},
    search,
    style::{self, project_color},
    week::{self, Drag, Grab, HOUR, Piece, WeekData},
    widgets::{self, Icon},
};
use crate::idle::clock_time;

/// One hour's height (Decision 6 of the step 4 plan: no zoom).
pub const HOUR_PX: f32 = 44.0;
/// The hours down the left side.
const GUTTER: f32 = 52.0;
/// Room above the first hour line and below the last, for their labels.
const PAD: f32 = 8.0;
/// Room for the floating scroll bar on the right.
const RIGHT: f32 = 10.0;
/// How close to a block's top or bottom a press resizes it.
const EDGE: f32 = 6.0;
/// Dark text on the project colors (`palette.rs` checks its contrast).
const BLOCK_TEXT: Color32 = Color32::from_rgb(0x1b, 0x1b, 0x1b);

/// What the Week view keeps between frames.
#[derive(Default)]
pub struct WeekState {
    pub drag: Option<Drag>,
    /// Scroll to this grid position on the next frame (on opening).
    pub scroll_to: Option<i64>,
    /// Where the grid was drawn, for the developer tour's clicks.
    pub geometry: Option<Geometry>,
}

/// Where the grid is on screen.
#[derive(Clone, Copy, Debug)]
pub struct Geometry {
    /// The whole grid, scrolled (it reaches above and below the view).
    rect: Rect,
    /// The part of it on screen.
    pub visible: Rect,
    top: i64,
    col_width: f32,
}

impl Geometry {
    fn new(rect: Rect, visible: Rect, top: i64) -> Self {
        let col_width = ((rect.width() - GUTTER - RIGHT) / 7.0).max(20.0);
        Geometry {
            rect,
            visible,
            top,
            col_width,
        }
    }

    pub fn y_px(&self, y: i64) -> f32 {
        self.rect.top() + PAD + (y - self.top) as f32 / HOUR as f32 * HOUR_PX
    }

    fn y_at(&self, px: f32) -> i64 {
        ((px - self.rect.top() - PAD) / HOUR_PX * HOUR as f32).round() as i64 + self.top
    }

    /// The grid position at the top of the view, as `scroll_to` takes it.
    pub fn top_y(&self) -> i64 {
        self.y_at(self.visible.top() + PAD)
    }

    pub fn col_x(&self, col: usize) -> (f32, f32) {
        let left = self.rect.left() + GUTTER + col as f32 * self.col_width;
        (left, left + self.col_width)
    }

    fn col_at(&self, x: f32) -> usize {
        (((x - self.rect.left() - GUTTER) / self.col_width)
            .floor()
            .max(0.0) as usize)
            .min(6)
    }

    /// The instant under a screen position.
    fn t_at(&self, week: &WeekData, pos: Pos2) -> i64 {
        let col = self.col_at(pos.x);
        week.columns[col].t_at(self.y_at(pos.y))
    }

    /// The screen position of the instant `t` in column `col`, for the
    /// developer tour's clicks.
    #[cfg(any(debug_assertions, feature = "tour"))]
    pub fn pos(&self, week: &WeekData, col: usize, t: i64) -> Pos2 {
        let (left, right) = self.col_x(col.min(6));
        pos2(
            (left + right) / 2.0,
            self.y_px(week.columns[col.min(6)].y_of(t)),
        )
    }

    fn block(&self, week: &WeekData, p: &Piece) -> Rect {
        let c = &week.columns[p.col];
        let (left, right) = self.col_x(p.col);
        let top = self.y_px(c.y_of(p.start));
        let bottom = self.y_px(c.y_of(p.end)).max(top + 3.0);
        Rect::from_min_max(pos2(left + 2.0, top + 0.5), pos2(right - 3.0, bottom - 0.5))
    }
}

#[allow(clippy::too_many_arguments)]
pub fn show(
    ui: &mut Ui,
    snap: &Snapshot,
    week: &WeekData,
    state: &mut WeekState,
    selected: Option<EntryId>,
    ghost: Option<(Timestamp, Timestamp)>,
    now: Timestamp,
    out: &mut Out,
) {
    let t = style::tokens(ui.visuals().dark_mode);
    let now_s = now.as_second();
    let (day_totals, total) = week.totals(now_s);
    let this_week = snap.week.first == week.period.first;

    // Header: ‹ › the week, This week, and the week's total.
    ui.horizontal(|ui| {
        let step = |n| View::Week(week.period.step(n).first);
        if widgets::icon_button(ui, Icon::Left, None, "Previous week (←)").clicked() {
            out.go = Some(step(-1));
        }
        if widgets::icon_button(ui, Icon::Right, None, "Next week (→)").clicked() {
            out.go = Some(step(1));
        }
        ui.add_space(4.0);
        ui.heading(week_text(week.period.first, week.period.last));
        if !this_week && ui.button("This week").on_hover_text("T").clicked() {
            out.go = Some(View::Week(snap.week.first));
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(widgets::strong(format_hm(total), 21.0));
        });
    });
    ui.add_space(6.0);

    // Column headings: the date and the day's total.
    let width = ui.available_width();
    let (head, _) = ui.allocate_exact_size(vec2(width, 38.0), Sense::hover());
    let geo_head = Geometry::new(head, head, 0);
    for (i, c) in week.columns.iter().enumerate() {
        let (left, right) = geo_head.col_x(i);
        let today = c.date == snap.today;
        let color = if today { t.accent } else { t.text };
        let p = ui.painter();
        p.text(
            pos2(left + 4.0, head.top() + 2.0),
            Align2::LEFT_TOP,
            column_date(c.date),
            FontId::new(14.0, style::strong()),
            color,
        );
        let secs = day_totals[i];
        if secs >= 60 {
            p.text(
                pos2(left + 4.0, head.top() + 20.0),
                Align2::LEFT_TOP,
                format_hm(secs),
                FontId::proportional(12.0),
                t.weak,
            );
        }
        if c.end - c.start != 24 * HOUR {
            let hours = (c.end - c.start) / HOUR;
            p.text(
                pos2(right - 4.0, head.top() + 20.0),
                Align2::RIGHT_TOP,
                format!("{hours} h"),
                FontId::proportional(12.0),
                t.warn,
            );
        }
    }

    let mut area = ScrollArea::vertical()
        .id_salt("week_grid")
        .auto_shrink(false);
    if let Some(y) = state.scroll_to.take() {
        area = area.vertical_scroll_offset((y - week.top) as f32 / HOUR as f32 * HOUR_PX);
    }
    area.show(ui, |ui| {
        let height = (week.bottom - week.top) as f32 / HOUR as f32 * HOUR_PX + 2.0 * PAD;
        let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click_and_drag());
        let geo = Geometry::new(rect, ui.clip_rect().intersect(rect), week.top);
        state.geometry = Some(geo);
        let pieces = week.pieces(now_s);
        // The pointer first, so a dragged block is drawn where the pointer
        // is now; a drag released this frame is drawn where it landed until
        // the write is read back.
        let released = interact(ui, snap, week, state, &geo, &pieces, response, now_s, out);
        let drag = state.drag.as_ref().or(released.as_ref());

        grid(ui, snap, week, &geo, now_s, &t);
        let dragging = drag.and_then(|d| d.id);
        for p in &pieces {
            let e = &week.entries[p.entry];
            if Some(e.id) == dragging {
                continue;
            }
            draw_block(ui, snap, week, &geo, p, e, selected == Some(e.id), None);
        }
        // The block being dragged, where it would land.
        if let Some(d) = drag {
            let span = (d.start, d.end.unwrap_or(now_s));
            match d.id.and_then(|id| week.index_of(id)) {
                Some(i) => {
                    let e = &week.entries[i];
                    for p in pieces_of(week, i, span) {
                        draw_block(ui, snap, week, &geo, &p, e, true, Some(span));
                    }
                }
                None if d.is_offered() => draw_ghost(ui, snap, week, &geo, span, &t),
                None => {}
            }
        }
        if let Some((start, end)) = ghost {
            draw_ghost(
                ui,
                snap,
                week,
                &geo,
                (start.as_second(), end.as_second()),
                &t,
            );
        }
        clock_changes(ui, snap, week, &geo, &t);
        now_line(ui, week, &geo, now_s, &t);
    });
}

/// The day backgrounds, the time ahead of now, the hour lines and labels,
/// and the clock changes.
fn grid(ui: &Ui, snap: &Snapshot, week: &WeekData, geo: &Geometry, now: i64, t: &style::Tokens) {
    let p = ui.painter();
    let v = ui.visuals();
    for (i, c) in week.columns.iter().enumerate() {
        let (left, right) = geo.col_x(i);
        let day = Rect::from_min_max(
            pos2(left, geo.y_px(c.top())),
            pos2(right - 1.0, geo.y_px(c.bottom())),
        );
        p.rect_filled(day, 0.0, v.extreme_bg_color);
        if now < c.end {
            let from = geo.y_px(c.y_of(now.max(c.start)));
            let ahead = Rect::from_min_max(pos2(day.left(), from), day.max);
            p.rect_filled(ahead, 0.0, t.faint.gamma_multiply(0.45));
        }
        if c.date == snap.today {
            p.rect_filled(day, 0.0, t.accent.gamma_multiply(0.05));
        }
    }
    let lines = Stroke::new(1.0, t.faint);
    let (left, _) = geo.col_x(0);
    let (_, right) = geo.col_x(6);
    let mut y = week.top;
    while y <= week.bottom {
        let py = geo.y_px(y);
        if py >= geo.visible.top() - 20.0 && py <= geo.visible.bottom() + 20.0 {
            p.hline(left..=right, py, lines);
            p.text(
                pos2(left - 8.0, py),
                Align2::RIGHT_CENTER,
                week::hour_label(week.clock_at(y), snap.settings.clock_24h),
                FontId::proportional(11.0),
                t.weak,
            );
        }
        y += HOUR;
    }
    for i in 0..=7 {
        let x = geo.rect.left() + GUTTER + i as f32 * geo.col_width;
        p.vline(x, geo.y_px(week.top)..=geo.y_px(week.bottom), lines);
    }
}

/// Where the clocks changed: a dashed line over the column (and over any
/// block there), labelled `02:00 → 03:00`.
fn clock_changes(ui: &Ui, snap: &Snapshot, week: &WeekData, geo: &Geometry, t: &style::Tokens) {
    let p = ui.painter();
    for (i, c) in week.columns.iter().enumerate() {
        let Some(change) = c.change else { continue };
        let (left, right) = geo.col_x(i);
        let py = geo.y_px(c.y_of(change.at));
        p.extend(Shape::dashed_line(
            &[pos2(left, py), pos2(right - 1.0, py)],
            Stroke::new(1.5, t.warn),
            4.0,
            3.0,
        ));
        let h24 = snap.settings.clock_24h;
        let text = format!(
            "{} \u{2192} {}",
            week::clock_label(change.from, h24),
            week::clock_label(change.to, h24)
        );
        let galley = p.layout_no_wrap(text, FontId::proportional(11.0), t.warn);
        let at = pos2(right - 5.0 - galley.size().x, py + 3.0);
        let back = Rect::from_min_size(at, galley.size()).expand(2.0);
        p.rect_filled(back, 3.0, ui.visuals().extreme_bg_color);
        p.galley(at, galley, t.warn);
    }
}

/// The pieces an entry would have with the times `span`.
fn pieces_of(week: &WeekData, entry: usize, (start, end): (i64, i64)) -> Vec<Piece> {
    week.columns
        .iter()
        .enumerate()
        .filter_map(|(col, c)| {
            let (s, e) = (start.max(c.start), end.min(c.end));
            (s < e).then_some(Piece {
                entry,
                col,
                start: s,
                end: e,
                cut_before: start < c.start,
                cut_after: end > c.end,
            })
        })
        .collect()
}

/// A block: the project's color, the task (or the project) and the note
/// as far as they fit. While dragged, it shows the times it would get.
#[allow(clippy::too_many_arguments)]
fn draw_block(
    ui: &Ui,
    snap: &Snapshot,
    week: &WeekData,
    geo: &Geometry,
    p: &Piece,
    e: &Entry,
    selected: bool,
    dragged: Option<(i64, i64)>,
) {
    let rect = geo.block(week, p);
    if !geo.visible.intersects(rect) {
        return;
    }
    let t = style::tokens(ui.visuals().dark_mode);
    let project = snap.project(e.project_id);
    let fill = project.map_or(t.weak, |p| project_color(p.color));
    let painter = ui.painter();
    painter.rect_filled(rect, 4.0, fill);
    if selected {
        painter.rect_stroke(
            rect.expand(1.0),
            5.0,
            Stroke::new(2.0, t.text),
            egui::StrokeKind::Outside,
        );
    }
    if rect.height() < 13.0 || rect.width() < 16.0 {
        return;
    }
    let mut job = LayoutJob::default();
    let strong = FontId::new(12.5, style::strong());
    let plain = FontId::proportional(12.0);
    let line = |job: &mut LayoutJob, text: &str, font: &FontId| {
        if !job.text.is_empty() {
            job.append(
                "\n",
                0.0,
                egui::TextFormat::simple(font.clone(), BLOCK_TEXT),
            );
        }
        job.append(
            text,
            0.0,
            egui::TextFormat::simple(font.clone(), BLOCK_TEXT),
        );
    };
    if let Some((start, end)) = dragged {
        let h24 = snap.settings.clock_24h;
        let at = |s: i64| {
            Timestamp::from_second(s).map_or_else(|_| "?".into(), |t| clock_time(t, snap.tz(), h24))
        };
        let end = if e.is_running() {
            "now".to_owned()
        } else {
            at(end)
        };
        line(&mut job, &format!("{} \u{2013} {end}", at(start)), &strong);
    }
    let title = match (&e.task_title, project) {
        (Some(task), _) => task.as_str(),
        (None, Some(p)) => p.name.as_str(),
        (None, None) => "?",
    };
    if !p.cut_before || dragged.is_some() || rect.height() >= 30.0 {
        line(
            &mut job,
            title,
            if dragged.is_some() { &plain } else { &strong },
        );
        if !e.note.is_empty() {
            line(&mut job, &e.note, &plain);
        }
    }
    let rows = ((rect.height() - 4.0) / 15.0).floor().max(1.0) as usize;
    job.wrap = egui::text::TextWrapping {
        max_width: rect.width() - 8.0,
        max_rows: rows,
        break_anywhere: false,
        overflow_character: Some('\u{2026}'),
    };
    let galley = painter.layout_job(job);
    ui.painter_at(rect.shrink(1.0)).galley(
        pos2(rect.left() + 4.0, rect.top() + 2.0),
        galley,
        BLOCK_TEXT,
    );
}

/// A new entry being dragged out, or waiting in the popup.
fn draw_ghost(
    ui: &Ui,
    snap: &Snapshot,
    week: &WeekData,
    geo: &Geometry,
    (start, end): (i64, i64),
    t: &style::Tokens,
) {
    let h24 = snap.settings.clock_24h;
    let at = |s: i64| {
        Timestamp::from_second(s).map_or_else(|_| "?".into(), |t| clock_time(t, snap.tz(), h24))
    };
    for (i, p) in pieces_of(week, usize::MAX, (start, end)).iter().enumerate() {
        let rect = geo.block(week, p);
        let painter = ui.painter();
        painter.rect_filled(rect, 4.0, t.accent.gamma_multiply(0.35));
        painter.rect_stroke(
            rect,
            4.0,
            Stroke::new(1.5, t.accent),
            egui::StrokeKind::Inside,
        );
        if i == 0 && rect.height() >= 13.0 {
            ui.painter_at(rect).text(
                pos2(rect.left() + 4.0, rect.top() + 2.0),
                Align2::LEFT_TOP,
                format!("{} \u{2013} {}", at(start), at(end)),
                FontId::new(12.5, style::strong()),
                t.text,
            );
        }
    }
}

fn now_line(ui: &Ui, week: &WeekData, geo: &Geometry, now: i64, t: &style::Tokens) {
    let Some(col) = week.col_of(now) else { return };
    let (left, right) = geo.col_x(col);
    let y = geo.y_px(week.columns[col].y_of(now));
    let p = ui.painter();
    p.hline(left..=right - 1.0, y, Stroke::new(2.0, t.danger));
    p.circle_filled(pos2(left + 1.0, y), 4.0, t.danger);
}

/// What a press at `pos` would pick up: a block (and which part of it), or
/// empty space.
fn hit(week: &WeekData, geo: &Geometry, pieces: &[Piece], pos: Pos2) -> (Grab, Option<usize>) {
    for p in pieces {
        let rect = geo.block(week, p);
        if !rect.expand2(vec2(0.0, 1.0)).contains(pos) {
            continue;
        }
        let e = &week.entries[p.entry];
        let edge = EDGE.min(rect.height() / 3.0);
        // The running block's end is now and stays there; `week.drag`
        // refuses to move it, so its body only selects it.
        let grab = if !p.cut_before && pos.y <= rect.top() + edge {
            Grab::Start
        } else if !p.cut_after && !e.is_running() && pos.y >= rect.bottom() - edge {
            Grab::End
        } else {
            Grab::Move
        };
        return (grab, Some(p.entry));
    }
    (Grab::Create, None)
}

#[allow(clippy::too_many_arguments)]
fn interact(
    ui: &Ui,
    snap: &Snapshot,
    week: &WeekData,
    state: &mut WeekState,
    geo: &Geometry,
    pieces: &[Piece],
    response: egui::Response,
    now: i64,
    out: &mut Out,
) -> Option<Drag> {
    let (alt, escape, origin, pointer) = ui.input(|i| {
        (
            i.modifiers.alt,
            i.key_pressed(egui::Key::Escape),
            i.pointer.press_origin(),
            i.pointer.interact_pos(),
        )
    });
    if response.drag_started_by(PointerButton::Primary)
        && let Some(origin) = origin
    {
        let (grab, entry) = hit(week, geo, pieces, origin);
        let t = geo.t_at(week, origin);
        state.drag = week.drag(grab, entry, t, now);
        if let Some(id) = state.drag.as_ref().and_then(|d| d.id) {
            out.select = Some(Some(id));
        }
    }
    if escape {
        state.drag = None;
    }
    if let (Some(drag), Some(pos)) = (&mut state.drag, pointer) {
        drag.update(geo.t_at(week, pos), alt);
        let cursor = match drag.grab {
            Grab::Create => CursorIcon::Crosshair,
            Grab::Move => CursorIcon::Grabbing,
            Grab::Start | Grab::End => CursorIcon::ResizeVertical,
        };
        ui.ctx().set_cursor_icon(cursor);
    }
    if response.drag_stopped() {
        let drag = state.drag.take();
        if let Some(drag) = &drag {
            finish(week, drag, out);
        }
        return drag;
    }
    if response.clicked() {
        if let Some(pos) = response.interact_pointer_pos() {
            match hit(week, geo, pieces, pos) {
                (_, Some(i)) => {
                    let e = &week.entries[i];
                    out.select = Some(Some(e.id));
                    out.edit = Some(e.clone());
                }
                (_, None) => out.select = Some(None),
            }
        }
        return None;
    }
    // Hovering: the cursor says what a press would do, and a tooltip shows
    // the whole entry.
    if state.drag.is_none()
        && let Some(pos) = response.hover_pos()
        && let (grab, Some(i)) = hit(week, geo, pieces, pos)
    {
        let e = &week.entries[i];
        let cursor = match grab {
            Grab::Start | Grab::End => CursorIcon::ResizeVertical,
            _ if e.is_running() => CursorIcon::PointingHand,
            _ => CursorIcon::Grab,
        };
        ui.ctx().set_cursor_icon(cursor);
        response.on_hover_text_at_pointer(describe(snap, e, now));
    }
    None
}

/// On release: a moved or resized block is written; a new entry goes to
/// the popup first.
fn finish(week: &WeekData, drag: &Drag, out: &mut Out) {
    match drag.grab {
        Grab::Create => {
            if let (true, Some(end)) = (drag.is_offered(), drag.end)
                && let (Ok(start), Ok(end)) = (
                    Timestamp::from_second(drag.start),
                    Timestamp::from_second(end),
                )
            {
                out.create = Some((start, end));
            }
        }
        Grab::Move | Grab::Start | Grab::End => {
            let (Some(id), Some((start, end))) = (drag.id, drag.result()) else {
                return;
            };
            // The entry as it is now (a re-read may have come in between).
            let Some(e) = week.index_of(id).map(|i| &week.entries[i]) else {
                return;
            };
            let to_ts = |s: i64| Timestamp::from_second(s).ok();
            let (Some(start), end) = (to_ts(start), end.and_then(to_ts)) else {
                return;
            };
            out.actions.push(Action::UpdateEntry(
                id,
                EntryInput {
                    start,
                    end: if e.is_running() { None } else { end },
                    ..EntryInput::from(e)
                },
            ));
        }
    }
}

/// The tooltip: the whole entry, even where it crosses into another day.
fn describe(snap: &Snapshot, e: &Entry, now: i64) -> String {
    let name = snap.project(e.project_id).map_or("?", |p| p.name.as_str());
    let mut text = search::label(name, e.task_title.as_deref());
    let tz = snap.tz();
    let h24 = snap.settings.clock_24h;
    let start_day = snap.cal.date_of(e.start);
    let end = e
        .end
        .unwrap_or_else(|| Timestamp::from_second(now).unwrap_or(e.start));
    let end_text = if e.is_running() {
        "now".to_owned()
    } else if snap.cal.date_of(end) != start_day {
        format!(
            "{} {}",
            column_date(snap.cal.date_of(end)),
            clock_time(end, tz, h24)
        )
    } else {
        clock_time(end, tz, h24)
    };
    text.push_str(&format!(
        "\n{} {} \u{2013} {end_text}  ({})",
        column_date(start_day),
        clock_time(e.start, tz, h24),
        format_hm(e.duration_secs(end))
    ));
    if !e.note.is_empty() {
        text.push('\n');
        text.push_str(&e.note);
    }
    text
}
