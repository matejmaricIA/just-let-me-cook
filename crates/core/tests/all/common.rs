//! Shared test helpers. Times are written as local wall-clock strings in a
//! fixed Central European zone with daylight saving, so tests don't depend on
//! the machine's time zone.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use cook_core::jiff::Timestamp;
use cook_core::jiff::civil::DateTime;
use cook_core::jiff::tz::TimeZone;
use cook_core::{Db, EntryInput, Project, ProjectId, Task, TaskId};

pub const MIN: i64 = 60;
pub const H: i64 = 3600;

/// Central European Time: DST from the last Sunday of March 02:00 to the last
/// Sunday of October 03:00 (in 2026: March 29 and October 25).
pub fn cet() -> TimeZone {
    TimeZone::posix("CET-1CEST,M3.5.0,M10.5.0/3").unwrap()
}

/// A local time in `tz`, such as "2026-03-10 09:00" or "2026-03-10 09:00:30".
pub fn at_in(tz: &TimeZone, local: &str) -> Timestamp {
    let dt: DateTime = local.parse().unwrap();
    tz.to_ambiguous_timestamp(dt).compatible().unwrap()
}

/// A local CET time.
pub fn at(local: &str) -> Timestamp {
    at_in(&cet(), local)
}

/// An in-memory database in CET with the clock frozen at `now`.
pub fn db_at(now: &str) -> Db {
    let mut db = Db::open_in_memory().unwrap();
    db.set_time_zone(cet());
    db.set_clock(Some(at(now)));
    db
}

pub fn set_now(db: &mut Db, local: &str) {
    db.set_clock(Some(at(local)));
}

/// A project with one task.
pub fn project_with_task(db: &mut Db, name: &str) -> (Project, Task) {
    let p = db.create_project(name).unwrap();
    let t = db.create_task(p.id, &format!("{name} task"), None).unwrap();
    (p, t)
}

pub fn input(project: ProjectId, task: Option<TaskId>, start: &str, end: &str) -> EntryInput {
    EntryInput {
        project_id: project,
        task_id: task,
        start: at(start),
        end: Some(at(end)),
        note: String::new(),
    }
}

/// Adds a finished entry from local times.
pub fn add(db: &mut Db, project: ProjectId, start: &str, end: &str) -> cook_core::Entry {
    db.add_entry(&input(project, None, start, end)).unwrap()
}

/// A fresh database file path in the temp folder, deleted with its WAL
/// files when dropped.
pub struct TempDb(pub PathBuf);

impl TempDb {
    pub fn new() -> TempDb {
        static N: AtomicU32 = AtomicU32::new(0);
        let name = format!(
            "cook-core-test-{}-{}-{}.db",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed),
            Timestamp::now().as_nanosecond()
        );
        TempDb(std::env::temp_dir().join(name))
    }
}

impl Drop for TempDb {
    fn drop(&mut self) {
        for suffix in ["", "-wal", "-shm"] {
            let mut p = self.0.clone().into_os_string();
            p.push(suffix);
            let _ = std::fs::remove_file(p);
        }
    }
}
