//! Two processes on one `cook.db` (SPEC.md 7.1), simulated with two handles.

use std::sync::{Arc, Barrier};
use std::thread;

use cook_core::Db;

use crate::common::*;

#[test]
fn each_handle_sees_the_other_writes() {
    let file = TempDb::new();
    let mut tray = Db::open(&file.0).unwrap();
    let mut window = Db::open(&file.0).unwrap();
    let a = tray.create_project("A").unwrap();
    let b = window.create_project("B").unwrap();

    let started = tray.start(a.id, None, "").unwrap().entry;
    assert_eq!(window.running().unwrap().unwrap().id, started.id);

    // The switcher in the window process starts another timer...
    let next = window.start(b.id, None, "").unwrap().entry;
    // ...and the tray sees the switch.
    assert_eq!(tray.running().unwrap().unwrap().id, next.id);
    assert_eq!(tray.projects().unwrap().len(), 2);
}

#[test]
fn concurrent_writers_wait_for_each_other_and_keep_the_rules() {
    let file = TempDb::new();
    let mut setup = Db::open(&file.0).unwrap();
    let a = setup.create_project("A").unwrap().id;
    let b = setup.create_project("B").unwrap().id;
    drop(setup);

    let barrier = Arc::new(Barrier::new(2));
    let handles: Vec<_> = [a, b]
        .into_iter()
        .map(|project| {
            let path = file.0.clone();
            let barrier = barrier.clone();
            thread::spawn(move || {
                let mut db = Db::open(&path).unwrap();
                barrier.wait();
                for _ in 0..40 {
                    db.start(project, None, "").unwrap();
                    db.set_note(db.running().unwrap().unwrap().id, "x").ok();
                }
            })
        })
        .collect();
    for h in handles {
        h.join().unwrap();
    }

    // Every start was within a second of the last, so every stop discarded
    // its entry: exactly one timer is left, and nothing overlaps.
    let db = Db::open(&file.0).unwrap();
    let running = db.running().unwrap().unwrap();
    let all = db
        .entries_between(at("2000-01-01 00:00"), at("2100-01-01 00:00"))
        .unwrap();
    assert_eq!(all, [running]);
}

#[test]
fn a_backup_is_a_full_copy_taken_while_the_other_handle_writes() {
    let file = TempDb::new();
    let copy = TempDb::new();
    let mut tray = Db::open(&file.0).unwrap();
    let mut window = Db::open(&file.0).unwrap();
    let p = window.create_project("Webapp").unwrap();
    let running = window.start(p.id, None, "OAuth").unwrap().entry;

    tray.backup_to(&copy.0).unwrap();
    // The live file is still writable by both afterwards.
    window.create_project("Thesis").unwrap();
    tray.set_last_seen(tray.now()).unwrap();

    let restored = Db::open(&copy.0).unwrap();
    let names: Vec<_> = restored
        .projects()
        .unwrap()
        .into_iter()
        .map(|p| p.name)
        .collect();
    assert_eq!(names, ["Webapp"]);
    assert_eq!(restored.running().unwrap().unwrap(), running);
    // VACUUM INTO refuses to overwrite: an existing file stays untouched.
    assert!(tray.backup_to(&copy.0).is_err());
}

#[test]
fn two_processes_creating_the_file_at_once_both_succeed() {
    for _ in 0..5 {
        let file = TempDb::new();
        let barrier = Arc::new(Barrier::new(2));
        let handles: Vec<_> = (0..2)
            .map(|_| {
                let path = file.0.clone();
                let barrier = barrier.clone();
                thread::spawn(move || {
                    barrier.wait();
                    let mut db = Db::open(&path).unwrap();
                    db.create_project("P").unwrap();
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
        let db = Db::open(&file.0).unwrap();
        assert_eq!(db.projects().unwrap().len(), 2);
    }
}
