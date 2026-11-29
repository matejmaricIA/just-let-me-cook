//! Splitting off idle and away time (SPEC.md 4.3).

use cook_core::IdleChoice::{DiscardAndContinue, DiscardAndStop, Keep};
use cook_core::{Db, Entry};

use crate::common::*;

/// A timer on Webapp › Fix login with a note, started at 09:00, and the
/// user back at 10:25 after being idle since 09:40.
fn idle_morning() -> (Db, Entry) {
    let mut db = db_at("2026-03-10 09:00");
    let p = db.create_project("Webapp").unwrap();
    let t = db.create_task(p.id, "Fix login", None).unwrap();
    let e = db.start(p.id, Some(t.id), "OAuth").unwrap().entry;
    set_now(&mut db, "2026-03-10 10:25:03");
    (db, e)
}

#[test]
fn discard_and_continue_splits_out_the_idle_time() {
    let (mut db, e) = idle_morning();
    let out = db
        .resolve_idle(
            e.id,
            at("2026-03-10 09:40"),
            at("2026-03-10 10:25"),
            DiscardAndContinue,
        )
        .unwrap();

    let trimmed = out.trimmed.unwrap();
    assert!(!trimmed.discarded);
    assert_eq!(db.entry(e.id).unwrap().end, Some(at("2026-03-10 09:40")));

    let next = out.continued.unwrap();
    assert_eq!(db.running().unwrap().unwrap(), next);
    assert_eq!(next.start, at("2026-03-10 10:25"));
    assert_eq!(
        (next.project_id, next.task_id, next.note.as_str()),
        (e.project_id, e.task_id, "OAuth")
    );
}

#[test]
fn discard_and_stop_ends_the_entry_where_idle_began() {
    let (mut db, e) = idle_morning();
    let out = db
        .resolve_idle(
            e.id,
            at("2026-03-10 09:40"),
            at("2026-03-10 10:25"),
            DiscardAndStop,
        )
        .unwrap();
    assert!(out.continued.is_none());
    assert_eq!(db.entry(e.id).unwrap().end, Some(at("2026-03-10 09:40")));
    assert!(db.running().unwrap().is_none());
}

#[test]
fn keep_changes_nothing() {
    let (mut db, e) = idle_morning();
    let out = db
        .resolve_idle(e.id, at("2026-03-10 09:40"), at("2026-03-10 10:25"), Keep)
        .unwrap();
    assert_eq!(out, Default::default());
    assert_eq!(db.running().unwrap().unwrap(), e);
}

#[test]
fn idle_within_the_first_minute_throws_the_entry_away() {
    let (mut db, e) = idle_morning();
    let out = db
        .resolve_idle(
            e.id,
            at("2026-03-10 09:00:40"),
            at("2026-03-10 10:25"),
            DiscardAndContinue,
        )
        .unwrap();
    assert!(out.trimmed.unwrap().discarded);
    assert!(db.entry(e.id).is_err());
    assert_eq!(out.continued.unwrap().start, at("2026-03-10 10:25"));
}

#[test]
fn idle_since_before_the_entry_started_discards_all_of_it() {
    // The user moved the running entry's start after the idle time began.
    let (mut db, e) = idle_morning();
    let out = db
        .resolve_idle(
            e.id,
            at("2026-03-10 08:00"),
            at("2026-03-10 10:25"),
            DiscardAndStop,
        )
        .unwrap();
    assert!(out.trimmed.unwrap().discarded);
    assert!(db.running().unwrap().is_none());
}

#[test]
fn away_time_uses_the_last_heartbeat() {
    // Cook wasn't running from 18:02 until the PC woke at 09:14 next day.
    let mut db = db_at("2026-03-10 16:00");
    let p = db.create_project("Thesis").unwrap();
    let e = db.start(p.id, None, "").unwrap().entry;
    set_now(&mut db, "2026-03-10 18:02");
    db.set_last_seen(db.now()).unwrap();

    set_now(&mut db, "2026-03-11 09:14");
    let last_seen = db.last_seen().unwrap().unwrap();
    assert_eq!(last_seen, at("2026-03-10 18:02"));
    let out = db
        .resolve_idle(e.id, last_seen, db.now(), DiscardAndContinue)
        .unwrap();
    assert_eq!(db.entry(e.id).unwrap().end, Some(at("2026-03-10 18:02")));
    assert_eq!(out.continued.unwrap().start, at("2026-03-11 09:14"));
}

#[test]
fn an_entry_stopped_while_the_popup_waited_is_still_trimmed_but_not_continued() {
    let (mut db, e) = idle_morning();
    set_now(&mut db, "2026-03-10 10:30");
    db.stop().unwrap(); // from the tray, ignoring the popup
    let out = db
        .resolve_idle(
            e.id,
            at("2026-03-10 09:40"),
            at("2026-03-10 10:25"),
            DiscardAndContinue,
        )
        .unwrap();
    assert_eq!(db.entry(e.id).unwrap().end, Some(at("2026-03-10 09:40")));
    assert!(out.continued.is_none());
    assert!(db.running().unwrap().is_none());
}

#[test]
fn another_timer_started_meanwhile_keeps_running() {
    let (mut db, e) = idle_morning();
    let other = db.create_project("Other").unwrap();
    set_now(&mut db, "2026-03-10 10:30");
    let b = db.start(other.id, None, "").unwrap().entry;
    let out = db
        .resolve_idle(
            e.id,
            at("2026-03-10 09:40"),
            at("2026-03-10 10:25"),
            DiscardAndContinue,
        )
        .unwrap();
    assert_eq!(db.entry(e.id).unwrap().end, Some(at("2026-03-10 09:40")));
    assert!(out.continued.is_none());
    assert_eq!(db.running().unwrap().unwrap().id, b.id);
}

#[test]
fn a_deleted_entry_is_left_alone() {
    let (mut db, e) = idle_morning();
    db.delete_entry(e.id).unwrap();
    let out = db
        .resolve_idle(
            e.id,
            at("2026-03-10 09:40"),
            at("2026-03-10 10:25"),
            DiscardAndContinue,
        )
        .unwrap();
    assert_eq!(out, Default::default());
    assert!(db.running().unwrap().is_none());
}

#[test]
fn the_idle_span_counts_for_nothing_in_stats() {
    let (mut db, e) = idle_morning();
    db.resolve_idle(
        e.id,
        at("2026-03-10 09:40"),
        at("2026-03-10 10:25"),
        DiscardAndContinue,
    )
    .unwrap();
    set_now(&mut db, "2026-03-10 11:00");
    let cal = db.calendar().unwrap();
    let day = cook_core::Period::day(cal.today(db.now()));
    // 09:00-09:40 plus 10:25-11:00.
    assert_eq!(
        db.stats(&cal, &day, None).unwrap().total_secs,
        40 * MIN + 35 * MIN
    );
}
