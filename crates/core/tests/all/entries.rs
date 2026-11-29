//! Time entry rules (SPEC.md 3): one timer, no overlaps, the 1-minute
//! minimum, no future entries.

use cook_core::{EntryInput, Error};

use crate::common::*;

// ---- one timer at a time ----------------------------------------------------

#[test]
fn start_creates_the_running_entry() {
    let mut db = db_at("2026-03-10 09:00");
    let (p, t) = project_with_task(&mut db, "Webapp");
    let started = db.start(p.id, Some(t.id), "  login\nbug ").unwrap();
    assert!(started.stopped.is_none());
    let running = db.running().unwrap().unwrap();
    assert_eq!(running, started.entry);
    assert_eq!(running.start, at("2026-03-10 09:00"));
    assert_eq!(running.end, None);
    assert_eq!(running.note, "login bug", "notes are one line");
    assert_eq!(running.task_title.as_deref(), Some("Webapp task"));

    set_now(&mut db, "2026-03-10 10:23");
    assert_eq!(running.duration_secs(db.now()), 83 * MIN);
}

#[test]
fn starting_a_timer_stops_the_running_one() {
    let mut db = db_at("2026-03-10 09:00");
    let (a, _) = project_with_task(&mut db, "A");
    let (b, _) = project_with_task(&mut db, "B");
    let first = db.start(a.id, None, "").unwrap().entry;

    set_now(&mut db, "2026-03-10 09:30");
    let second = db.start(b.id, None, "").unwrap();
    let stopped = second.stopped.unwrap();
    assert_eq!(stopped.entry.id, first.id);
    assert!(!stopped.discarded);
    assert_eq!(
        db.entry(first.id).unwrap().end,
        Some(at("2026-03-10 09:30"))
    );
    assert_eq!(second.entry.start, at("2026-03-10 09:30"));
    assert_eq!(db.running().unwrap().unwrap().id, second.entry.id);
}

#[test]
fn stop_with_nothing_running_does_nothing() {
    let mut db = db_at("2026-03-10 09:00");
    assert_eq!(db.stop().unwrap(), None);
}

// ---- the 1-minute minimum ---------------------------------------------------

#[test]
fn an_entry_under_a_minute_is_thrown_away_when_stopped() {
    let mut db = db_at("2026-03-10 09:00");
    let (p, _) = project_with_task(&mut db, "Webapp");
    let e = db.start(p.id, None, "oops").unwrap().entry;
    set_now(&mut db, "2026-03-10 09:00:59");
    let stopped = db.stop().unwrap().unwrap();
    assert!(stopped.discarded);
    assert!(matches!(db.entry(e.id), Err(Error::NotFound)));
    assert!(db.running().unwrap().is_none());
    assert!(
        db.entries_between(at("2026-03-10 00:00"), at("2026-03-11 00:00"))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn an_entry_of_exactly_a_minute_is_kept() {
    let mut db = db_at("2026-03-10 09:00");
    let (p, _) = project_with_task(&mut db, "Webapp");
    let e = db.start(p.id, None, "").unwrap().entry;
    set_now(&mut db, "2026-03-10 09:01");
    let stopped = db.stop().unwrap().unwrap();
    assert!(!stopped.discarded);
    assert_eq!(db.entry(e.id).unwrap().end, Some(at("2026-03-10 09:01")));
}

#[test]
fn switching_within_a_minute_discards_the_first_timer() {
    let mut db = db_at("2026-03-10 09:00");
    let (a, _) = project_with_task(&mut db, "A");
    let (b, _) = project_with_task(&mut db, "B");
    let first = db.start(a.id, None, "").unwrap().entry;
    set_now(&mut db, "2026-03-10 09:00:20");
    let second = db.start(b.id, None, "").unwrap();
    assert!(second.stopped.unwrap().discarded);
    assert!(matches!(db.entry(first.id), Err(Error::NotFound)));
    assert_eq!(second.entry.start, at("2026-03-10 09:00:20"));
}

#[test]
fn a_typed_entry_under_a_minute_is_refused() {
    let mut db = db_at("2026-03-10 12:00");
    let (p, _) = project_with_task(&mut db, "Webapp");
    let short = input(p.id, None, "2026-03-10 09:00", "2026-03-10 09:00:59");
    assert!(matches!(db.add_entry(&short), Err(Error::TooShort)));
    let ok = input(p.id, None, "2026-03-10 09:00", "2026-03-10 09:01");
    let e = db.add_entry(&ok).unwrap();
    let shrink = input(p.id, None, "2026-03-10 09:00:30", "2026-03-10 09:01");
    assert!(matches!(
        db.update_entry(e.id, &shrink),
        Err(Error::TooShort)
    ));
}

// ---- no overlaps ------------------------------------------------------------

#[test]
fn entries_may_touch_but_not_overlap() {
    let mut db = db_at("2026-03-10 18:00");
    let (p, _) = project_with_task(&mut db, "Webapp");
    add(&mut db, p.id, "2026-03-10 10:00", "2026-03-10 11:00");

    // Touching at either end is fine.
    add(&mut db, p.id, "2026-03-10 09:00", "2026-03-10 10:00");
    add(&mut db, p.id, "2026-03-10 11:00", "2026-03-10 12:00");

    for (start, end) in [
        ("2026-03-10 08:30", "2026-03-10 09:30"), // overlaps the start of 9-10
        ("2026-03-10 11:30", "2026-03-10 12:30"), // overlaps the end of 11-12
        ("2026-03-10 10:15", "2026-03-10 10:45"), // inside 10-11
        ("2026-03-10 08:00", "2026-03-10 13:00"), // around all three
        ("2026-03-10 10:00", "2026-03-10 11:00"), // identical
        ("2026-03-10 09:59", "2026-03-10 10:01"), // across a boundary
    ] {
        let r = db.add_entry(&input(p.id, None, start, end));
        assert!(
            matches!(r, Err(Error::Overlap { .. })),
            "{start}-{end}: {r:?}"
        );
    }
    assert_eq!(
        db.entries_between(at("2026-03-10 00:00"), at("2026-03-11 00:00"))
            .unwrap()
            .len(),
        3
    );
}

#[test]
fn the_running_timer_blocks_everything_after_its_start() {
    let mut db = db_at("2026-03-10 10:00");
    let (p, _) = project_with_task(&mut db, "Webapp");
    db.start(p.id, None, "").unwrap();
    set_now(&mut db, "2026-03-10 11:00");

    let inside = input(p.id, None, "2026-03-10 10:30", "2026-03-10 10:45");
    assert!(matches!(db.add_entry(&inside), Err(Error::Overlap { .. })));
    let across = input(p.id, None, "2026-03-10 09:30", "2026-03-10 10:01");
    assert!(matches!(db.add_entry(&across), Err(Error::Overlap { .. })));
    let before = input(p.id, None, "2026-03-10 09:00", "2026-03-10 10:00");
    db.add_entry(&before).unwrap();
}

#[test]
fn an_edit_that_would_overlap_is_refused_and_changes_nothing() {
    let mut db = db_at("2026-03-10 18:00");
    let (p, _) = project_with_task(&mut db, "Webapp");
    let a = add(&mut db, p.id, "2026-03-10 09:00", "2026-03-10 10:00");
    let b = add(&mut db, p.id, "2026-03-10 11:00", "2026-03-10 12:00");

    let onto_a = input(p.id, None, "2026-03-10 09:30", "2026-03-10 12:00");
    assert!(matches!(db.update_entry(b.id, &onto_a), Err(Error::Overlap { with }) if with == a.id));
    assert_eq!(db.entry(b.id).unwrap(), b);

    // Moving or resizing an entry over its own old time is fine.
    let moved = input(p.id, None, "2026-03-10 10:00", "2026-03-10 11:30");
    assert_eq!(
        db.update_entry(b.id, &moved).unwrap().start,
        at("2026-03-10 10:00")
    );
}

#[test]
fn the_running_entry_start_can_move_but_not_into_a_neighbor() {
    let mut db = db_at("2026-03-10 18:00");
    let (p, _) = project_with_task(&mut db, "Webapp");
    add(&mut db, p.id, "2026-03-10 09:00", "2026-03-10 10:00");
    set_now(&mut db, "2026-03-10 10:30");
    let running = db.start(p.id, None, "").unwrap().entry;
    set_now(&mut db, "2026-03-10 11:00");

    let mut edit = EntryInput::from(&running);
    edit.start = at("2026-03-10 09:45");
    assert!(matches!(
        db.update_entry(running.id, &edit),
        Err(Error::Overlap { .. })
    ));
    edit.start = at("2026-03-10 10:00");
    assert_eq!(
        db.update_entry(running.id, &edit).unwrap().start,
        at("2026-03-10 10:00")
    );
    edit.start = at("2026-03-10 11:30");
    assert!(matches!(
        db.update_entry(running.id, &edit),
        Err(Error::InFuture)
    ));

    // Its end can't be set by an edit, and a finished entry can't lose its end.
    edit.start = at("2026-03-10 10:00");
    edit.end = Some(at("2026-03-10 10:50"));
    assert!(matches!(
        db.update_entry(running.id, &edit),
        Err(Error::RunningMismatch)
    ));
    let done = db
        .entries_between(at("2026-03-10 09:00"), at("2026-03-10 09:01"))
        .unwrap()[0]
        .clone();
    let mut edit = EntryInput::from(&done);
    edit.end = None;
    assert!(matches!(
        db.update_entry(done.id, &edit),
        Err(Error::RunningMismatch)
    ));
}

#[test]
fn deleted_entries_free_their_time_and_undo_restores_them() {
    let mut db = db_at("2026-03-10 18:00");
    let (p, _) = project_with_task(&mut db, "Webapp");
    let a = add(&mut db, p.id, "2026-03-10 09:00", "2026-03-10 10:00");
    db.delete_entry(a.id).unwrap();
    assert!(matches!(db.entry(a.id), Err(Error::NotFound)));
    assert!(matches!(db.delete_entry(a.id), Err(Error::NotFound)));

    db.restore_entry(&a).unwrap();
    assert_eq!(db.entry(a.id).unwrap(), a);

    // Undo is refused when the time has been taken meanwhile.
    db.delete_entry(a.id).unwrap();
    let b = add(&mut db, p.id, "2026-03-10 09:30", "2026-03-10 10:30");
    assert!(matches!(db.restore_entry(&a), Err(Error::Overlap { with }) if with == b.id));
}

#[test]
fn entries_cant_be_in_the_future() {
    let mut db = db_at("2026-03-10 12:00");
    let (p, _) = project_with_task(&mut db, "Webapp");
    let ends_later = input(p.id, None, "2026-03-10 11:00", "2026-03-10 12:01");
    assert!(matches!(db.add_entry(&ends_later), Err(Error::InFuture)));
    let tomorrow = input(p.id, None, "2026-03-11 09:00", "2026-03-11 10:00");
    assert!(matches!(db.add_entry(&tomorrow), Err(Error::InFuture)));
    let up_to_now = input(p.id, None, "2026-03-10 11:00", "2026-03-10 12:00");
    db.add_entry(&up_to_now).unwrap();
}

#[test]
fn the_end_must_be_after_the_start() {
    let mut db = db_at("2026-03-10 12:00");
    let (p, _) = project_with_task(&mut db, "Webapp");
    for (s, e) in [
        ("2026-03-10 10:00", "2026-03-10 10:00"),
        ("2026-03-10 10:00", "2026-03-10 09:00"),
    ] {
        assert!(matches!(
            db.add_entry(&input(p.id, None, s, e)),
            Err(Error::EndBeforeStart)
        ));
    }
    let mut running = input(p.id, None, "2026-03-10 10:00", "2026-03-10 11:00");
    running.end = None;
    assert!(matches!(
        db.add_entry(&running),
        Err(Error::RunningMismatch)
    ));
}

#[test]
fn a_task_must_belong_to_the_entry_project() {
    let mut db = db_at("2026-03-10 12:00");
    let (a, _) = project_with_task(&mut db, "A");
    let (_, tb) = project_with_task(&mut db, "B");
    let wrong = input(a.id, Some(tb.id), "2026-03-10 10:00", "2026-03-10 11:00");
    assert!(matches!(db.add_entry(&wrong), Err(Error::TaskNotInProject)));
    assert!(matches!(
        db.start(a.id, Some(tb.id), ""),
        Err(Error::TaskNotInProject)
    ));
}

#[test]
fn a_backwards_clock_never_starts_a_timer_inside_an_entry() {
    let mut db = db_at("2026-03-10 10:30");
    let (p, _) = project_with_task(&mut db, "Webapp");
    let a = add(&mut db, p.id, "2026-03-10 09:00", "2026-03-10 10:00");
    set_now(&mut db, "2026-03-10 09:30"); // the clock jumped back
    let started = db.start(p.id, None, "").unwrap();
    assert_eq!(started.entry.start, a.end.unwrap());
}

#[test]
fn entries_between_includes_entries_crossing_the_range() {
    let mut db = db_at("2026-03-11 09:00");
    let (p, _) = project_with_task(&mut db, "Webapp");
    let night = add(&mut db, p.id, "2026-03-09 23:00", "2026-03-10 01:00");
    let day = add(&mut db, p.id, "2026-03-10 09:00", "2026-03-10 10:00");
    let late = add(&mut db, p.id, "2026-03-10 23:30", "2026-03-11 00:30");
    let running = db.start(p.id, None, "").unwrap().entry;
    set_now(&mut db, "2026-03-11 10:00");

    let ids = |from: &str, to: &str| -> Vec<_> {
        db.entries_between(at(from), at(to))
            .unwrap()
            .into_iter()
            .map(|e| e.id)
            .collect()
    };
    assert_eq!(
        ids("2026-03-10 00:00", "2026-03-11 00:00"),
        [night.id, day.id, late.id]
    );
    assert_eq!(
        ids("2026-03-11 00:00", "2026-03-12 00:00"),
        [late.id, running.id]
    );
    assert!(ids("2026-03-10 01:00", "2026-03-10 09:00").is_empty());
}

#[test]
fn notes_can_be_edited_while_running() {
    let mut db = db_at("2026-03-10 09:00");
    let (p, _) = project_with_task(&mut db, "Webapp");
    let e = db.start(p.id, None, "").unwrap().entry;
    db.set_note(e.id, "first line\r\nsecond").unwrap();
    assert_eq!(db.running().unwrap().unwrap().note, "first line second");
}

#[test]
fn project_log_pages_newest_first() {
    let mut db = db_at("2026-03-20 18:00");
    let (p, _) = project_with_task(&mut db, "Webapp");
    let (other, _) = project_with_task(&mut db, "Other");
    for day in 10..15 {
        add(
            &mut db,
            p.id,
            &format!("2026-03-{day} 09:00"),
            &format!("2026-03-{day} 10:00"),
        );
        add(
            &mut db,
            other.id,
            &format!("2026-03-{day} 11:00"),
            &format!("2026-03-{day} 12:00"),
        );
    }
    let page1 = db.project_entries(p.id, None, 3).unwrap();
    assert_eq!(
        page1.iter().map(|e| e.start).collect::<Vec<_>>(),
        [
            at("2026-03-14 09:00"),
            at("2026-03-13 09:00"),
            at("2026-03-12 09:00")
        ]
    );
    let page2 = db.project_entries(p.id, Some(page1[2].start), 3).unwrap();
    assert_eq!(page2.len(), 2);
    assert_eq!(page2[1].start, at("2026-03-10 09:00"));
}
