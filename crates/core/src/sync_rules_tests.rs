//! The sync-ready rules of SPEC.md 7.3, checked on the raw rows: UUIDv7 IDs,
//! `updated_at` in milliseconds, and tombstones with their content cleared.

use jiff::Timestamp;

use crate::{Db, EntryInput};

fn db_at(secs: i64) -> Db {
    let mut db = Db::open_in_memory().unwrap();
    db.set_clock(Some(
        Timestamp::from_millisecond(secs * 1000 + 123).unwrap(),
    ));
    db
}

fn one<T: rusqlite::types::FromSql>(db: &Db, sql: &str) -> T {
    db.conn.query_row(sql, [], |r| r.get(0)).unwrap()
}

#[test]
fn ids_are_uuid_v7_text() {
    let mut db = db_at(1_773_000_000);
    let p = db.create_project("A").unwrap();
    assert_eq!(p.id.0.get_version_num(), 7);
    let stored: String = one(&db, "SELECT id FROM projects");
    assert_eq!(stored, p.id.to_string());
    assert_eq!(stored.len(), 36);
}

#[test]
fn every_change_sets_updated_at_in_milliseconds() {
    let mut db = db_at(1_773_000_000);
    let p = db.create_project("A").unwrap();
    assert_eq!(
        one::<i64>(&db, "SELECT updated_at FROM projects"),
        1_773_000_000_123
    );
    assert_eq!(
        one::<i64>(&db, "SELECT created_at FROM projects"),
        1_773_000_000
    );
    db.set_clock(Some(
        Timestamp::from_millisecond(1_773_000_100_456).unwrap(),
    ));
    db.rename_project(p.id, "B").unwrap();
    assert_eq!(
        one::<i64>(&db, "SELECT updated_at FROM projects"),
        1_773_000_100_456
    );
}

#[test]
fn deletes_leave_tombstones_with_their_content_cleared() {
    let mut db = db_at(1_773_000_000);
    let p = db.create_project("Secret project").unwrap();
    db.set_project_notes(p.id, "secret notes").unwrap();
    let t = db.create_task(p.id, "Secret task", Some(3600)).unwrap();
    let start = Timestamp::from_second(1_772_990_000).unwrap();
    let e = db
        .add_entry(&EntryInput {
            project_id: p.id,
            task_id: Some(t.id),
            start,
            end: Some(Timestamp::from_second(1_772_993_600).unwrap()),
            note: "secret note".into(),
        })
        .unwrap();

    db.archive_project(p.id).unwrap();
    db.delete_project(p.id).unwrap();

    let project: (String, String, Option<i64>) = db
        .conn
        .query_row("SELECT name, notes, deleted_at FROM projects", [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .unwrap();
    assert_eq!(project, (String::new(), String::new(), Some(1_773_000_000)));
    let task: (String, Option<i64>, Option<i64>) = db
        .conn
        .query_row(
            "SELECT title, estimate_secs, deleted_at FROM tasks",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(task, (String::new(), None, Some(1_773_000_000)));
    let entry: (String, String, Option<i64>) = db
        .conn
        .query_row("SELECT id, note, deleted_at FROM entries", [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .unwrap();
    assert_eq!(
        entry,
        (e.id.to_string(), String::new(), Some(1_773_000_000))
    );
}

#[test]
fn a_discarded_short_entry_is_a_tombstone_too() {
    let mut db = db_at(1_773_000_000);
    let p = db.create_project("A").unwrap();
    db.start(p.id, None, "note").unwrap();
    db.set_clock(Some(Timestamp::from_second(1_773_000_030).unwrap()));
    assert!(db.stop().unwrap().unwrap().discarded);
    let row: (i64, String, Option<i64>) = db
        .conn
        .query_row("SELECT COUNT(*), note, deleted_at FROM entries", [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .unwrap();
    assert_eq!(row, (1, String::new(), Some(1_773_000_030)));
}
