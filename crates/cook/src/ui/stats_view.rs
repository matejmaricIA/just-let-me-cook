//! The Stats screen (SPEC.md 4.8): the range with ‹ ›, the total and the
//! daily average, the bars split into project colors, the projects with
//! their hours and share, the year heatmap and the top tasks. Clicking a
//! project narrows the screen to it; a day on the heatmap or a day's bar
//! opens the Day view. `stats.rs` holds the data and rules.

use cook_core::jiff::Timestamp;
use cook_core::{PeriodKind, ProjectId, format_hm};
use eframe::egui::{
    self, Align, Align2, Color32, CursorIcon, FontId, Id, Key, Layout, Rect, Response, RichText,
    ScrollArea, Sense, Stroke, StrokeKind, TextEdit, Ui, pos2, vec2,
};

use super::{
    data::{Snapshot, short_date, weekday_name},
    main_window::{Out, View},
    stats::{
        Bar, DateField, Growth, StatsData, StatsState, Unit, average_note, bar_label, bar_title,
        heading, hour_step, parse_date, percent, show_date,
    },
    style::{self, project_color},
    widgets::{self, Icon},
};

/// The right column's width when the screen is wide enough for two.
const SIDE: f32 = 290.0;

pub fn show(
    ui: &mut Ui,
    snap: &Snapshot,
    data: &StatsData,
    state: &mut StatsState,
    now: Timestamp,
    out: &mut Out,
) {
    let g = data.growth(snap, now);
    header(ui, snap, data, state);
    if data.period.kind == PeriodKind::Custom {
        custom_fields(ui, snap, data, state);
    }
    ui.add_space(10.0);
    totals(ui, data, &g);
    ui.add_space(12.0);

    ScrollArea::vertical()
        .id_salt("stats")
        .auto_shrink(false)
        .show(ui, |ui| {
            // Room on the right for the scroll bar, which floats over the
            // content (a long project list).
            ui.set_max_width(ui.available_width() - 12.0);
            let wide = ui.available_width() >= 720.0;
            if wide {
                ui.horizontal_top(|ui| {
                    let main = ui.available_width() - SIDE - 28.0;
                    ui.allocate_ui_with_layout(
                        vec2(main, 0.0),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_width(main);
                            bars(ui, snap, data, &g, state, out);
                            heatmap(ui, snap, data, &g, out);
                        },
                    );
                    ui.add_space(24.0);
                    ui.allocate_ui_with_layout(
                        vec2(SIDE, 0.0),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_width(SIDE);
                            projects(ui, snap, data, &g, state);
                            ui.add_space(14.0);
                            top_tasks(ui, snap, data, &g);
                        },
                    );
                });
            } else {
                bars(ui, snap, data, &g, state, out);
                projects(ui, snap, data, &g, state);
                ui.add_space(14.0);
                heatmap(ui, snap, data, &g, out);
                top_tasks(ui, snap, data, &g);
            }
            ui.add_space(8.0);
        });
}

/// ‹ › the range's heading, Today, the narrowing chip, and the kinds (on
/// a line of their own in a narrow window).
fn header(ui: &mut Ui, snap: &Snapshot, data: &StatsData, state: &mut StatsState) {
    let period = data.period;
    let narrow = ui.available_width() < 700.0;
    ui.horizontal(|ui| {
        let prev = widgets::icon_button(ui, Icon::Left, None, "Previous (←)");
        if clickable(ui, prev, "prev range").clicked() {
            state.step(snap, -1);
        }
        let next = widgets::icon_button(ui, Icon::Right, None, "Next (→)");
        if clickable(ui, next, "next range").clicked() {
            state.step(snap, 1);
        }
        ui.add_space(4.0);
        ui.heading(heading(&period, snap.today));
        if !period.contains(snap.today) {
            let today = ui.button("Today").on_hover_text("T");
            if clickable(ui, today, "range today").clicked() {
                state.back_to_today(snap);
            }
        }
        if let Some(id) = data.project {
            ui.add_space(6.0);
            narrowed_chip(ui, snap, id, state);
        }
        if !narrow {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                kinds(ui, snap, period.kind, state, true);
            });
        }
    });
    if narrow {
        ui.horizontal(|ui| kinds(ui, snap, period.kind, state, false));
    }
}

/// Day, Week, Month, Year and Custom (Decision 2), backwards in a
/// right-to-left layout.
fn kinds(ui: &mut Ui, snap: &Snapshot, current: PeriodKind, state: &mut StatsState, rtl: bool) {
    let mut all = [
        (PeriodKind::Day, "Day"),
        (PeriodKind::Week, "Week"),
        (PeriodKind::Month, "Month"),
        (PeriodKind::Year, "Year"),
        (PeriodKind::Custom, "Custom"),
    ];
    if rtl {
        all.reverse();
    }
    for (kind, label) in all {
        let response = ui.selectable_label(current == kind, label);
        noted(ui, &response, || format!("range {label}"));
        if response.clicked() {
            state.switch(snap, kind);
        }
    }
}

/// `● Webapp ×`: what the screen is narrowed to; a click shows all projects.
fn narrowed_chip(ui: &mut Ui, snap: &Snapshot, id: ProjectId, state: &mut StatsState) {
    let t = style::tokens(ui.visuals().dark_mode);
    let project = snap.project(id);
    let color = project.map_or(t.weak, |p| project_color(p.color));
    let name = project.map_or("?", |p| p.name.as_str());
    let frame = egui::Frame::new()
        .fill(color.gamma_multiply(0.18))
        .stroke(Stroke::new(1.0, color.gamma_multiply(0.6)))
        .corner_radius(12)
        .inner_margin(egui::Margin::symmetric(8, 2))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                widgets::dot(ui, color);
                ui.label(RichText::new(name).color(t.text));
                let (rect, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                let c = rect.center();
                let s = Stroke::new(1.5, t.weak);
                ui.painter()
                    .line_segment([c + vec2(-3.5, -3.5), c + vec2(3.5, 3.5)], s);
                ui.painter()
                    .line_segment([c + vec2(-3.5, 3.5), c + vec2(3.5, -3.5)], s);
            });
        });
    let response = ui
        .interact(frame.response.rect, Id::new("stats-widen"), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    let response = clickable(ui, response, "widen");
    if response.hovered() {
        response.clone().on_hover_text("Show all projects");
    }
    if response.clicked() {
        state.narrow(None);
    }
}

/// From and To for a Custom range (Decision 4), typed; fixed ids, since
/// the message under them comes and goes.
fn custom_fields(ui: &mut Ui, snap: &Snapshot, data: &StatsData, state: &mut StatsState) {
    let t = style::tokens(ui.visuals().dark_mode);
    let period = data.period;
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new("From").color(t.weak));
        if let Some(d) = date_field(ui, "custom-from", &mut state.from, period.first, snap) {
            state.set(cook_core::Period::custom(d, period.last));
        }
        ui.label(RichText::new("to").color(t.weak));
        if let Some(d) = date_field(ui, "custom-to", &mut state.to, period.last, snap) {
            state.set(cook_core::Period::custom(period.first, d));
        }
        let days = period.day_count();
        let text = if days == 1 {
            "1 day".to_owned()
        } else {
            format!("{days} days")
        };
        ui.label(RichText::new(text).color(t.weak).size(12.0));
    });
    let problem = state.from.problem.as_ref().or(state.to.problem.as_ref());
    if let Some(p) = problem {
        ui.label(RichText::new(p).color(t.danger).size(12.0));
    }
}

/// A date field showing `shown` until it's typed in. Returns the date when
/// it's committed (`Enter`, or clicking elsewhere) and reads; `Esc` goes
/// back to the range's.
fn date_field(
    ui: &mut Ui,
    id: &str,
    field: &mut DateField,
    shown: cook_core::jiff::civil::Date,
    snap: &Snapshot,
) -> Option<cook_core::jiff::civil::Date> {
    let mut text = field.text.clone().unwrap_or_else(|| show_date(shown));
    let response = ui.add(
        TextEdit::singleline(&mut text)
            .id(Id::new(("stats", id)))
            .desired_width(104.0),
    );
    let response = clickable(ui, response, id);
    if response.has_focus() || response.changed() {
        field.text = Some(text.clone());
    }
    if !response.lost_focus() {
        return None;
    }
    if ui.input(|i| i.key_pressed(Key::Escape)) {
        *field = DateField::default();
        return None;
    }
    match parse_date(&text, snap.today) {
        Some(d) => {
            *field = DateField::default();
            Some(d)
        }
        None => {
            field.problem =
                Some("Type a date, such as 1.11.2026, 2026-11-01 or 1 Nov 2026.".to_owned());
            None
        }
    }
}

/// The total, and the daily average with what it divided by (Decision 12).
/// Stats keeps to the text sizes the Day view and the sidebar use (11, 12,
/// 13, 14, 15 and 21 points): each new size adds glyphs to egui's font
/// atlas, which doubles and is uploaded again as it fills.
fn totals(ui: &mut Ui, data: &StatsData, g: &Growth) {
    let t = style::tokens(ui.visuals().dark_mode);
    let number = |ui: &mut Ui, caption: &str, value: String, note: Option<String>| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.label(RichText::new(caption).color(t.weak).size(12.0));
            ui.label(widgets::strong(value, 21.0).color(t.text));
            if let Some(note) = note {
                ui.label(RichText::new(note).color(t.weak).size(12.0));
            }
        });
    };
    ui.horizontal_top(|ui| {
        number(ui, "Total", format_hm(data.total(g)), None);
        if data.period.kind != PeriodKind::Day {
            ui.add_space(36.0);
            let value = data.average(g).map_or_else(|| "–".to_owned(), format_hm);
            let note = average_note(data.elapsed_days, data.period.day_count());
            number(ui, "Daily average", value, Some(note));
        }
    });
}

/// The bars split into project colors (Decisions 5, 6).
fn bars(
    ui: &mut Ui,
    snap: &Snapshot,
    data: &StatsData,
    g: &Growth,
    state: &mut StatsState,
    out: &mut Out,
) {
    let Some(unit) = data.unit else { return };
    let t = style::tokens(ui.visuals().dark_mode);
    let title = match unit {
        Unit::Day => "Per day",
        Unit::Week => "Per week",
        Unit::Month => "Per month",
        Unit::Year => "Per year",
    };
    ui.label(widgets::strong(title, 15.0));
    ui.add_space(4.0);
    let bars = data.bars_now(g);
    let max = bars.iter().map(|b| b.total_secs).max().unwrap_or(0);

    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), 196.0), Sense::click());
    let axis = 40.0;
    let plot = Rect::from_min_max(
        pos2(rect.left() + axis, rect.top() + 8.0),
        pos2(rect.right(), rect.bottom() - 20.0),
    );
    let painter = ui.painter_at(rect);
    let step = hour_step(max);
    let top = (max.max(1) + step - 1) / step * step;
    let y_of = |secs: i64| plot.bottom() - secs as f32 / top as f32 * plot.height();
    for k in 0..=top / step {
        let y = y_of(k * step);
        painter.hline(plot.x_range(), y, Stroke::new(1.0, t.faint));
        painter.text(
            pos2(plot.left() - 8.0, y),
            Align2::RIGHT_CENTER,
            format_hm(k * step),
            FontId::proportional(11.0),
            t.weak,
        );
    }

    let n = bars.len().max(1);
    let pitch = plot.width() / n as f32;
    let width = (pitch * 0.72).clamp(1.0, 44.0);
    // Rounded corners make thin stacked bars look beaded.
    let corner = if width >= 10.0 { 1.5 } else { 0.0 };
    let hovered = response
        .hover_pos()
        .filter(|p| p.x >= plot.left())
        .map(|p| ((p.x - plot.left()) / pitch) as usize)
        .filter(|&i| i < bars.len());
    let mut label_right = f32::NEG_INFINITY;
    for (i, bar) in bars.iter().enumerate() {
        let cx = plot.left() + pitch * (i as f32 + 0.5);
        #[cfg(any(debug_assertions, feature = "tour"))]
        super::tour::note_spot(ui.ctx(), &format!("bar {i}"), pos2(cx, plot.bottom() - 2.0));
        if hovered == Some(i) {
            let column =
                Rect::from_center_size(pos2(cx, plot.center().y), vec2(pitch, plot.height()));
            painter.rect_filled(column, 3.0, t.faint.gamma_multiply(0.55));
        }
        let mut y = plot.bottom();
        for &(p, secs) in &bar.by_project {
            let h = secs as f32 / top as f32 * plot.height();
            if h <= 0.0 {
                continue;
            }
            let color = snap.project(p).map_or(t.weak, |p| project_color(p.color));
            let block =
                Rect::from_min_max(pos2(cx - width / 2.0, y - h), pos2(cx + width / 2.0, y));
            painter.rect_filled(block, corner, color);
            y -= h;
        }
        if let Some(label) = bar_label(&bars, unit, i) {
            let today = bar.contains(snap.today);
            let color = if today { t.accent } else { t.weak };
            let galley = painter.layout_no_wrap(label, FontId::proportional(11.0), color);
            let x = (cx - galley.size().x / 2.0).max(plot.left() - 4.0);
            if x > label_right + 4.0 {
                label_right = x + galley.size().x;
                painter.galley(pos2(x, plot.bottom() + 4.0), galley, color);
            }
        }
    }
    if max == 0 {
        painter.text(
            plot.center(),
            Align2::CENTER_CENTER,
            "Nothing tracked in this range.",
            FontId::proportional(13.0),
            t.weak,
        );
    }

    if let Some(i) = hovered {
        let bar = &bars[i];
        let text = bar_hover(snap, bar, unit);
        response
            .clone()
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text_at_pointer(text);
        if response.clicked() {
            open_bar(snap, bar, unit, state, out);
        }
    }
    ui.add_space(14.0);
}

/// A bar's hover text: its days, total and each project's part.
fn bar_hover(snap: &Snapshot, bar: &Bar, unit: Unit) -> String {
    let mut text = format!(
        "{} · {}",
        bar_title(bar, unit, snap.today),
        format_hm(bar.total_secs)
    );
    for &(p, secs) in &bar.by_project {
        let name = snap.project(p).map_or("?", |p| p.name.as_str());
        text.push_str(&format!("\n{name}  {}", format_hm(secs)));
    }
    text
}

/// A click on a bar (Decision 6): a day opens the Day view, a week the
/// Week view, a month or a year switches Stats to it.
fn open_bar(snap: &Snapshot, bar: &Bar, unit: Unit, state: &mut StatsState, out: &mut Out) {
    match unit {
        Unit::Day => out.go = Some(View::Day(bar.first)),
        Unit::Week => out.go = Some(View::Week(snap.cal.week(bar.first).first)),
        Unit::Month => state.set(cook_core::Period::month(bar.first)),
        Unit::Year => state.set(cook_core::Period::year(bar.first)),
    }
}

/// The projects with their hours and share (Decisions 9, 10, 14).
fn projects(ui: &mut Ui, snap: &Snapshot, data: &StatsData, g: &Growth, state: &mut StatsState) {
    let t = style::tokens(ui.visuals().dark_mode);
    ui.label(widgets::strong("Projects", 15.0));
    ui.add_space(2.0);
    let rows = data.project_rows(g);
    if rows.is_empty() {
        ui.label(RichText::new("No time in this range.").color(t.weak));
        return;
    }
    let whole = data.list_total(g);
    for (row, (id, secs)) in rows.into_iter().enumerate() {
        let project = snap.project(id);
        let archived = project.is_some_and(|p| p.is_archived());
        let faded = data.project.is_some_and(|p| p != id);
        let chosen = data.project == Some(id);
        let mut color = project.map_or(t.weak, |p| project_color(p.color));
        if faded {
            color = color.gamma_multiply(0.35);
        }
        let name = project.map_or("?", |p| p.name.as_str());
        let share = if whole > 0 {
            secs as f32 / whole as f32
        } else {
            0.0
        };
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::click());
        noted(ui, &response, || format!("project {name}"));
        noted(ui, &response, || format!("project #{row}"));
        if !ui.is_rect_visible(rect) {
            if response.clicked() {
                state.toggle(id);
            }
            continue;
        }
        if chosen {
            ui.painter()
                .rect_filled(rect.expand(2.0), 5.0, ui.visuals().selection.bg_fill);
        } else if response.hovered() {
            ui.painter().rect_filled(
                rect.expand(2.0),
                5.0,
                ui.visuals().widgets.hovered.weak_bg_fill,
            );
        }
        let line = Rect::from_min_max(rect.min, pos2(rect.right(), rect.top() + 20.0));
        widgets::dot_at(ui, pos2(line.left() + 5.0, line.center().y), color);
        let hours = format!("{}  {}", format_hm(secs), percent(secs, whole));
        let text_color = if faded { t.weak } else { t.text };
        let hours_galley = ui
            .painter()
            .layout_no_wrap(hours, FontId::proportional(13.0), t.weak);
        let hours_x = line.right() - hours_galley.size().x;
        ui.painter().galley(
            pos2(hours_x, line.center().y - hours_galley.size().y / 2.0),
            hours_galley,
            t.weak,
        );
        let name_rect = Rect::from_min_max(
            pos2(line.left() + 16.0, line.top()),
            pos2(hours_x - 8.0, line.bottom()),
        );
        if archived {
            let mut job = egui::text::LayoutJob::default();
            job.append(
                name,
                0.0,
                egui::TextFormat::simple(FontId::proportional(14.0), t.weak),
            );
            job.append(
                "  archived",
                0.0,
                egui::TextFormat::simple(FontId::proportional(12.0), t.weak),
            );
            job.wrap = egui::text::TextWrapping::truncate_at_width(name_rect.width());
            let galley = ui.painter().layout_job(job);
            let pos = pos2(
                name_rect.left(),
                name_rect.center().y - galley.size().y / 2.0,
            );
            ui.painter_at(name_rect).galley(pos, galley, t.weak);
        } else {
            widgets::clipped_text(ui, name_rect, name, FontId::proportional(14.0), text_color);
        }
        let bar = Rect::from_min_size(
            pos2(rect.left() + 16.0, rect.top() + 25.0),
            vec2(rect.width() - 16.0, 5.0),
        );
        ui.painter().rect_filled(bar, 2.5, t.faint);
        ui.painter().rect_filled(
            Rect::from_min_size(bar.min, vec2(bar.width() * share, bar.height())),
            2.5,
            color,
        );
        let response = response.on_hover_cursor(CursorIcon::PointingHand);
        if response.hovered() {
            let tip = if chosen {
                "Show all projects"
            } else {
                "Show only this project"
            };
            response.clone().on_hover_text(tip);
        }
        if response.clicked() {
            state.toggle(id);
        }
    }
}

/// The year heatmap (Decisions 7, 8): a square per day, a column per week.
fn heatmap(ui: &mut Ui, snap: &Snapshot, data: &StatsData, g: &Growth, out: &mut Out) {
    let t = style::tokens(ui.visuals().dark_mode);
    let heat = &data.heat;
    let base = data
        .project
        .and_then(|id| snap.project(id))
        .map_or(t.accent, |p| project_color(p.color));
    let shade_color = |shade: u8| -> Color32 {
        match shade {
            0 => t.faint,
            s => t
                .faint
                .lerp_to_gamma(base, [0.3, 0.55, 0.8, 1.0][usize::from(s.min(4)) - 1]),
        }
    };

    // Title, and the legend on the right.
    ui.horizontal(|ui| {
        ui.label(widgets::strong(heat.year().to_string(), 15.0));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            ui.label(RichText::new("More").color(t.weak).size(12.0));
            for shade in (0..=4).rev() {
                let (r, _) = ui.allocate_exact_size(vec2(11.0, 11.0), Sense::hover());
                ui.painter().rect_filled(r, 2.0, shade_color(shade));
            }
            ui.label(RichText::new("Less").color(t.weak).size(12.0));
        });
    });
    ui.add_space(2.0);

    let columns = heat.columns();
    let labels = 32.0;
    let pitch = ((ui.available_width() - labels) / columns as f32).clamp(5.0, 17.0);
    let gap = (pitch * 0.18).max(1.0);
    let head = 22.0;
    let (rect, response) = ui.allocate_exact_size(
        vec2(labels + pitch * columns as f32, head + pitch * 7.0),
        Sense::click(),
    );
    let origin = pos2(rect.left() + labels, rect.top() + head);
    let painter = ui.painter_at(rect.expand(2.0));

    // Month names over their first day's column.
    let mut right = f32::NEG_INFINITY;
    for (month, col) in heat.month_columns() {
        let x = origin.x + col as f32 * pitch;
        let name = &super::data::month_name(month)[..3];
        let galley = painter.layout_no_wrap(name.to_owned(), FontId::proportional(11.0), t.weak);
        if x > right + 4.0 {
            right = x + galley.size().x;
            painter.galley(pos2(x, rect.top()), galley, t.weak);
        }
    }
    // Three weekday names down the side.
    for row in [0, 2, 4] {
        let name = &weekday_name(heat.weekday(row))[..3];
        painter.text(
            pos2(rect.left(), origin.y + (row as f32 + 0.5) * pitch),
            Align2::LEFT_CENTER,
            name,
            FontId::proportional(11.0),
            t.weak,
        );
    }
    // The range's weeks, marked above the squares, unless it's the year.
    let first = heat.index_of(data.period.first.max(heat.first));
    let last = heat.index_of(data.period.last.min(heat.date(heat.secs.len() - 1)));
    if let (Some(a), Some(b)) = (first, last)
        && !(a == 0 && b == heat.secs.len() - 1)
    {
        let (ca, cb) = (heat.cell(a).0, heat.cell(b).0);
        let y = origin.y - 4.0;
        painter.line_segment(
            [
                pos2(origin.x + ca as f32 * pitch, y),
                pos2(origin.x + (cb + 1) as f32 * pitch - gap, y),
            ],
            Stroke::new(2.5, t.accent),
        );
    }

    let today = heat.index_of(snap.today);
    for i in 0..heat.secs.len() {
        let (col, row) = heat.cell(i);
        let cell = Rect::from_min_size(
            origin + vec2(col as f32 * pitch, row as f32 * pitch),
            vec2(pitch - gap, pitch - gap),
        );
        let shade = heat.shade(data.square(i, g));
        painter.rect_filled(cell, 1.5, shade_color(shade));
        if today == Some(i) {
            painter.rect_stroke(cell, 1.5, Stroke::new(1.5, t.text), StrokeKind::Outside);
            #[cfg(any(debug_assertions, feature = "tour"))]
            super::tour::note_spot(ui.ctx(), "heat today", cell.center());
        }
        #[cfg(any(debug_assertions, feature = "tour"))]
        super::tour::note_spot(ui.ctx(), &format!("heat {}", heat.date(i)), cell.center());
    }

    let hovered = response.hover_pos().and_then(|p| {
        let d = p - origin;
        if d.x < 0.0 || d.y < 0.0 {
            return None;
        }
        heat.index_at((d.x / pitch) as usize, (d.y / pitch) as usize)
    });
    if let Some(i) = hovered {
        let date = heat.date(i);
        let secs = data.square(i, g);
        let time = if secs > 0 {
            format_hm(secs)
        } else {
            "nothing tracked".to_owned()
        };
        let mut text = format!("{} {} · {time}", short_date(date, date), date.year());
        if let Some(name) = data
            .project
            .and_then(|id| snap.project(id))
            .map(|p| &p.name)
        {
            text = format!("{text} ({name})");
        }
        let (col, row) = heat.cell(i);
        let cell = Rect::from_min_size(
            origin + vec2(col as f32 * pitch, row as f32 * pitch),
            vec2(pitch - gap, pitch - gap),
        );
        painter.rect_stroke(cell, 1.5, Stroke::new(1.0, t.weak), StrokeKind::Outside);
        response
            .clone()
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text_at_pointer(text);
        if response.clicked() {
            out.go = Some(View::Day(date));
        }
    }
    ui.add_space(6.0);
    ui.label(
        RichText::new("Click a day to open it in the Day view.")
            .color(t.weak)
            .size(12.0),
    );
    ui.add_space(10.0);
}

/// "Top tasks" (Decision 11).
fn top_tasks(ui: &mut Ui, snap: &Snapshot, data: &StatsData, g: &Growth) {
    let t = style::tokens(ui.visuals().dark_mode);
    ui.label(widgets::strong("Top tasks", 15.0));
    ui.add_space(2.0);
    let tasks = data.top_tasks(g);
    if tasks.is_empty() {
        ui.label(RichText::new("No task has time in this range.").color(t.weak));
        return;
    }
    let whole = data.total(g);
    for task in tasks {
        let project = snap.project(task.project);
        let color = project.map_or(t.weak, |p| project_color(p.color));
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::hover());
        if !ui.is_rect_visible(rect) {
            continue;
        }
        let p = ui.painter();
        widgets::dot_at(ui, pos2(rect.left() + 5.0, rect.top() + 10.0), color);
        let hours = format!("{}  {}", format_hm(task.secs), percent(task.secs, whole));
        let galley = p.layout_no_wrap(hours, FontId::proportional(13.0), t.weak);
        let hours_x = rect.right() - galley.size().x;
        p.galley(pos2(hours_x, rect.top() + 2.0), galley, t.weak);
        let title = Rect::from_min_max(
            pos2(rect.left() + 16.0, rect.top()),
            pos2(hours_x - 8.0, rect.top() + 20.0),
        );
        widgets::clipped_text(ui, title, &task.title, FontId::proportional(14.0), t.text);
        let under = Rect::from_min_max(
            pos2(rect.left() + 16.0, rect.top() + 18.0),
            pos2(rect.right(), rect.top() + 34.0),
        );
        let name = project.map_or("?", |p| p.name.as_str());
        widgets::clipped_text(ui, under, name, FontId::proportional(12.0), t.weak);
    }
}

/// Notes a clickable widget for the tour, with a label made only when the
/// tour runs (no formatting each frame otherwise).
fn noted(ui: &Ui, response: &Response, _label: impl FnOnce() -> String) {
    #[cfg(any(debug_assertions, feature = "tour"))]
    super::tour::note_spot(ui.ctx(), &_label(), response.rect.center());
    let _ = (ui, response);
}

/// Notes a clickable widget for the developer tour's `click <label>`.
fn clickable(ui: &Ui, response: Response, _label: &str) -> Response {
    #[cfg(any(debug_assertions, feature = "tour"))]
    super::tour::note_spot(ui.ctx(), _label, response.rect.center());
    let _ = ui;
    response
}
