//! Timer actions shared by the background process (`cook toggle`, the tray)
//! and the window process (the sidebar's Resume button).
#![cfg_attr(not(windows), allow(dead_code))]

use cook_core::{Db, Error, Result, Started};

/// Resumes the most recent entry with its project, task and note, like
/// "Resume" in the switcher (SPEC.md 4.2). If its task was deleted since,
/// the project is resumed without it. `None` when there's nothing to resume.
pub fn resume(db: &mut Db) -> Result<Option<Started>> {
    let Some(last) = db.last_entry()? else {
        return Ok(None);
    };
    match db.start(last.project_id, last.task_id, &last.note) {
        Err(Error::NotFound | Error::TaskNotInProject) if last.task_id.is_some() => {
            db.start(last.project_id, None, &last.note).map(Some)
        }
        other => other.map(Some),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cook_core::jiff::{Timestamp, ToSpan};

    #[test]
    fn resume_restarts_the_last_entry_and_drops_a_deleted_task() {
        let mut db = Db::open_in_memory().unwrap();
        let t0: Timestamp = "2026-11-25T08:00:00Z".parse().unwrap();
        db.set_clock(Some(t0));
        assert!(resume(&mut db).unwrap().is_none());

        let p = db.create_project("Webapp").unwrap();
        let task = db.create_task(p.id, "Fix login", None).unwrap();
        db.start(p.id, Some(task.id), "pairing").unwrap();
        db.set_clock(Some(t0 + 10.minutes()));
        db.stop().unwrap();

        db.set_clock(Some(t0 + 20.minutes()));
        let started = resume(&mut db).unwrap().unwrap();
        assert_eq!(started.entry.task_id, Some(task.id));
        assert_eq!(started.entry.note, "pairing");
        db.set_clock(Some(t0 + 30.minutes()));
        db.stop().unwrap();

        db.delete_task(task.id).unwrap();
        db.set_clock(Some(t0 + 40.minutes()));
        let started = resume(&mut db).unwrap().unwrap();
        assert_eq!(
            (started.entry.project_id, started.entry.task_id),
            (p.id, None)
        );
    }
}
