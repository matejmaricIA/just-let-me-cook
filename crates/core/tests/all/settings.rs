//! Settings and app state.

use cook_core::jiff::civil::Weekday;
use cook_core::{Settings, Theme};

use crate::common::*;

#[test]
fn settings_default_then_round_trip() {
    let mut db = db_at("2026-03-10 09:00");
    assert_eq!(db.settings().unwrap(), Settings::default());
    let s = Settings {
        hotkey: "Ctrl+Alt+Shift+F9".into(),
        idle_minutes: 0,
        day_start_minutes: 4 * 60 + 30,
        start_with_os: true,
        theme: Theme::System,
        week_start: Weekday::Sunday,
        clock_24h: false,
    };
    db.save_settings(&s).unwrap();
    assert_eq!(db.settings().unwrap(), s);
    let cal = db.calendar().unwrap();
    assert_eq!(cal.week_start(), Weekday::Sunday);
    assert_eq!(
        cal.date_of(at("2026-03-11 04:29")),
        cook_core::jiff::civil::date(2026, 3, 10)
    );
}

#[test]
fn app_state_is_a_plain_key_value_store() {
    let mut db = db_at("2026-03-10 09:00");
    assert_eq!(db.state("window").unwrap(), None);
    db.set_state("window", "10,10,800,600").unwrap();
    db.set_state("window", "20,20,800,600").unwrap();
    assert_eq!(
        db.state("window").unwrap().as_deref(),
        Some("20,20,800,600")
    );
    assert_eq!(db.last_seen().unwrap(), None);
}
