//! The Day view (SPEC.md 4.5): a timeline strip for the day, its entries,
//! the day total, the totals per project and the tasks finished that day.
//! `←` and `→` move between days and `T` comes back to today.
//!
//! Clicking an entry (in the list or on the strip) selects it and opens the
//! entry popup the Week view uses; `Delete` deletes the selected entry.

use cook_core::jiff::Timestamp;
use cook_core::{Entry, EntryId, format_hm};
use eframe::egui::{
    Align, Align2, FontId, Layout, Rect, RichText, ScrollArea, Sense, Stroke, Ui, pos2, vec2,
};

use super::{
    data::{DayData, Part, Snapshot, long_date},
    main_window::{Out, View},
    style::{self, project_color},
    widgets::{self, Icon},
};
use crate::idle::clock_time;

pub fn show(
    ui: &mut Ui,
    snap: &Snapshot,
    day: &DayData,
    selected: Option<EntryId>,
    now: Timestamp,
    out: &mut Out,
) {
    let totals = day.totals(now);
    let is_today = day.date == snap.today;

    // Header: ‹ › the date, Today, and the day's total.
    ui.horizontal(|ui| {
        if widgets::icon_button(ui, Icon::Left, None, "Previous day (←)").clicked() {
            out.go = Some(View::Day(day.date.yesterday().unwrap_or(day.date)));
        }
        if widgets::icon_button(ui, Icon::Right, None, "Next day (→)").clicked() {
            out.go = Some(View::Day(day.date.tomorrow().unwrap_or(day.date)));
        }
        ui.add_space(4.0);
        ui.heading(long_date(day.date, snap.today));
        if !is_today && ui.button("Today").on_hover_text("T").clicked() {
            out.go = Some(View::Day(snap.today));
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(widgets::strong(format_hm(totals.total_secs), 21.0));
        });
    });
    ui.add_space(8.0);
    timeline(ui, snap, day, now, out);
    ui.add_space(14.0);

    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        let wide = ui.available_width() >= 720.0;
        if wide {
            let side = 280.0;
            ui.horizontal_top(|ui| {
                let list_width = ui.available_width() - side - 24.0;
                ui.allocate_ui_with_layout(
                    vec2(list_width, 0.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_width(list_width);
                        entries(ui, snap, day, selected, now, out);
                    },
                );
                ui.add_space(16.0);
                ui.allocate_ui_with_layout(vec2(side, 0.0), Layout::top_down(Align::Min), |ui| {
                    ui.set_width(side);
                    summary(ui, snap, day, &totals, out);
                });
            });
        } else {
            entries(ui, snap, day, selected, now, out);
            ui.add_space(16.0);
            summary(ui, snap, day, &totals, out);
        }
    });
}

/// The day as one strip, from "day starts at" for 24 hours (23 or 25 on
/// the days the clocks change).
fn timeline(ui: &mut Ui, snap: &Snapshot, day: &DayData, now: Timestamp, out: &mut Out) {
    let t = style::tokens(ui.visuals().dark_mode);
    let height = 30.0;
    let (rect, _) =
        ui.allocate_exact_size(vec2(ui.available_width(), height + 18.0), Sense::hover());
    let strip = Rect::from_min_size(rect.min, vec2(rect.width(), height));
    let painter = ui.painter_at(rect);
    painter.rect_filled(strip, 6.0, t.faint);

    let (start, end) = (day.range.0.as_second(), day.range.1.as_second());
    let length = (end - start).max(1) as f32;
    let x_of = |secs: i64| strip.left() + (secs - start) as f32 / length * strip.width();

    // A tick and a label every three hours.
    for h in (0..=24).step_by(3) {
        let at = day.range.0 + cook_core::jiff::SignedDuration::from_hours(h);
        let secs = at.as_second();
        if secs > end {
            break;
        }
        let x = x_of(secs);
        painter.vline(
            x,
            strip.bottom()..=strip.bottom() + 4.0,
            Stroke::new(1.0, t.weak),
        );
        if h < 24 {
            painter.text(
                pos2(x + 2.0, strip.bottom() + 4.0),
                Align2::LEFT_TOP,
                clock_time(at, snap.tz(), snap.settings.clock_24h),
                FontId::proportional(11.0),
                t.weak,
            );
        }
    }

    for (i, entry) in day.entries.iter().enumerate() {
        let part = day.part(entry, now);
        if part.secs() <= 0 {
            continue;
        }
        let x0 = x_of(part.start);
        let x1 = x_of(part.end).max(x0 + 2.0);
        let block = Rect::from_min_max(pos2(x0, strip.top() + 3.0), pos2(x1, strip.bottom() - 3.0));
        let color = snap
            .project(entry.project_id)
            .map_or(t.weak, |p| project_color(p.color));
        painter.rect_filled(block, 3.0, color);
        let response = ui.interact(block, ui.id().with(("timeline", i)), Sense::click());
        if response.clicked() {
            edit(entry, out);
        }
        if response.hovered() {
            response
                .on_hover_cursor(eframe::egui::CursorIcon::PointingHand)
                .on_hover_text(describe(snap, entry, &part));
        }
    }

    if day.range.0 <= now && now < day.range.1 {
        let x = x_of(now.as_second());
        painter.vline(
            x,
            strip.top() - 2.0..=strip.bottom() + 2.0,
            Stroke::new(2.0, t.text),
        );
    }
}

/// Selects an entry and opens the entry popup for it.
fn edit(entry: &Entry, out: &mut Out) {
    out.select = Some(Some(entry.id));
    out.edit = Some(entry.clone());
}

fn entries(
    ui: &mut Ui,
    snap: &Snapshot,
    day: &DayData,
    selected: Option<EntryId>,
    now: Timestamp,
    out: &mut Out,
) {
    let t = style::tokens(ui.visuals().dark_mode);
    ui.label(widgets::strong("Entries", 15.0));
    ui.add_space(2.0);
    if day.entries.is_empty() {
        ui.label(RichText::new("Nothing tracked on this day.").color(t.weak));
        return;
    }
    let row_height = 28.0;
    for entry in &day.entries {
        let part = day.part(entry, now);
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), row_height), Sense::click());
        if response.clicked() {
            edit(entry, out);
        }
        if !ui.is_rect_visible(rect) {
            continue;
        }
        if selected == Some(entry.id) {
            ui.painter()
                .rect_filled(rect, 5.0, ui.visuals().selection.bg_fill);
        } else if response.hovered() {
            ui.painter()
                .rect_filled(rect, 5.0, ui.visuals().widgets.hovered.weak_bg_fill);
        }
        let project = snap.project(entry.project_id);
        let color = project.map_or(t.weak, |p| project_color(p.color));
        let font = FontId::proportional(14.0);
        let mut x = rect.left() + 6.0;
        let times = time_range(snap, entry, &part);
        let p = ui.painter();
        let times_color = if entry.is_running() { t.accent } else { t.weak };
        p.text(
            pos2(x, rect.center().y),
            Align2::LEFT_CENTER,
            times,
            font.clone(),
            times_color,
        );
        x += 118.0;
        widgets::dot_at(ui, pos2(x + 4.0, rect.center().y), color);
        x += 16.0;

        let duration = format_hm(part.secs());
        let duration_galley = p.layout_no_wrap(duration, font.clone(), t.text);
        let duration_x = rect.right() - 6.0 - duration_galley.size().x;
        p.galley(
            pos2(duration_x, rect.center().y - duration_galley.size().y / 2.0),
            duration_galley,
            t.text,
        );

        let mut what = project.map_or_else(|| "?".to_owned(), |p| p.name.clone());
        if let Some(task) = &entry.task_title {
            what.push_str(" › ");
            what.push_str(task);
        }
        let text_rect =
            Rect::from_min_max(pos2(x, rect.top()), pos2(duration_x - 12.0, rect.bottom()));
        if entry.note.is_empty() {
            widgets::clipped_text(ui, text_rect, &what, font, t.text);
        } else {
            let mut job = eframe::egui::text::LayoutJob::default();
            job.append(
                &what,
                0.0,
                eframe::egui::TextFormat::simple(font.clone(), t.text),
            );
            job.append(
                &format!("  {}", entry.note),
                0.0,
                eframe::egui::TextFormat::simple(font, t.weak),
            );
            job.wrap = eframe::egui::text::TextWrapping::truncate_at_width(text_rect.width());
            let galley = ui.painter().layout_job(job);
            let pos = pos2(
                text_rect.left(),
                text_rect.center().y - galley.size().y / 2.0,
            );
            ui.painter_at(text_rect).galley(pos, galley, t.text);
        }
        if response.hovered() {
            response
                .on_hover_cursor(eframe::egui::CursorIcon::PointingHand)
                .on_hover_text(describe(snap, entry, &part));
        }
    }
}

fn summary(
    ui: &mut Ui,
    snap: &Snapshot,
    day: &DayData,
    totals: &super::data::DayTotals,
    out: &mut Out,
) {
    let t = style::tokens(ui.visuals().dark_mode);
    ui.label(widgets::strong("Projects", 15.0));
    ui.add_space(2.0);
    if totals.by_project.is_empty() {
        ui.label(RichText::new("No time yet.").color(t.weak));
    }
    for &(id, secs) in &totals.by_project {
        let project = snap.project(id);
        let color = project.map_or(t.weak, |p| project_color(p.color));
        let name = project.map_or("?", |p| p.name.as_str());
        let share = if totals.total_secs > 0 {
            secs as f32 / totals.total_secs as f32
        } else {
            0.0
        };
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
        let top = Rect::from_min_max(rect.min, pos2(rect.right(), rect.top() + 20.0));
        widgets::dot_at(ui, pos2(top.left() + 5.0, top.center().y), color);
        let hours = format!("{}  {:.0}%", format_hm(secs), share * 100.0);
        let p = ui.painter();
        p.text(
            pos2(top.right(), top.center().y),
            Align2::RIGHT_CENTER,
            &hours,
            FontId::proportional(13.0),
            t.weak,
        );
        let name_rect = Rect::from_min_max(
            pos2(top.left() + 16.0, top.top()),
            pos2(top.right() - 90.0, top.bottom()),
        );
        widgets::clipped_text(ui, name_rect, name, FontId::proportional(14.0), t.text);
        let bar = Rect::from_min_size(
            pos2(rect.left() + 16.0, rect.top() + 24.0),
            vec2(rect.width() - 16.0, 5.0),
        );
        ui.painter().rect_filled(bar, 2.5, t.faint);
        ui.painter().rect_filled(
            Rect::from_min_size(bar.min, vec2(bar.width() * share, bar.height())),
            2.5,
            color,
        );
        if response
            .on_hover_cursor(eframe::egui::CursorIcon::PointingHand)
            .clicked()
        {
            out.go = Some(View::Project(id));
        }
    }

    ui.add_space(14.0);
    ui.label(widgets::strong("Finished", 15.0));
    ui.add_space(2.0);
    if day.finished.is_empty() {
        ui.label(RichText::new("No tasks finished.").color(t.weak));
    }
    for task in &day.finished {
        let color = snap
            .project(task.project_id)
            .map_or(t.weak, |p| project_color(p.color));
        ui.horizontal(|ui| {
            widgets::dot(ui, color);
            ui.add(eframe::egui::Label::new(&task.title).truncate());
            if task.spent_secs >= 60 {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(format_hm(task.spent_secs)).color(t.weak));
                });
            }
        });
    }
}

/// `09:00 – 10:30`, `09:00 – now`, cut at the day's edges.
fn time_range(snap: &Snapshot, entry: &Entry, part: &Part) -> String {
    let tz = snap.tz();
    let h24 = snap.settings.clock_24h;
    let at = |secs: i64| {
        Timestamp::from_second(secs).map_or_else(|_| "?".to_owned(), |t| clock_time(t, tz, h24))
    };
    let end = if entry.is_running() && !part.cut_after {
        "now".to_owned()
    } else {
        at(part.end)
    };
    format!("{} – {end}", at(part.start))
}

/// The hover text: the whole entry, even where it crosses into another day.
fn describe(snap: &Snapshot, entry: &Entry, part: &Part) -> String {
    let name = snap
        .project(entry.project_id)
        .map_or("?", |p| p.name.as_str());
    let mut text = name.to_owned();
    if let Some(task) = &entry.task_title {
        text.push_str(" › ");
        text.push_str(task);
    }
    let tz = snap.tz();
    let h24 = snap.settings.clock_24h;
    let start = clock_time(entry.start, tz, h24);
    let end = entry
        .end
        .map_or_else(|| "now".to_owned(), |e| clock_time(e, tz, h24));
    text.push_str(&format!("\n{start} – {end}"));
    if part.cut_before {
        text.push_str(" (started the day before)");
    }
    if part.cut_after {
        text.push_str(" (goes on into the next day)");
    }
    if !entry.note.is_empty() {
        text.push('\n');
        text.push_str(&entry.note);
    }
    text
}
