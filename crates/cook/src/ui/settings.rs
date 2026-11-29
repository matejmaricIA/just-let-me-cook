//! The Settings screen (SPEC.md 4.9): the hotkey, the idle threshold, "day
//! starts at", start with Windows, the theme, the first day of the week, the
//! clock, and the data folder with Open data folder and Back up now.
//!
//! Every setting is saved as soon as it changes (step 7, Decision 4), as one
//! `Action::SaveSettings`, which the main window applies like any write and
//! follows with "changed": the background process then re-registers the
//! hotkey, reads the idle threshold and updates start with Windows. The
//! hotkey is recorded, not typed (Decision 2).
//!
//! The reading of what's typed and of the keys pressed is plain data, tested
//! below; [`show`] draws the screen.

use std::sync::mpsc;

use cook_core::jiff::civil::Weekday;
use cook_core::{Settings, Theme};
use eframe::egui::{self, Event, Id, Key, RichText, Stroke, TextEdit, Ui};

use super::{
    data::{Action, Snapshot},
    main_window::Out,
    style, timeparse, week, widgets,
};
use crate::hotkey::{self, Hotkey};

/// The recorder's word for [`hotkey::NEEDS_MODIFIERS`]: it can't see the
/// Win key.
const RECORD_NEEDS_MODIFIERS: &str = "Hold two of Ctrl, Alt and Shift with a letter, a digit or \
    Space, or press an F key, so the hotkey doesn't get in the way of typing.";

/// The highest idle threshold the field takes.
pub const MAX_IDLE_MINUTES: u32 = 999;

#[derive(Default)]
pub struct SettingsState {
    /// Waiting for the new hotkey's keys. The main window's shortcuts are
    /// off meanwhile, so they reach the recorder.
    pub recording: bool,
    /// Why the last combination pressed can't be the hotkey.
    refused: Option<&'static str>,
    idle: Field,
    day_start: Field,
    pub backup: Backup,
}

impl SettingsState {
    /// Leaving the screen: a recording or a half-typed value is dropped.
    pub fn left(&mut self) {
        self.recording = false;
        self.refused = None;
        self.idle = Field::default();
        self.day_start = Field::default();
    }
}

/// A text field's typing, while it differs from the saved value.
#[derive(Default)]
struct Field {
    text: Option<String>,
    problem: Option<String>,
}

/// Back up now (Decision 10): runs on a thread of its own.
#[derive(Default)]
pub enum Backup {
    #[default]
    Idle,
    Running(mpsc::Receiver<Result<String, String>>),
    /// The backup's file name, or why it failed.
    Done(Result<String, String>),
}

// ---- what's typed and pressed (plain data) ----------------------------------------

/// The idle threshold as typed: whole minutes, 0 turns detection off.
pub fn parse_idle(text: &str) -> Result<u32, String> {
    let text = text.trim();
    match text.parse::<u32>() {
        Ok(m) if m <= MAX_IDLE_MINUTES && !text.starts_with('+') => Ok(m),
        _ => Err(format!(
            "Type the minutes as a number from 0 to {MAX_IDLE_MINUTES}."
        )),
    }
}

/// "Day starts at" as typed (`4`, `4:30`, `430`, `4am`, like the entry
/// popup's times), in minutes after midnight.
pub fn parse_day_start(text: &str) -> Result<u16, String> {
    timeparse::parse_time(text)
        .map(|t| t.hour() as u16 * 60 + t.minute() as u16)
        .ok_or_else(|| "Type a time of day, such as 04:00.".to_owned())
}

/// "Day starts at" as shown, in the clock setting's format.
pub fn show_day_start(minutes: u16, clock_24h: bool) -> String {
    week::clock_label(i64::from(minutes) * 60, clock_24h)
}

/// What the keys pressed while recording mean.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Recorded {
    /// Nothing yet (only modifiers held, or no key).
    Nothing,
    Cancel,
    Hotkey(Hotkey),
    /// A key that can't be one, or too few modifiers (Decision 3).
    Refused(&'static str),
}

/// Reads one frame's key presses: the first non-modifier key with the
/// modifiers held. egui doesn't report the Win key, so combinations with it
/// can't be recorded.
pub fn record(events: &[Event]) -> Recorded {
    for event in events {
        let Event::Key {
            key,
            pressed: true,
            modifiers,
            ..
        } = event
        else {
            continue;
        };
        if *key == Key::Escape {
            return Recorded::Cancel;
        }
        let Some(key) = hotkey::Key::from_name(key.name()) else {
            return Recorded::Refused(hotkey::UNKNOWN_KEY);
        };
        let hotkey = Hotkey {
            // On Windows a real Ctrl sets both; `command` alone is how
            // egui's own shortcuts (and the tour) name it.
            ctrl: modifiers.ctrl || modifiers.command,
            alt: modifiers.alt,
            shift: modifiers.shift,
            win: false,
            key,
        };
        return match hotkey.check() {
            Ok(()) => Recorded::Hotkey(hotkey),
            Err(why) => Recorded::Refused(why),
        };
    }
    Recorded::Nothing
}

/// The line under the hotkey: what it does, or why it doesn't work.
/// `unavailable` is `app_state.hotkey_unavailable` (the background process
/// couldn't register it).
pub fn hotkey_note(settings: &Settings, unavailable: Option<&str>, demo: bool) -> (String, bool) {
    if demo {
        return (
            "Demo mode has no global hotkey, so it can't take your real one. Ctrl+K opens \
             the switcher in this window."
                .to_owned(),
            false,
        );
    }
    match unavailable {
        Some(h) if h == settings.hotkey => match Hotkey::parse(h).map(|k| k.check()) {
            Some(Ok(())) => (
                format!("{h} is used by another program. Choose another one."),
                true,
            ),
            Some(Err(why)) => (format!("{h} can't be the hotkey. {why}"), true),
            None => (
                format!("\"{h}\" isn't a hotkey. {}", hotkey::UNKNOWN_KEY),
                true,
            ),
        },
        _ => (
            "Opens the quick switcher from any program.".to_owned(),
            false,
        ),
    }
}

/// The settings with one change.
fn with(settings: &Settings, change: impl FnOnce(&mut Settings)) -> Settings {
    let mut s = settings.clone();
    change(&mut s);
    s
}

// ---- the screen ----------------------------------------------------------------------

/// What the screen needs besides the snapshot.
pub struct Context<'a> {
    pub data_dir: &'a str,
    pub demo: bool,
}

pub fn show(ui: &mut Ui, snap: &Snapshot, cx: &Context, state: &mut SettingsState, out: &mut Out) {
    let t = style::tokens(ui.visuals().dark_mode);
    let s = &snap.settings;
    if state.recording {
        // Before any widget: a key meant for the hotkey mustn't press a
        // button or move the keyboard focus.
        let events = ui.input(|i| i.events.clone());
        match record(&events) {
            Recorded::Nothing => {}
            Recorded::Cancel => state.recording = false,
            Recorded::Refused(why) => state.refused = Some(why),
            Recorded::Hotkey(h) => {
                state.recording = false;
                state.refused = None;
                let text = h.to_string();
                if text != s.hotkey {
                    out.actions
                        .push(Action::SaveSettings(with(s, |s| s.hotkey = text)));
                }
            }
        }
        ui.memory_mut(|m| {
            if let Some(id) = m.focused() {
                m.surrender_focus(id);
            }
        });
    }

    ui.heading("Settings");
    ui.add_space(14.0);
    let note = |ui: &mut Ui, text: &str, problem: bool| {
        let color = if problem { t.danger } else { t.weak };
        ui.label(RichText::new(text).color(color).size(12.5));
    };
    {
        {
            // ---- Hotkey
            row(ui, "Hotkey", |ui| {
                ui.horizontal(|ui| {
                    if state.recording {
                        egui::Frame::new()
                            .stroke(Stroke::new(1.5, t.accent))
                            .corner_radius(5)
                            .inner_margin(egui::Margin::symmetric(10, 3))
                            .show(ui, |ui| {
                                ui.label(RichText::new("Press the new keys…").color(t.accent));
                            });
                        let cancel = ui.button("Cancel");
                        if clickable(ui, cancel, "Cancel").clicked() {
                            state.recording = false;
                            state.refused = None;
                        }
                    } else {
                        ui.label(widgets::strong(&s.hotkey, 15.0));
                        let change = ui.add_enabled(!cx.demo, egui::Button::new("Change"));
                        if clickable(ui, change, "Change").clicked() {
                            state.recording = true;
                            state.refused = None;
                        }
                    }
                });
                if state.recording {
                    match state.refused {
                        Some(hotkey::NEEDS_MODIFIERS) => note(ui, RECORD_NEEDS_MODIFIERS, true),
                        Some(why) => note(ui, why, true),
                        None => note(
                            ui,
                            "Hold two of Ctrl, Alt and Shift and press a letter, a digit or \
                             Space, or press an F key. Esc cancels. A combination another \
                             program already uses doesn't show up here.",
                            false,
                        ),
                    }
                } else {
                    let (text, problem) =
                        hotkey_note(s, snap.hotkey_unavailable.as_deref(), cx.demo);
                    note(ui, &text, problem);
                }
            });

            // ---- Idle after
            row(ui, "Idle after", |ui| {
                ui.horizontal(|ui| {
                    let saved = s.idle_minutes.to_string();
                    if let Some(text) = field(ui, "idle-minutes", &mut state.idle, saved, 48.0) {
                        match parse_idle(&text) {
                            Ok(m) => {
                                state.idle = Field::default();
                                if m != s.idle_minutes {
                                    out.actions.push(Action::SaveSettings(with(s, |s| {
                                        s.idle_minutes = m;
                                    })));
                                }
                            }
                            Err(e) => state.idle.problem = Some(e),
                        }
                    }
                    ui.label("minutes");
                });
                match &state.idle.problem {
                    Some(p) => note(ui, p, true),
                    None if s.idle_minutes == 0 => {
                        note(ui, "Idle and away detection is off.", false);
                    }
                    None => note(
                        ui,
                        "Without input this long, Cook asks what to do with the time. 0 turns it off.",
                        false,
                    ),
                }
            });

            // ---- Day starts at
            row(ui, "Day starts at", |ui| {
                let saved = show_day_start(s.day_start_minutes, s.clock_24h);
                if let Some(text) = field(ui, "day-start", &mut state.day_start, saved, 72.0) {
                    match parse_day_start(&text) {
                        Ok(m) => {
                            state.day_start = Field::default();
                            if m != s.day_start_minutes {
                                out.actions.push(Action::SaveSettings(with(s, |s| {
                                    s.day_start_minutes = m;
                                })));
                            }
                        }
                        Err(e) => state.day_start.problem = Some(e),
                    }
                }
                match &state.day_start.problem {
                    Some(p) => note(ui, p, true),
                    None => note(
                        ui,
                        "Work before this counts toward the day before, for late nights.",
                        false,
                    ),
                }
            });

            // ---- Start with Windows
            row(ui, "Start with Windows", |ui| {
                let mut on = s.start_with_os;
                let check = ui.add_enabled(
                    !cx.demo,
                    egui::Checkbox::new(&mut on, "Start in the tray when you sign in"),
                );
                if clickable(ui, check, "Start with Windows").changed() {
                    out.actions
                        .push(Action::SaveSettings(with(s, |s| s.start_with_os = on)));
                }
                if cx.demo {
                    note(ui, "Not in demo mode.", false);
                }
            });

            // ---- Theme, week, clock
            row(ui, "Theme", |ui| {
                let theme = choice(
                    ui,
                    s.theme,
                    &[
                        (Theme::Dark, "Dark"),
                        (Theme::Light, "Light"),
                        (Theme::System, "System"),
                    ],
                );
                if let Some(theme) = theme {
                    out.actions
                        .push(Action::SaveSettings(with(s, |s| s.theme = theme)));
                }
            });

            row(ui, "Week starts on", |ui| {
                let week_start = choice(
                    ui,
                    s.week_start,
                    &[(Weekday::Monday, "Monday"), (Weekday::Sunday, "Sunday")],
                );
                if let Some(day) = week_start {
                    out.actions
                        .push(Action::SaveSettings(with(s, |s| s.week_start = day)));
                }
            });

            row(ui, "Clock", |ui| {
                let clock = choice(ui, s.clock_24h, &[(true, "24-hour"), (false, "12-hour")]);
                if let Some(h24) = clock {
                    out.actions
                        .push(Action::SaveSettings(with(s, |s| s.clock_24h = h24)));
                }
            });

            // ---- Data
            row(ui, "Data folder", |ui| {
                ui.label(RichText::new(cx.data_dir).color(t.text));
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    let open = ui.button("Open data folder");
                    if clickable(ui, open, "Open data folder").clicked() {
                        out.open_data_folder = true;
                    }
                    let running = matches!(state.backup, Backup::Running(_));
                    let backup = ui.add_enabled(!running, egui::Button::new("Back up now"));
                    if clickable(ui, backup, "Back up now").clicked() {
                        out.backup_now = true;
                    }
                });
                match &state.backup {
                    Backup::Idle if cx.demo => {
                        note(ui, "The demo makes no daily backups.", false);
                    }
                    Backup::Idle => note(
                        ui,
                        "Cook backs up once a day to backups and keeps the newest 14.",
                        false,
                    ),
                    Backup::Running(_) => note(ui, "Backing up…", false),
                    Backup::Done(Ok(name)) => note(ui, &format!("Saved backups\\{name}."), false),
                    Backup::Done(Err(e)) => note(ui, &format!("The backup failed: {e}"), true),
                }
            });
        }
    }
}

/// The labels' column, in points.
const LABEL_WIDTH: f32 = 170.0;

/// One setting: its name, lined up with the first line of what `add`
/// draws to its right (its control; a note may follow under it).
fn row(ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui)) {
    let t = style::tokens(ui.visuals().dark_mode);
    ui.horizontal_top(|ui| {
        let line = ui.spacing().interact_size.y;
        ui.allocate_ui_with_layout(
            egui::vec2(LABEL_WIDTH, line),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_min_size(egui::vec2(LABEL_WIDTH, line));
                ui.label(RichText::new(label).color(t.text).size(14.5));
            },
        );
        ui.vertical(add);
    });
    ui.add_space(14.0);
}

/// Notes a clickable widget for the developer tour's `click <label>`.
fn clickable(ui: &Ui, response: egui::Response, _label: &str) -> egui::Response {
    #[cfg(any(debug_assertions, feature = "tour"))]
    super::tour::note_spot(ui.ctx(), _label, response.rect.center());
    let _ = ui;
    response
}

/// Buttons for one of a few values, the current one selected; the value
/// clicked, if it's another.
fn choice<T: Copy + PartialEq>(ui: &mut Ui, current: T, options: &[(T, &str)]) -> Option<T> {
    let mut picked = None;
    ui.horizontal(|ui| {
        for &(value, label) in options {
            let response = ui.selectable_label(value == current, label);
            if clickable(ui, response, label).clicked() && value != current {
                picked = Some(value);
            }
        }
    });
    picked
}

/// A short text field showing `saved` until it's typed in. Returns the text
/// when it's committed (`Enter`, or clicking elsewhere); `Esc` goes back to
/// the saved value. A fixed id, since the note under it comes and goes.
fn field(ui: &mut Ui, id: &str, field: &mut Field, saved: String, width: f32) -> Option<String> {
    let mut text = field.text.clone().unwrap_or(saved);
    let response = ui.add(
        TextEdit::singleline(&mut text)
            .id(Id::new(("settings", id)))
            .desired_width(width),
    );
    let response = clickable(ui, response, id);
    if response.has_focus() || response.changed() {
        field.text = Some(text.clone());
    }
    if response.lost_focus() {
        if ui.input(|i| i.key_pressed(Key::Escape)) {
            *field = Field::default();
            return None;
        }
        return Some(text);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::Modifiers;

    #[test]
    fn idle_minutes_are_a_number_up_to_999() {
        assert_eq!(parse_idle("15"), Ok(15));
        assert_eq!(parse_idle(" 0 "), Ok(0));
        assert_eq!(parse_idle("999"), Ok(999));
        for bad in ["-1", "1000", "abc", "", "1.5", "+5"] {
            assert!(parse_idle(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn day_start_is_typed_like_the_entry_popups_times() {
        assert_eq!(parse_day_start("4"), Ok(240));
        assert_eq!(parse_day_start("4:30"), Ok(270));
        assert_eq!(parse_day_start("430"), Ok(270));
        assert_eq!(parse_day_start("4am"), Ok(240));
        assert_eq!(parse_day_start("00:00"), Ok(0));
        assert!(parse_day_start("25:00").is_err());
        assert!(parse_day_start("soon").is_err());
        assert_eq!(show_day_start(270, true), "04:30");
        assert_eq!(show_day_start(270, false), "4:30 AM");
        // What's shown reads back.
        assert_eq!(parse_day_start(&show_day_start(270, false)), Ok(270));
    }

    fn key(key: Key, modifiers: Modifiers) -> Event {
        Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    const CTRL_ALT: Modifiers = Modifiers {
        alt: true,
        ctrl: true,
        shift: false,
        mac_cmd: false,
        command: true,
    };

    #[test]
    fn the_recorder_reads_the_combination_pressed() {
        let shift = Modifiers {
            shift: true,
            ..CTRL_ALT
        };
        assert_eq!(
            record(&[Event::Text("k".into()), key(Key::K, shift)]),
            Recorded::Hotkey(Hotkey::parse("Ctrl+Alt+Shift+K").unwrap())
        );
        assert_eq!(
            record(&[key(Key::Space, CTRL_ALT)]),
            Recorded::Hotkey(Hotkey::parse("Ctrl+Alt+Space").unwrap())
        );
        assert_eq!(
            record(&[key(Key::F9, Modifiers::NONE)]),
            Recorded::Hotkey(Hotkey::parse("F9").unwrap())
        );
        assert_eq!(
            record(&[key(Key::Num7, CTRL_ALT)]),
            Recorded::Hotkey(Hotkey::parse("Ctrl+Alt+7").unwrap())
        );
        assert_eq!(
            record(&[key(Key::J, Modifiers::COMMAND | Modifiers::ALT)]),
            Recorded::Hotkey(Hotkey::parse("Ctrl+Alt+J").unwrap())
        );
        assert_eq!(
            record(&[key(Key::Escape, Modifiers::NONE)]),
            Recorded::Cancel
        );
        assert_eq!(
            record(&[key(Key::K, Modifiers::COMMAND)]),
            Recorded::Refused(hotkey::NEEDS_MODIFIERS)
        );
        assert_eq!(
            record(&[key(Key::ArrowUp, CTRL_ALT)]),
            Recorded::Refused(hotkey::UNKNOWN_KEY)
        );
        assert_eq!(record(&[Event::Text("x".into())]), Recorded::Nothing);
    }

    #[test]
    fn the_hotkey_note_says_when_its_taken() {
        let s = Settings::default();
        let (text, problem) = hotkey_note(&s, None, false);
        assert!(!problem && text.starts_with("Opens the quick switcher"));
        let (text, problem) = hotkey_note(&s, Some("Ctrl+Alt+Space"), false);
        assert!(problem);
        assert_eq!(
            text,
            "Ctrl+Alt+Space is used by another program. Choose another one."
        );
        // An older hotkey's failure doesn't count for the new one.
        assert!(!hotkey_note(&s, Some("Ctrl+Alt+K"), false).1);
        let typed = Settings {
            hotkey: "Ctrl+K".into(),
            ..Settings::default()
        };
        let (text, problem) = hotkey_note(&typed, Some("Ctrl+K"), false);
        assert!(
            problem && text.starts_with("Ctrl+K can't be the hotkey."),
            "{text}"
        );
        assert!(
            hotkey_note(&s, Some("Ctrl+Alt+Space"), true)
                .0
                .starts_with("Demo mode")
        );
    }
}
