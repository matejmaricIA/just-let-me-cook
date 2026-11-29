//! Idle and away detection (SPEC.md 4.3): the rules, and the question the
//! background process hands to the window process.
//!
//! The background process runs it, only while a timer runs and the idle
//! threshold isn't 0. It goes through three states:
//! - **Watching.** It wakes when the heartbeat is due (once a minute) or
//!   when the threshold would be reached since the last input, but never
//!   twice within 30 s (SPEC.md 6). Each wake reads the time since the last
//!   keyboard or mouse input from the OS. The OS counts that time across
//!   sleep and hibernation, so a PC that slept shows up as idle since the
//!   last input before it slept, whatever the wall clock did meanwhile.
//! - **Away.** Once the threshold is reached, the [`Question`] is saved
//!   without a "back" time, and the timer shows "idle since 14:05". Nothing
//!   wakes the process until the OS reports the next input.
//! - **Asking.** That first input sets "back", and the background process
//!   asks the window process to show the popup ([`Command::Idle`]). The
//!   popup waits for the answer, applies it with [`Db::resolve_idle`],
//!   clears the question and tells the background process "changed".
//!
//! "Cook wasn't running" is found at startup: a running timer whose
//! heartbeat ([`Db::last_seen`]) is older than the threshold. That question
//! is asked straight away.
//!
//! The question lives in `app_state`, not in the IPC message, so it survives
//! the window process closing, and both processes show the same thing.
//!
//! [`Command::Idle`]: crate::ipc::Command::Idle
#![cfg_attr(not(windows), allow(dead_code))]

use cook_core::jiff::Timestamp;
use cook_core::jiff::tz::TimeZone;
use cook_core::{Db, EntryId, Result};

/// How often the heartbeat is saved while a timer runs (SPEC.md 4.3).
pub const HEARTBEAT_SECS: i64 = 60;
/// The fewest seconds between two checks while a timer runs (SPEC.md 6).
pub const MIN_CHECK_SECS: i64 = 30;

const KEY: &str = "idle_question";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// No keyboard or mouse input, with the PC on.
    Idle,
    /// The PC slept or shut down, or Cook wasn't running.
    Away,
}

/// What the idle popup asks about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    /// The entry that was running.
    pub entry: EntryId,
    pub kind: Kind,
    /// Where the idle or away time began: the last input, or the last
    /// heartbeat. Never before the entry's start.
    pub from: Timestamp,
    /// The first input, wake or startup after it. `None` while the user is
    /// still away: then there's nothing to answer yet.
    pub back: Option<Timestamp>,
}

impl Question {
    /// The waiting question, if any.
    pub fn load(db: &Db) -> Result<Option<Question>> {
        Ok(db.state(KEY)?.as_deref().and_then(Question::decode))
    }

    pub fn save(&self, db: &mut Db) -> Result<()> {
        db.set_state(KEY, &self.encode())
    }

    /// Called once the popup's answer is applied.
    pub fn clear(db: &mut Db) -> Result<()> {
        db.set_state(KEY, "")
    }

    /// `idle <entry> <from> <back or ->`, with times in Unix seconds.
    fn encode(&self) -> String {
        let kind = match self.kind {
            Kind::Idle => "idle",
            Kind::Away => "away",
        };
        let back = self
            .back
            .map_or_else(|| "-".to_owned(), |t| t.as_second().to_string());
        format!("{kind} {} {} {back}", self.entry, self.from.as_second())
    }

    fn decode(text: &str) -> Option<Question> {
        let mut parts = text.split(' ');
        let kind = match parts.next()? {
            "idle" => Kind::Idle,
            "away" => Kind::Away,
            _ => return None,
        };
        let entry = parts.next()?.parse().ok()?;
        let from = Timestamp::from_second(parts.next()?.parse().ok()?).ok()?;
        let back = match parts.next()? {
            "-" => None,
            secs => Some(Timestamp::from_second(secs.parse().ok()?).ok()?),
        };
        if parts.next().is_some() {
            return None;
        }
        Some(Question {
            entry,
            kind,
            from,
            back,
        })
    }

    /// Whether the popup can show: the user is back.
    pub fn answerable(&self) -> bool {
        self.back.is_some()
    }

    /// The popup's sentence (SPEC.md 4.3): "You were idle from 14:05 to
    /// 14:47 (42 min)" or "Cook wasn't running from 18:02 to 09:14".
    pub fn describe(&self, tz: &TimeZone, clock_24h: bool) -> String {
        let back = self.back.unwrap_or(self.from);
        let (from, to) = (
            clock_time(self.from, tz, clock_24h),
            clock_time(back, tz, clock_24h),
        );
        match self.kind {
            Kind::Idle => {
                let span = back.as_second() - self.from.as_second();
                format!("You were idle from {from} to {to} ({})", minutes(span))
            }
            Kind::Away => format!("Cook wasn't running from {from} to {to}"),
        }
    }
}

/// What the timer shows while a question waits (SPEC.md 4.3): the tray
/// tooltip and menu now, the main window and switcher from steps 3 and 5.
pub fn idle_since(from: Timestamp, tz: &TimeZone, clock_24h: bool) -> String {
    format!("idle since {}", clock_time(from, tz, clock_24h))
}

/// `14:05`, or `2:05 PM` with the 12-hour clock (SPEC.md 3).
pub fn clock_time(t: Timestamp, tz: &TimeZone, clock_24h: bool) -> String {
    let local = tz.to_datetime(t);
    let (h, m) = (local.hour(), local.minute());
    if clock_24h {
        format!("{h:02}:{m:02}")
    } else {
        let half = if h < 12 { "AM" } else { "PM" };
        format!("{}:{m:02} {half}", (h + 11) % 12 + 1)
    }
}

/// `42 min`, `1 h`, `2 h 5 min`.
fn minutes(secs: i64) -> String {
    let m = secs.max(0) / 60;
    match (m / 60, m % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

/// The entry a check is about: the running timer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Running {
    pub entry: EntryId,
    pub start: Timestamp,
}

/// A check while Watching: the question to save if the last input was at
/// least `threshold_secs` ago. `woke` says the PC resumed from sleep since
/// the last check, which makes it away time rather than idle time.
pub fn check(
    running: Running,
    now: Timestamp,
    idle_secs: i64,
    threshold_secs: i64,
    woke: bool,
) -> Option<Question> {
    if threshold_secs <= 0 || idle_secs < threshold_secs {
        return None;
    }
    let from = (now.as_second() - idle_secs).max(running.start.as_second());
    Some(Question {
        entry: running.entry,
        kind: if woke { Kind::Away } else { Kind::Idle },
        from: Timestamp::from_second(from).ok()?,
        back: None,
    })
}

/// At startup: the question if Cook wasn't running for at least the
/// threshold while a timer ran. `last_seen` is the heartbeat.
pub fn at_startup(
    running: Running,
    last_seen: Option<Timestamp>,
    now: Timestamp,
    threshold_secs: i64,
) -> Option<Question> {
    if threshold_secs <= 0 {
        return None;
    }
    let from = last_seen?.max(running.start);
    (now.as_second() - from.as_second() >= threshold_secs).then_some(Question {
        entry: running.entry,
        kind: Kind::Away,
        from,
        back: Some(now),
    })
}

/// Whether the heartbeat is due. A few seconds of slack, because timer
/// waits can end a little early, and a wake just short of the minute would
/// otherwise cost a second one.
pub fn heartbeat_due(now: Timestamp, last: Option<Timestamp>) -> bool {
    last.is_none_or(|t| now.as_second() - t.as_second() >= HEARTBEAT_SECS - 5)
}

/// When to check next while Watching: when the heartbeat is due, or just
/// after the threshold would be reached if no input comes, whichever is
/// first, but at least 30 s from now.
pub fn next_check(
    now: Timestamp,
    idle_secs: i64,
    threshold_secs: i64,
    last_heartbeat: Option<Timestamp>,
) -> Timestamp {
    let now_s = now.as_second();
    let heartbeat = last_heartbeat.map_or(now_s, |t| t.as_second() + HEARTBEAT_SECS);
    let idle = now_s + (threshold_secs - idle_secs).max(0) + 1;
    let at = heartbeat.min(idle).max(now_s + MIN_CHECK_SECS);
    Timestamp::from_second(at).unwrap_or(now)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> Timestamp {
        format!("2026-03-10T{s}Z").parse().unwrap()
    }

    fn entry() -> EntryId {
        "019a0000-0000-7000-8000-000000000001".parse().unwrap()
    }

    fn running(start: &str) -> Running {
        Running {
            entry: entry(),
            start: t(start),
        }
    }

    const MIN: i64 = 60;

    #[test]
    fn a_question_round_trips_through_app_state() {
        let mut db = Db::open_in_memory().unwrap();
        assert_eq!(Question::load(&db).unwrap(), None);
        let away = Question {
            entry: entry(),
            kind: Kind::Idle,
            from: t("14:05:00"),
            back: None,
        };
        away.save(&mut db).unwrap();
        assert_eq!(Question::load(&db).unwrap(), Some(away.clone()));
        let back = Question {
            kind: Kind::Away,
            back: Some(t("14:47:10")),
            ..away
        };
        back.save(&mut db).unwrap();
        assert_eq!(Question::load(&db).unwrap(), Some(back));
        Question::clear(&mut db).unwrap();
        assert_eq!(Question::load(&db).unwrap(), None);
    }

    #[test]
    fn garbage_in_app_state_is_no_question() {
        for bad in [
            "",
            "idle",
            "idle nope 1 -",
            "sleepy 019a0000-0000-7000-8000-000000000001 1 -",
            "idle 019a0000-0000-7000-8000-000000000001 1 2 3",
            "idle 019a0000-0000-7000-8000-000000000001 x -",
        ] {
            assert_eq!(Question::decode(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn the_popup_text_follows_the_spec() {
        let q = Question {
            entry: entry(),
            kind: Kind::Idle,
            from: t("14:05:00"),
            back: Some(t("14:47:30")),
        };
        assert_eq!(
            q.describe(&TimeZone::UTC, true),
            "You were idle from 14:05 to 14:47 (42 min)"
        );
        assert_eq!(
            q.describe(&TimeZone::UTC, false),
            "You were idle from 2:05 PM to 2:47 PM (42 min)"
        );
        let away = Question {
            kind: Kind::Away,
            from: t("18:02:00"),
            back: Some("2026-03-11T09:14:00Z".parse().unwrap()),
            ..q
        };
        assert_eq!(
            away.describe(&TimeZone::UTC, true),
            "Cook wasn't running from 18:02 to 09:14"
        );
        assert_eq!(
            idle_since(t("09:05:00"), &TimeZone::UTC, true),
            "idle since 09:05"
        );
        assert_eq!(clock_time(t("00:07:00"), &TimeZone::UTC, false), "12:07 AM");
        assert_eq!(clock_time(t("12:07:00"), &TimeZone::UTC, false), "12:07 PM");
        assert_eq!(minutes(2 * 3600 + 5 * MIN), "2 h 5 min");
        assert_eq!(minutes(3600), "1 h");
    }

    #[test]
    fn idle_starts_at_the_last_input() {
        let now = t("14:47:00");
        let r = running("09:00:00");
        assert_eq!(check(r, now, 14 * MIN, 15 * MIN, false), None);
        let q = check(r, now, 42 * MIN, 15 * MIN, false).unwrap();
        assert_eq!((q.kind, q.from, q.back), (Kind::Idle, t("14:05:00"), None));
        // After a wake from sleep it's away time.
        assert_eq!(
            check(r, now, 42 * MIN, 15 * MIN, true).unwrap().kind,
            Kind::Away
        );
        // A threshold of 0 turns it off.
        assert_eq!(check(r, now, 600 * MIN, 0, false), None);
    }

    #[test]
    fn idle_never_starts_before_the_entry() {
        // Started from a script while nobody was at the PC.
        let q = check(running("14:40:00"), t("14:47:00"), 42 * MIN, 5 * MIN, false).unwrap();
        assert_eq!(q.from, t("14:40:00"));
    }

    #[test]
    fn away_at_startup_uses_the_heartbeat() {
        let r = running("09:00:00");
        let now = t("18:30:00");
        let q = at_startup(r, Some(t("18:02:00")), now, 15 * MIN).unwrap();
        assert_eq!(
            (q.kind, q.from, q.back),
            (Kind::Away, t("18:02:00"), Some(now))
        );
        // A restart within the threshold, no heartbeat yet, or detection off.
        assert_eq!(at_startup(r, Some(t("18:20:00")), now, 15 * MIN), None);
        assert_eq!(at_startup(r, None, now, 15 * MIN), None);
        assert_eq!(at_startup(r, Some(t("18:02:00")), now, 0), None);
        // A heartbeat from before the entry started (left from an older
        // timer) counts from the entry's start.
        let q = at_startup(running("17:00:00"), Some(t("08:00:00")), now, 15 * MIN).unwrap();
        assert_eq!(q.from, t("17:00:00"));
    }

    #[test]
    fn checks_follow_the_heartbeat_and_the_threshold() {
        let now = t("10:00:00");
        // Active user: the heartbeat a minute after the last one.
        assert_eq!(
            next_check(now, 5, 15 * MIN, Some(t("09:59:30"))),
            t("10:00:30")
        );
        // Threshold close: just after it would be reached...
        assert_eq!(
            next_check(now, 14 * MIN, 15 * MIN, Some(t("10:00:00"))),
            t("10:01:00")
        );
        assert_eq!(
            next_check(now, 14 * MIN + 20, 15 * MIN, Some(t("10:00:00"))),
            t("10:00:41")
        );
        // ...but never sooner than 30 s.
        assert_eq!(
            next_check(now, 15 * MIN - 5, 15 * MIN, Some(t("10:00:00"))),
            t("10:00:30")
        );
        assert_eq!(next_check(now, 0, 15 * MIN, None), t("10:00:30"));
    }

    #[test]
    fn the_heartbeat_is_due_once_a_minute() {
        assert!(heartbeat_due(t("10:00:00"), None));
        assert!(!heartbeat_due(t("10:00:30"), Some(t("10:00:00"))));
        assert!(heartbeat_due(t("10:00:59"), Some(t("10:00:00"))));
        assert!(heartbeat_due(t("10:01:00"), Some(t("10:00:00"))));
    }
}
