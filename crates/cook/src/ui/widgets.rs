//! Small widgets the screens share. Icons are painted shapes rather than
//! glyphs, so they don't depend on what the UI font covers.

use eframe::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, FontId, Key, Modifiers, Pos2, Rect, Response,
    RichText, Sense, Shape, Stroke, TextEdit, Ui, Vec2, pos2, vec2,
};

use super::style;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Play,
    Stop,
    More,
    Plus,
    Left,
    Right,
    Down,
    Grip,
}

pub fn paint_icon(ui: &Ui, rect: Rect, icon: Icon, color: Color32) {
    let p = ui.painter();
    let c = rect.center();
    let s = rect.width().min(rect.height());
    match icon {
        Icon::Play => {
            let h = s * 0.30;
            p.add(Shape::convex_polygon(
                vec![
                    pos2(c.x - h * 0.75, c.y - h),
                    pos2(c.x + h, c.y),
                    pos2(c.x - h * 0.75, c.y + h),
                ],
                color,
                Stroke::NONE,
            ));
        }
        Icon::Stop => {
            let h = s * 0.22;
            p.rect_filled(Rect::from_center_size(c, Vec2::splat(2.0 * h)), 2.0, color);
        }
        Icon::More => {
            for dx in [-1.0, 0.0, 1.0] {
                p.circle_filled(pos2(c.x + dx * s * 0.2, c.y), s * 0.07, color);
            }
        }
        Icon::Plus => {
            let h = s * 0.25;
            let stroke = Stroke::new(1.6, color);
            p.line_segment([pos2(c.x - h, c.y), pos2(c.x + h, c.y)], stroke);
            p.line_segment([pos2(c.x, c.y - h), pos2(c.x, c.y + h)], stroke);
        }
        Icon::Left | Icon::Right => {
            let h = s * 0.18;
            let d = if icon == Icon::Left { -1.0 } else { 1.0 };
            p.add(Shape::line(
                vec![
                    pos2(c.x - d * h * 0.5, c.y - h),
                    pos2(c.x + d * h * 0.5, c.y),
                    pos2(c.x - d * h * 0.5, c.y + h),
                ],
                Stroke::new(1.8, color),
            ));
        }
        Icon::Down => {
            let h = s * 0.18;
            p.add(Shape::line(
                vec![
                    pos2(c.x - h, c.y - h * 0.5),
                    pos2(c.x, c.y + h * 0.5),
                    pos2(c.x + h, c.y - h * 0.5),
                ],
                Stroke::new(1.8, color),
            ));
        }
        Icon::Grip => {
            for dx in [-1.0, 1.0] {
                for dy in [-1.0, 0.0, 1.0] {
                    p.circle_filled(pos2(c.x + dx * 2.5, c.y + dy * 4.5), 1.3, color);
                }
            }
        }
    }
}

/// A square button with an icon, highlighted on hover.
pub fn icon_button(ui: &mut Ui, icon: Icon, color: Option<Color32>, tip: &str) -> Response {
    let size = Vec2::splat(ui.spacing().interact_size.y);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_rect_visible(rect) {
        let visuals = ui.style().interact(&response);
        if response.hovered() || response.has_focus() {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(5), visuals.weak_bg_fill);
        }
        let color = color.unwrap_or(visuals.fg_stroke.color);
        paint_icon(ui, rect, icon, color);
    }
    response
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(tip)
}

/// A filled circle in a project's color.
pub fn dot(ui: &mut Ui, color: Color32) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(10.0, 14.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 4.5, color);
    response
}

pub fn dot_at(ui: &Ui, center: Pos2, color: Color32) {
    ui.painter().circle_filled(center, 4.5, color);
}

/// Text in the semibold face.
pub fn strong(text: impl Into<String>, size: f32) -> RichText {
    RichText::new(text).family(style::strong()).size(size)
}

/// How a one-line edit ended this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edit {
    Typing,
    /// Enter, or clicking elsewhere.
    Commit,
    /// Esc.
    Cancel,
}

/// A one-line text being typed in place of a label: a new name, a rename,
/// an estimate.
pub struct LineEdit {
    pub text: String,
    /// Take the keyboard focus on the next frame (set when the edit starts).
    focus: bool,
}

impl LineEdit {
    pub fn new(text: impl Into<String>) -> Self {
        LineEdit {
            text: text.into(),
            focus: true,
        }
    }

    /// Enter or clicking away commits, Esc cancels.
    pub fn show(&mut self, ui: &mut Ui, hint: &str, width: f32) -> Edit {
        let response = ui.add(
            TextEdit::singleline(&mut self.text)
                .hint_text(RichText::new(hint).color(ui.visuals().weak_text_color()))
                .desired_width(width),
        );
        if std::mem::take(&mut self.focus) {
            response.request_focus();
            return Edit::Typing;
        }
        if response.lost_focus() {
            if ui.input(|i| i.key_pressed(Key::Escape)) {
                return Edit::Cancel;
            }
            return Edit::Commit;
        }
        if !response.has_focus() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            return Edit::Cancel;
        }
        Edit::Typing
    }
}

/// Paints `text` left-aligned in `rect`, cut with "…" if it doesn't fit.
pub fn clipped_text(ui: &Ui, rect: Rect, text: &str, font: FontId, color: Color32) {
    let painter = ui.painter_at(rect);
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width());
    let galley = painter.layout_job(job);
    let pos = Align2::LEFT_CENTER
        .align_size_within_rect(galley.size(), rect)
        .min;
    painter.galley(pos, galley, color);
}
