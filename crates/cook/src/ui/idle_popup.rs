//! The idle popup (SPEC.md 4.3): "You were idle from 14:05 to 14:47 (42
//! min)" or "Cook wasn't running from 18:02 to 09:14", about the timer's
//! project and task, with **Discard and continue** (the default),
//! **Discard and stop** and **Keep**.
//!
//! It appears the moment you touch the PC again, usually mid-keystroke in
//! another program, so it doesn't take the keyboard by itself (Decision 5):
//! a click answers it, and so does `Enter` once it has had the keyboard for
//! a frame, which the hotkey (or `cook switch`) gives it while a question
//! waits. `Esc`, or closing it, leaves the question waiting (Decision 6):
//! the timer keeps showing "idle since", and the popup comes back with the
//! main window or the hotkey. Answers go through [`Db::resolve_idle`]; they
//! aren't undo steps (Decision 8).

use cook_core::{Db, IdleChoice};
use eframe::egui::{
    self, Align, IconData, Key, Label, Layout, Modifiers, RichText, Stroke, StrokeKind, Ui,
    UiBuilder, ViewportBuilder, ViewportCommand,
};

use super::{
    search,
    style::{self, project_color},
    widgets,
};
use crate::idle::Question;

/// Window size in points.
pub const SIZE: [f32; 2] = [480.0, 150.0];

pub fn viewport() -> ViewportBuilder {
    ViewportBuilder::default()
        .with_title(super::title())
        .with_inner_size(SIZE)
        .with_always_on_top()
        .with_resizable(false)
        // Shown without taking the keyboard from the program in front.
        .with_active(false)
        // On its own it gets the exe's icon on its first frame; over the
        // main window, the window process gives it one (`App`).
        .with_icon(IconData::default())
}

// ---- the question and its answers (plain data) ----------------------------------

/// `Enter` answers only once the popup has had the keyboard for a frame,
/// so a key pressed in another program as the popup appears can't answer it.
#[derive(Clone, Copy, Debug, Default)]
pub struct EnterGate {
    frame: u64,
    /// The frame the popup got the keyboard in, while it has it.
    since: Option<u64>,
}

impl EnterGate {
    /// Call once a frame: whether this frame's `Enter` answers.
    pub fn frame(&mut self, focused: bool, enter: bool) -> bool {
        self.frame += 1;
        if !focused {
            self.since = None;
            return false;
        }
        let since = *self.since.get_or_insert(self.frame);
        enter && self.frame > since
    }

    /// Whether `Enter` would answer now.
    pub fn armed(&self) -> bool {
        self.since.is_some_and(|s| self.frame >= s)
    }
}

/// Applies an answer, then clears the question. `Keep` changes nothing.
pub fn answer(db: &mut Db, question: &Question, choice: IdleChoice) -> cook_core::Result<()> {
    let back = question.back.unwrap_or(question.from);
    db.resolve_idle(question.entry, question.from, back, choice)?;
    Question::clear(db)
}

pub struct IdlePopup {
    pub question: Question,
    /// "You were idle from 14:05 to 14:47 (42 min)".
    text: String,
    /// `Webapp › Fix login` and the project's color, if the entry exists.
    about: Option<(String, u8)>,
    gate: EnterGate,
    /// Give it the keyboard (the hotkey, or the main window opened).
    pub want_focus: bool,
    frames: u32,
    /// Where it shows over the main window (points), once placed.
    pub position: Option<eframe::egui::Pos2>,
    /// `core`'s refusal of an answer.
    pub error: Option<String>,
}

/// What the popup asks the window process to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Stay,
    /// `Esc` or closing it: the question waits.
    Close,
    Answer(IdleChoice),
}

impl IdlePopup {
    /// The popup for the waiting question, if there's one to answer.
    pub fn load(db: &Db) -> Option<Self> {
        let question = Question::load(db).ok()??;
        if !question.answerable() {
            return None;
        }
        let clock_24h = db.settings().map_or(true, |s| s.clock_24h);
        let text = question.describe(db.time_zone(), clock_24h);
        let entry = db.entry(question.entry).ok();
        let about = entry.and_then(|e| {
            let p = db.project(e.project_id).ok()?;
            Some((search::label(&p.name, e.task_title.as_deref()), p.color))
        });
        Some(Self {
            question,
            text,
            about,
            gate: EnterGate::default(),
            want_focus: false,
            frames: 0,
            position: None,
            error: None,
        })
    }

    /// After "changed" or a write: the question may have been answered or
    /// replaced. The same question keeps its keyboard state.
    pub fn reload(self, db: &Db) -> Option<Self> {
        let new = Self::load(db)?;
        Some(if new.question == self.question {
            Self {
                text: new.text,
                about: new.about,
                ..self
            }
        } else {
            new
        })
    }

    #[cfg(test)]
    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn show(&mut self, ui: &mut Ui) -> Outcome {
        let (enter, escape, focused, close) = ui.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::Enter),
                i.consume_key(Modifiers::NONE, Key::Escape),
                i.viewport().focused == Some(true),
                i.viewport().close_requested(),
            )
        });
        self.frames += 1;
        if self.want_focus && self.frames > 1 {
            // A frame after it was first drawn, so it comes after the main
            // window's own focus request.
            ui.ctx().send_viewport_cmd(ViewportCommand::Focus);
            self.want_focus = false;
        }
        if self.want_focus {
            ui.ctx().request_repaint();
        }
        // Enter picks the default (SPEC.md 4.3), once it has the keyboard.
        let mut choice = self
            .gate
            .frame(focused, enter)
            .then_some(IdleChoice::DiscardAndContinue);

        let t = style::tokens(ui.visuals().dark_mode);
        let rect = ui.max_rect();
        ui.painter().rect(
            rect,
            0.0,
            ui.visuals().window_fill,
            Stroke::new(1.0, t.faint),
            StrokeKind::Inside,
        );
        ui.scope_builder(
            UiBuilder::new()
                .max_rect(rect.shrink(16.0))
                .layout(Layout::top_down(Align::Min)),
            |ui| {
                if let Some((about, color)) = &self.about {
                    ui.horizontal(|ui| {
                        widgets::dot(ui, project_color(*color));
                        ui.add(Label::new(widgets::strong(about, 15.0).color(t.text)).truncate());
                    });
                }
                ui.label(RichText::new(&self.text).size(15.0));
                if let Some(error) = &self.error {
                    ui.label(RichText::new(error).color(t.danger));
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let main = egui::Button::new(
                        widgets::strong("Discard and continue", 14.0).color(t.on_accent),
                    )
                    .fill(t.accent);
                    let buttons = [
                        (
                            ui.add(main),
                            IdleChoice::DiscardAndContinue,
                            "Discard and continue",
                        ),
                        (
                            ui.button("Discard and stop"),
                            IdleChoice::DiscardAndStop,
                            "Discard and stop",
                        ),
                        (ui.button("Keep"), IdleChoice::Keep, "Keep"),
                    ];
                    for (response, answer, _label) in buttons {
                        #[cfg(any(debug_assertions, feature = "tour"))]
                        super::tour::note_spot(ui.ctx(), _label, response.rect.center());
                        if response.clicked() {
                            choice = Some(answer);
                        }
                    }
                });
                ui.add_space(6.0);
                let hint = if self.gate.armed() {
                    "Enter: Discard and continue \u{b7} Esc: answer later"
                } else {
                    "Until you answer, the timer shows \u{201c}idle since\u{201d}."
                };
                ui.label(RichText::new(hint).color(t.weak).size(12.0));
            },
        );
        match choice {
            Some(choice) => Outcome::Answer(choice),
            None if escape || close => Outcome::Close,
            None => Outcome::Stay,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::idle::Kind;
    use cook_core::jiff::{Timestamp, tz::TimeZone};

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

    #[test]
    fn enter_answers_only_once_the_popup_has_had_the_keyboard() {
        let mut gate = EnterGate::default();
        // Shown without the keyboard: Enter goes to another program.
        assert!(!gate.frame(false, true));
        assert!(!gate.armed());
        // The keyboard arrives with an Enter in the same frame: not yet.
        assert!(!gate.frame(true, true));
        assert!(gate.armed());
        assert!(!gate.frame(true, false));
        assert!(gate.frame(true, true));
        // Losing the keyboard disarms it again.
        assert!(!gate.frame(false, true));
        assert!(!gate.frame(true, true));
        assert!(gate.frame(true, true));
    }

    #[test]
    fn the_popup_describes_the_question_and_each_answer_goes_through_core() {
        let mut db = Db::open_in_memory().unwrap();
        db.set_time_zone(cet());
        let web = db.create_project("Webapp").unwrap();
        let login = db.create_task(web.id, "Fix login", None).unwrap();
        db.set_clock(Some(at("2026-11-25T13:00")));
        let entry = db.start(web.id, Some(login.id), "repro").unwrap().entry;
        db.set_clock(Some(at("2026-11-25T14:50")));
        assert!(IdlePopup::load(&db).is_none());

        // Still away: nothing to answer yet.
        let away = Question {
            entry: entry.id,
            kind: Kind::Idle,
            from: at("2026-11-25T14:05"),
            back: None,
        };
        away.save(&mut db).unwrap();
        assert!(IdlePopup::load(&db).is_none());

        let q = Question {
            back: Some(at("2026-11-25T14:47")),
            ..away
        };
        q.save(&mut db).unwrap();
        let popup = IdlePopup::load(&db).unwrap();
        assert_eq!(popup.text(), "You were idle from 14:05 to 14:47 (42 min)");
        assert_eq!(popup.about, Some(("Webapp › Fix login".into(), web.color)));
        let away = Question {
            kind: Kind::Away,
            ..q.clone()
        };
        away.save(&mut db).unwrap();
        assert_eq!(
            IdlePopup::load(&db).unwrap().text(),
            "Cook wasn't running from 14:05 to 14:47"
        );
        q.save(&mut db).unwrap();

        // Keep: nothing changes, and the question is gone.
        answer(&mut db, &q, IdleChoice::Keep).unwrap();
        assert!(IdlePopup::load(&db).is_none());
        assert_eq!(db.running().unwrap().unwrap().start, at("2026-11-25T13:00"));

        // Discard and continue: ends at 14:05, a new entry from 14:47 with
        // the same task and note.
        q.save(&mut db).unwrap();
        answer(&mut db, &q, IdleChoice::DiscardAndContinue).unwrap();
        assert_eq!(
            db.entry(entry.id).unwrap().end,
            Some(at("2026-11-25T14:05"))
        );
        let next = db.running().unwrap().unwrap();
        assert_eq!(
            (next.start, next.task_id, next.note.as_str()),
            (at("2026-11-25T14:47"), Some(login.id), "repro")
        );
        assert!(IdlePopup::load(&db).is_none());

        // Discard and stop: ends at the start of the idle time.
        let q = Question {
            entry: next.id,
            kind: Kind::Idle,
            from: at("2026-11-25T14:49:30"),
            back: Some(at("2026-11-25T14:50")),
        };
        q.save(&mut db).unwrap();
        // The same question again keeps its keyboard state; a new one doesn't.
        let mut popup = IdlePopup::load(&db).unwrap();
        popup.gate.frame(true, false);
        popup.gate.frame(true, false);
        let popup = popup.reload(&db).unwrap();
        assert!(popup.gate.armed());
        answer(&mut db, &q, IdleChoice::DiscardAndStop).unwrap();
        assert!(db.running().unwrap().is_none());
        assert_eq!(
            db.entry(next.id).unwrap().end,
            Some(at("2026-11-25T14:49:30"))
        );
        assert!(popup.reload(&db).is_none());
    }
}
