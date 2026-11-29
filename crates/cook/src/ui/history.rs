//! Undo and redo for entry edits (SPEC.md 4.6): one history for the
//! window, kept while it's open (SPEC.md 11). Each step remembers the entry
//! before and after, and goes back and forth through `core`:
//!
//! | Edit    | Undo                     | Redo                    |
//! |---------|--------------------------|-------------------------|
//! | Added   | `delete_entry`           | `restore_entry(added)`  |
//! | Changed | `restore_entry(before)`  | `restore_entry(after)`  |
//! | Deleted | `restore_entry(deleted)` | `delete_entry`          |
//!
//! The other process can change an entry meanwhile: the tray stops the
//! timer, an idle answer cuts it. Undoing a change puts back only the
//! fields that change touched, so undoing a moved start of a timer the tray
//! has since stopped keeps the stop. If the other process changed one of
//! those same fields, or the entry is gone, the step is refused and dropped
//! instead of overwriting what the other process did. Timer start and stop
//! aren't steps: the tray and the switcher do them too.

use cook_core::jiff::Timestamp;
use cook_core::{Db, Entry, EntryId, Error};

/// The most steps kept; older ones are forgotten.
const LIMIT: usize = 200;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Added(Entry),
    Changed { before: Entry, after: Entry },
    Deleted(Entry),
}

impl Step {
    fn id(&self) -> EntryId {
        match self {
            Step::Added(e) | Step::Deleted(e) => e.id,
            Step::Changed { after, .. } => after.id,
        }
    }
}

/// What an undo or redo did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// There was nothing to undo or redo.
    Nothing,
    /// The entry was put back, changed or deleted. `at` is its start, to
    /// show it.
    Done {
        entry: EntryId,
        at: Timestamp,
        alive: bool,
    },
    /// Refused, with the reason for the user; the step is dropped.
    Refused(String),
}

#[derive(Default)]
pub struct History {
    undo: Vec<Step>,
    redo: Vec<Step>,
}

impl History {
    /// A new edit. It drops what could be redone.
    pub fn record(&mut self, step: Step) {
        if let Step::Changed { before, after } = &step
            && same(before, after)
        {
            return;
        }
        self.redo.clear();
        push(&mut self.undo, step);
    }

    #[cfg(test)]
    fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    #[cfg(test)]
    fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self, db: &mut Db) -> Outcome {
        let Some(step) = self.undo.pop() else {
            return Outcome::Nothing;
        };
        match run(db, &step, false) {
            Ok(done) => {
                push(&mut self.redo, step);
                done
            }
            Err(why) => Outcome::Refused(format!("Can't undo: {why}")),
        }
    }

    pub fn redo(&mut self, db: &mut Db) -> Outcome {
        let Some(step) = self.redo.pop() else {
            return Outcome::Nothing;
        };
        match run(db, &step, true) {
            Ok(done) => {
                push(&mut self.undo, step);
                done
            }
            Err(why) => Outcome::Refused(format!("Can't redo: {why}")),
        }
    }
}

fn push(stack: &mut Vec<Step>, step: Step) {
    if stack.len() >= LIMIT {
        stack.remove(0);
    }
    stack.push(step);
}

/// Takes `step` back (`forward: false`) or does it again.
fn run(db: &mut Db, step: &Step, forward: bool) -> Result<Outcome, String> {
    let id = step.id();
    let current = match db.entry(id) {
        Ok(e) => Some(e),
        Err(Error::NotFound) => None,
        Err(e) => return Err(lower(&e)),
    };
    let done = |e: &Entry, alive| Outcome::Done {
        entry: e.id,
        at: e.start,
        alive,
    };
    let changed_elsewhere = || "that entry was changed elsewhere in the meantime.".to_owned();
    match (step, forward, current) {
        // Delete an entry: only if it's still as this step left it.
        (Step::Added(e), false, Some(cur)) | (Step::Deleted(e), true, Some(cur)) => {
            if !same(&cur, e) {
                return Err(changed_elsewhere());
            }
            db.delete_entry(id).map_err(|e| lower(&e))?;
            Ok(done(e, false))
        }
        // Put a deleted entry back.
        (Step::Added(e), true, None) | (Step::Deleted(e), false, None) => {
            db.restore_entry(e).map_err(|e| lower(&e))?;
            Ok(done(e, true))
        }
        (Step::Changed { before, after }, forward, Some(cur)) => {
            let (from, to) = if forward {
                (before, after)
            } else {
                (after, before)
            };
            let merged = merge(&cur, from, to).ok_or_else(changed_elsewhere)?;
            db.restore_entry(&merged).map_err(|e| lower(&e))?;
            Ok(done(&merged, true))
        }
        (Step::Added(_) | Step::Deleted(_), _, Some(_)) => Err(changed_elsewhere()),
        (_, _, None) => Err("that entry doesn't exist any more.".to_owned()),
    }
}

/// The fields a write sets (the task's title is only for display).
fn same(a: &Entry, b: &Entry) -> bool {
    (a.project_id, a.task_id, a.start, a.end, &a.note)
        == (b.project_id, b.task_id, b.start, b.end, &b.note)
}

/// `current` with each field that differs between `from` and `to` set to
/// `to`'s value, or `None` if one of those fields isn't `from`'s any more.
fn merge(current: &Entry, from: &Entry, to: &Entry) -> Option<Entry> {
    let mut out = current.clone();
    fn field<T: PartialEq + Clone>(out: &mut T, from: &T, to: &T) -> Option<()> {
        if from != to {
            if out != from {
                return None;
            }
            *out = to.clone();
        }
        Some(())
    }
    field(&mut out.project_id, &from.project_id, &to.project_id)?;
    field(&mut out.task_id, &from.task_id, &to.task_id)?;
    field(&mut out.start, &from.start, &to.start)?;
    field(&mut out.end, &from.end, &to.end)?;
    field(&mut out.note, &from.note, &to.note)?;
    Some(out)
}

/// `core`'s message, to follow "Can't undo: ".
fn lower(e: &Error) -> String {
    let text = e.to_string();
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_lowercase().chain(chars).collect(),
        None => text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cook_core::jiff::tz::TimeZone;
    use cook_core::{EntryInput, ProjectId};

    fn ts(utc: &str) -> Timestamp {
        format!("2026-11-25T{utc}:00Z").parse().unwrap()
    }

    fn db() -> (Db, ProjectId, ProjectId) {
        let mut db = Db::open_in_memory().unwrap();
        db.set_time_zone(TimeZone::UTC);
        db.set_clock(Some(ts("15:00")));
        let web = db.create_project("Webapp").unwrap().id;
        let thesis = db.create_project("Thesis").unwrap().id;
        (db, web, thesis)
    }

    fn input(project: ProjectId, from: &str, to: Option<&str>, note: &str) -> EntryInput {
        EntryInput {
            project_id: project,
            task_id: None,
            start: ts(from),
            end: to.map(ts),
            note: note.into(),
        }
    }

    /// What the window's actions do: write, then record the step.
    fn add(db: &mut Db, h: &mut History, i: EntryInput) -> Entry {
        let e = db.add_entry(&i).unwrap();
        h.record(Step::Added(e.clone()));
        e
    }

    fn change(db: &mut Db, h: &mut History, id: EntryId, i: EntryInput) -> Entry {
        let before = db.entry(id).unwrap();
        let after = db.update_entry(id, &i).unwrap();
        h.record(Step::Changed {
            before,
            after: after.clone(),
        });
        after
    }

    fn delete(db: &mut Db, h: &mut History, id: EntryId) {
        let e = db.entry(id).unwrap();
        db.delete_entry(id).unwrap();
        h.record(Step::Deleted(e));
    }

    fn times(db: &Db) -> Vec<(Timestamp, Option<Timestamp>, String)> {
        db.entries_between(ts("00:00"), ts("23:59"))
            .unwrap()
            .into_iter()
            .map(|e| (e.start, e.end, e.note))
            .collect()
    }

    #[test]
    fn each_kind_of_step_undoes_and_redoes() {
        let (mut db, web, _) = db();
        let mut h = History::default();
        assert_eq!(h.undo(&mut db), Outcome::Nothing);

        let e = add(&mut db, &mut h, input(web, "09:00", Some("10:00"), "first"));
        assert!(matches!(
            h.undo(&mut db),
            Outcome::Done { alive: false, .. }
        ));
        assert!(times(&db).is_empty());
        assert!(matches!(h.redo(&mut db), Outcome::Done { alive: true, .. }));
        // Back with its note, which the tombstone had cleared.
        assert_eq!(
            times(&db),
            [(ts("09:00"), Some(ts("10:00")), "first".into())]
        );

        change(
            &mut db,
            &mut h,
            e.id,
            input(web, "09:30", Some("10:45"), "first"),
        );
        assert_eq!(
            h.undo(&mut db),
            Outcome::Done {
                entry: e.id,
                at: ts("09:00"),
                alive: true
            }
        );
        assert_eq!(times(&db)[0].0, ts("09:00"));
        h.redo(&mut db);
        assert_eq!(
            times(&db)[0],
            (ts("09:30"), Some(ts("10:45")), "first".into())
        );

        delete(&mut db, &mut h, e.id);
        assert!(times(&db).is_empty());
        h.undo(&mut db);
        assert_eq!(
            times(&db),
            [(ts("09:30"), Some(ts("10:45")), "first".into())]
        );
        h.redo(&mut db);
        assert!(times(&db).is_empty());
        assert!(!h.can_redo());
    }

    #[test]
    fn a_chain_undoes_in_order_and_a_new_edit_drops_the_redo() {
        let (mut db, web, thesis) = db();
        let mut h = History::default();
        let e = add(&mut db, &mut h, input(web, "09:00", Some("10:00"), ""));
        change(
            &mut db,
            &mut h,
            e.id,
            input(web, "09:00", Some("11:00"), ""),
        );
        change(
            &mut db,
            &mut h,
            e.id,
            input(thesis, "09:00", Some("11:00"), "moved"),
        );
        let f = add(&mut db, &mut h, input(web, "12:00", Some("13:00"), ""));
        delete(&mut db, &mut h, f.id);

        for _ in 0..3 {
            assert!(matches!(h.undo(&mut db), Outcome::Done { .. }));
        }
        // Back to the second step: Webapp until 11:00, and no 12:00 entry.
        let now = db.entries_between(ts("00:00"), ts("23:59")).unwrap();
        assert_eq!(now.len(), 1);
        assert_eq!((now[0].project_id, now[0].end), (web, Some(ts("11:00"))));
        h.redo(&mut db);
        assert_eq!(db.entry(e.id).unwrap().project_id, thesis);
        assert!(h.can_redo());

        // A new edit: what's left to redo (adding 12:00, deleting it) goes.
        change(
            &mut db,
            &mut h,
            e.id,
            input(thesis, "08:00", Some("11:00"), "moved"),
        );
        assert!(!h.can_redo());
        assert_eq!(h.redo(&mut db), Outcome::Nothing);
        h.undo(&mut db);
        assert_eq!(db.entry(e.id).unwrap().start, ts("09:00"));
    }

    #[test]
    fn an_unchanged_edit_is_not_a_step() {
        let (mut db, web, _) = db();
        let mut h = History::default();
        let e = db
            .add_entry(&input(web, "09:00", Some("10:00"), ""))
            .unwrap();
        change(
            &mut db,
            &mut h,
            e.id,
            input(web, "09:00", Some("10:00"), ""),
        );
        assert!(!h.can_undo());
    }

    #[test]
    fn undoing_a_moved_start_keeps_the_trays_stop() {
        let (mut db, web, _) = db();
        let mut h = History::default();
        db.set_clock(Some(ts("14:00")));
        let running = db.start(web, None, "").unwrap().entry;
        db.set_clock(Some(ts("15:00")));
        change(&mut db, &mut h, running.id, input(web, "13:30", None, ""));
        // The other process stops it at 15:10.
        db.set_clock(Some(ts("15:10")));
        db.stop().unwrap();
        assert!(matches!(h.undo(&mut db), Outcome::Done { .. }));
        let e = db.entry(running.id).unwrap();
        assert_eq!((e.start, e.end), (ts("14:00"), Some(ts("15:10"))));
        // And redo moves the start again, still stopped.
        h.redo(&mut db);
        let e = db.entry(running.id).unwrap();
        assert_eq!((e.start, e.end), (ts("13:30"), Some(ts("15:10"))));
    }

    #[test]
    fn an_undo_is_refused_after_the_other_process_changed_the_entry() {
        let (mut db, web, thesis) = db();
        let mut h = History::default();
        let e = add(&mut db, &mut h, input(web, "09:00", Some("10:00"), ""));
        change(
            &mut db,
            &mut h,
            e.id,
            input(web, "09:00", Some("10:30"), ""),
        );
        // Elsewhere: the same end moved again.
        db.update_entry(e.id, &input(web, "09:00", Some("10:40"), ""))
            .unwrap();
        assert_eq!(
            h.undo(&mut db),
            Outcome::Refused(
                "Can't undo: that entry was changed elsewhere in the meantime.".into()
            )
        );
        assert_eq!(db.entry(e.id).unwrap().end, Some(ts("10:40")));
        // That step is dropped; the one before it (adding the entry) is
        // refused too, since the entry isn't as it was added.
        assert!(matches!(h.undo(&mut db), Outcome::Refused(_)));
        assert!(db.entry(e.id).is_ok());
        assert!(!h.can_undo());

        // A field the step didn't touch may change: undo still works.
        let f = add(&mut db, &mut h, input(web, "11:00", Some("12:00"), ""));
        change(
            &mut db,
            &mut h,
            f.id,
            input(thesis, "11:00", Some("12:00"), ""),
        );
        db.set_note(f.id, "typed elsewhere").unwrap();
        assert!(matches!(h.undo(&mut db), Outcome::Done { .. }));
        let f = db.entry(f.id).unwrap();
        assert_eq!((f.project_id, f.note.as_str()), (web, "typed elsewhere"));

        // Deleted elsewhere.
        let g = add(&mut db, &mut h, input(web, "13:00", Some("14:00"), ""));
        db.delete_entry(g.id).unwrap();
        assert_eq!(
            h.undo(&mut db),
            Outcome::Refused("Can't undo: that entry doesn't exist any more.".into())
        );
    }

    #[test]
    fn putting_an_entry_back_follows_the_rules() {
        let (mut db, web, _) = db();
        let mut h = History::default();
        let e = db
            .add_entry(&input(web, "09:00", Some("10:00"), ""))
            .unwrap();
        delete(&mut db, &mut h, e.id);
        // Meanwhile something else took that time.
        db.add_entry(&input(web, "09:30", Some("10:30"), ""))
            .unwrap();
        assert_eq!(
            h.undo(&mut db),
            Outcome::Refused("Can't undo: that overlaps another entry.".into())
        );
        assert!(!h.can_undo() && !h.can_redo());

        // A deleted running timer comes back running, unless another one
        // started since.
        db.set_clock(Some(ts("14:00")));
        let running = db.start(web, None, "").unwrap().entry;
        db.set_clock(Some(ts("15:00")));
        delete(&mut db, &mut h, running.id);
        assert!(matches!(h.undo(&mut db), Outcome::Done { .. }));
        assert_eq!(db.running().unwrap().unwrap().id, running.id);
        h.redo(&mut db);
        db.start(web, None, "").unwrap();
        assert!(matches!(h.undo(&mut db), Outcome::Refused(_)));
    }
}
