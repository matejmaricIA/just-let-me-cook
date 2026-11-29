//! Time entries and their rules (SPEC.md 3, Time entries), and idle and away
//! splitting (SPEC.md 4.3).
//!
//! The rules the schema can't enforce live here:
//! - One timer at a time: starting one stops the current one. (The
//!   `one_running` index also enforces it, as a last line of defence.)
//! - No overlaps: a running entry counts as reaching into the future, so
//!   nothing can be added after its start.
//! - An entry shorter than a minute is thrown away when stopped, and a typed
//!   or dragged entry that short is refused.
//! - Entries can't start or end in the future.

use jiff::Timestamp;
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::db::{Now, get_opt_ts, get_ts, one_line};
use crate::projects::alive_project;
use crate::tasks::alive_task;
use crate::{Db, Entry, EntryId, EntryInput, Error, ProjectId, Result, Stopped, TaskId};

/// Shortest entry that's kept (SPEC.md 3).
pub const MIN_ENTRY_SECS: i64 = 60;

const ENTRY_SELECT: &str = "
SELECT e.id, e.project_id, e.task_id, e.started_at, e.ended_at, e.note, t.title
FROM entries e LEFT JOIN tasks t ON t.id = e.task_id AND t.deleted_at IS NULL";

fn entry_from_row(row: &Row<'_>) -> rusqlite::Result<Entry> {
    Ok(Entry {
        id: row.get(0)?,
        project_id: row.get(1)?,
        task_id: row.get(2)?,
        start: get_ts(row, 3)?,
        end: get_opt_ts(row, 4)?,
        note: row.get(5)?,
        task_title: row.get(6)?,
    })
}

/// A timer that was started, and the one it stopped, if any.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Started {
    pub entry: Entry,
    pub stopped: Option<Stopped>,
}

/// The three answers to the idle and away popup (SPEC.md 4.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdleChoice {
    /// End the entry where the idle time began, and start a new one with
    /// the same project, task and note at the moment the user came back.
    DiscardAndContinue,
    /// End the entry where the idle time began.
    DiscardAndStop,
    /// Change nothing.
    Keep,
}

/// What [`Db::resolve_idle`] did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IdleOutcome {
    /// The entry, cut back to where the idle time began. If that left less
    /// than a minute, it was thrown away.
    pub trimmed: Option<Stopped>,
    /// The new running entry, for "discard and continue".
    pub continued: Option<Entry>,
}

impl Db {
    /// The running timer, if any.
    pub fn running(&self) -> Result<Option<Entry>> {
        running_entry(&self.conn)
    }

    /// An entry that isn't deleted.
    pub fn entry(&self, id: EntryId) -> Result<Entry> {
        load_entry(&self.conn, id)
    }

    /// The most recently started entry, running or not: what "Resume"
    /// offers when nothing runs (SPEC.md 4.2).
    pub fn last_entry(&self) -> Result<Option<Entry>> {
        Ok(self
            .conn
            .prepare_cached(&format!(
                "{ENTRY_SELECT} WHERE e.deleted_at IS NULL ORDER BY e.started_at DESC LIMIT 1"
            ))?
            .query_row([], entry_from_row)
            .optional()?)
    }

    /// Entries that share any time with `[from, to)`, oldest first. An entry
    /// that crosses `from` or `to` is returned whole.
    pub fn entries_between(&self, from: Timestamp, to: Timestamp) -> Result<Vec<Entry>> {
        let (from, to) = (from.as_second(), to.as_second());
        self.read(|c, now| {
            let mut out = Vec::new();
            // Entries never overlap, so only the last one starting before
            // `from` can reach into the range.
            if let Some(e) = c
                .prepare_cached(&format!(
                    "{ENTRY_SELECT} WHERE e.deleted_at IS NULL AND e.started_at < ?1
                     ORDER BY e.started_at DESC LIMIT 1"
                ))?
                .query_row([from], entry_from_row)
                .optional()?
                && e.end.map_or(now.secs, Timestamp::as_second) > from
                && to > from
            {
                out.push(e);
            }
            let mut stmt = c.prepare_cached(&format!(
                "{ENTRY_SELECT} WHERE e.deleted_at IS NULL AND e.started_at >= ?1 AND e.started_at < ?2
                 ORDER BY e.started_at"
            ))?;
            for e in stmt.query_map([from, to], entry_from_row)? {
                out.push(e?);
            }
            Ok(out)
        })
    }

    /// A project's entries, newest first, for its Log tab: up to `limit`
    /// entries that started before `before` (or all, from the newest, if
    /// `None`). Pass the last entry's start to get the next page.
    pub fn project_entries(
        &self,
        project: ProjectId,
        before: Option<Timestamp>,
        limit: usize,
    ) -> Result<Vec<Entry>> {
        let before = before.map_or(i64::MAX, Timestamp::as_second);
        let mut stmt = self.conn.prepare_cached(&format!(
            "{ENTRY_SELECT} WHERE e.project_id = ?1 AND e.deleted_at IS NULL AND e.started_at < ?2
             ORDER BY e.started_at DESC LIMIT ?3"
        ))?;
        let rows = stmt.query_map(params![project, before, limit as i64], entry_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Starts a timer now, stopping the running one first (SPEC.md 3).
    pub fn start(
        &mut self,
        project: ProjectId,
        task: Option<TaskId>,
        note: &str,
    ) -> Result<Started> {
        let note = one_line(note);
        self.write(|c, now| {
            check_links(c, now, project, task, true)?;
            let stopped = stop_running(c, now)?;
            // Normally the newest entry is the one just stopped, which ended
            // now. If the clock went backwards, start where it ends instead
            // of inside it.
            let newest_end: Option<i64> = c
                .prepare_cached(
                    "SELECT ended_at FROM entries WHERE deleted_at IS NULL
                     ORDER BY started_at DESC LIMIT 1",
                )?
                .query_row([], |r| r.get(0))
                .optional()?
                .flatten();
            let start = now.secs.max(newest_end.unwrap_or(i64::MIN));
            let entry = insert(c, now, project, task, start, None, &note)?;
            Ok(Started { entry, stopped })
        })
    }

    /// Stops the running timer, if any. Under a minute, it's thrown away.
    pub fn stop(&mut self) -> Result<Option<Stopped>> {
        self.write(stop_running)
    }

    /// Sets an entry's note, running or not.
    pub fn set_note(&mut self, id: EntryId, note: &str) -> Result<()> {
        let note = one_line(note);
        self.write(|c, now| {
            let n = c.execute(
                "UPDATE entries SET note = ?2, updated_at = ?3 WHERE id = ?1 AND deleted_at IS NULL",
                params![id, note, now.ms],
            )?;
            if n == 0 { Err(Error::NotFound) } else { Ok(()) }
        })
    }

    /// Adds a finished entry, as when dragging across empty calendar space.
    pub fn add_entry(&mut self, input: &EntryInput) -> Result<Entry> {
        self.write(|c, now| {
            let (start, end, note) = validate(c, now, input, None, false)?;
            insert(c, now, input.project_id, input.task_id, start, end, &note)
        })
    }

    /// Changes an entry's project, task, start, end and note. The running
    /// entry keeps running: its start can move but it has no end to set.
    pub fn update_entry(&mut self, id: EntryId, input: &EntryInput) -> Result<Entry> {
        self.write(|c, now| {
            let current = load_entry(c, id)?;
            let (start, end, note) = validate(c, now, input, Some(id), current.is_running())?;
            c.execute(
                "UPDATE entries SET project_id = ?2, task_id = ?3, started_at = ?4, ended_at = ?5,
                   note = ?6, updated_at = ?7 WHERE id = ?1",
                params![
                    id,
                    input.project_id,
                    input.task_id,
                    start,
                    end,
                    note,
                    now.ms
                ],
            )?;
            load_entry(c, id)
        })
    }

    /// Deletes an entry. It stays as a tombstone with its note cleared
    /// (SPEC.md 7.3); [`Db::restore_entry`] undoes this.
    pub fn delete_entry(&mut self, id: EntryId) -> Result<()> {
        self.write(|c, now| {
            let n = c.execute(
                "UPDATE entries SET note = '', deleted_at = ?2, updated_at = ?3
                 WHERE id = ?1 AND deleted_at IS NULL",
                params![id, now.secs, now.ms],
            )?;
            if n == 0 { Err(Error::NotFound) } else { Ok(()) }
        })
    }

    /// Puts back an entry as it was before it was deleted or edited: for
    /// undo (SPEC.md 4.6). The same rules apply as to any edit.
    pub fn restore_entry(&mut self, entry: &Entry) -> Result<()> {
        self.write(|c, now| {
            let exists: bool = c.query_row(
                "SELECT EXISTS (SELECT 1 FROM entries WHERE id = ?1)",
                [entry.id],
                |r| r.get(0),
            )?;
            if !exists {
                return Err(Error::NotFound);
            }
            let input = EntryInput::from(entry);
            let (start, end, note) = validate(c, now, &input, Some(entry.id), entry.is_running())?;
            c.execute(
                "UPDATE entries SET project_id = ?2, task_id = ?3, started_at = ?4, ended_at = ?5,
                   note = ?6, deleted_at = NULL, updated_at = ?7 WHERE id = ?1",
                params![
                    entry.id,
                    input.project_id,
                    input.task_id,
                    start,
                    end,
                    note,
                    now.ms
                ],
            )?;
            Ok(())
        })
    }

    /// Applies the answer to the idle or away popup (SPEC.md 4.3).
    ///
    /// `idle_from` is the last input (idle) or the last heartbeat (away);
    /// `back_at` is the first input, wake or startup after it. The entry is
    /// normally the running one. If it was stopped while the popup waited,
    /// it's still cut back to `idle_from`, but nothing is continued.
    pub fn resolve_idle(
        &mut self,
        id: EntryId,
        idle_from: Timestamp,
        back_at: Timestamp,
        choice: IdleChoice,
    ) -> Result<IdleOutcome> {
        if choice == IdleChoice::Keep {
            return Ok(IdleOutcome::default());
        }
        self.write(|c, now| {
            let entry = match load_entry(c, id) {
                Ok(e) => e,
                Err(Error::NotFound) => return Ok(IdleOutcome::default()),
                Err(e) => return Err(e),
            };
            let start = entry.start.as_second();
            let idle_from = idle_from.as_second().clamp(start, now.secs.max(start));
            let back_at = back_at
                .as_second()
                .clamp(idle_from, now.secs.max(idle_from));
            let was_running = entry.is_running();
            let end = entry.end.map_or(now.secs, Timestamp::as_second);

            let mut outcome = IdleOutcome::default();
            if end > idle_from || was_running {
                outcome.trimmed = Some(end_entry(c, now, entry.clone(), idle_from)?);
            }
            if choice == IdleChoice::DiscardAndContinue && was_running {
                if let Some(other) = find_overlap(c, back_at, None, None)? {
                    return Err(Error::Overlap { with: other });
                }
                outcome.continued = Some(insert(
                    c,
                    now,
                    entry.project_id,
                    entry.task_id,
                    back_at,
                    None,
                    &entry.note,
                )?);
            }
            Ok(outcome)
        })
    }
}

pub(crate) fn running_entry(c: &Connection) -> Result<Option<Entry>> {
    Ok(c.prepare_cached(&format!(
        "{ENTRY_SELECT} WHERE e.ended_at IS NULL AND e.deleted_at IS NULL"
    ))?
    .query_row([], entry_from_row)
    .optional()?)
}

pub(crate) fn load_entry(c: &Connection, id: EntryId) -> Result<Entry> {
    Ok(c.prepare_cached(&format!(
        "{ENTRY_SELECT} WHERE e.id = ?1 AND e.deleted_at IS NULL"
    ))?
    .query_row([id], entry_from_row)?)
}

/// Stops the running entry at now, if there is one.
pub(crate) fn stop_running(c: &Connection, now: Now) -> Result<Option<Stopped>> {
    match running_entry(c)? {
        Some(e) => Ok(Some(end_entry(c, now, e, now.secs)?)),
        None => Ok(None),
    }
}

/// Ends `entry` at `end`, or throws it away if that leaves less than a
/// minute.
fn end_entry(c: &Connection, now: Now, mut entry: Entry, end: i64) -> Result<Stopped> {
    let discarded = end - entry.start.as_second() < MIN_ENTRY_SECS;
    let end = end.max(entry.start.as_second());
    if discarded {
        c.execute(
            "UPDATE entries SET ended_at = ?2, note = '', deleted_at = ?3, updated_at = ?4 WHERE id = ?1",
            params![entry.id, end, now.secs, now.ms],
        )?;
    } else {
        c.execute(
            "UPDATE entries SET ended_at = ?2, updated_at = ?3 WHERE id = ?1",
            params![entry.id, end, now.ms],
        )?;
    }
    entry.end = Some(crate::db::ts(end)?);
    Ok(Stopped { entry, discarded })
}

fn insert(
    c: &Connection,
    now: Now,
    project: ProjectId,
    task: Option<TaskId>,
    start: i64,
    end: Option<i64>,
    note: &str,
) -> Result<Entry> {
    let id = EntryId::new();
    c.execute(
        "INSERT INTO entries (id, project_id, task_id, started_at, ended_at, note, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![id, project, task, start, end, note, now.secs, now.ms],
    )?;
    load_entry(c, id)
}

/// The project must exist, and the task must belong to it. A running entry
/// can't be on an archived project.
fn check_links(
    c: &Connection,
    now: Now,
    project: ProjectId,
    task: Option<TaskId>,
    running: bool,
) -> Result<()> {
    let p = alive_project(c, project)?;
    if running && p.is_archived() {
        return Err(Error::ProjectArchived);
    }
    if let Some(task) = task
        && alive_task(c, task, now.secs)?.project_id != project
    {
        return Err(Error::TaskNotInProject);
    }
    Ok(())
}

/// Checks an edit against every rule. Returns start, end and the cleaned
/// note.
fn validate(
    c: &Connection,
    now: Now,
    input: &EntryInput,
    this: Option<EntryId>,
    running: bool,
) -> Result<(i64, Option<i64>, String)> {
    check_links(c, now, input.project_id, input.task_id, running)?;
    let start = input.start.as_second();
    let end = input.end.map(Timestamp::as_second);
    match end {
        None if !running => return Err(Error::RunningMismatch),
        Some(_) if running => return Err(Error::RunningMismatch),
        Some(end) if end <= start => return Err(Error::EndBeforeStart),
        Some(end) if end > now.secs => return Err(Error::InFuture),
        Some(end) if end - start < MIN_ENTRY_SECS => return Err(Error::TooShort),
        _ if start > now.secs => return Err(Error::InFuture),
        _ => {}
    }
    if let Some(other) = find_overlap(c, start, end, this)? {
        return Err(Error::Overlap { with: other });
    }
    Ok((start, end, one_line(&input.note)))
}

/// An entry other than `this` that shares time with `[start, end)`, where a
/// missing end (a running entry) reaches forever.
///
/// Relies on the entries in the database not overlapping each other: then
/// only the last entry starting before `start` can reach past it.
pub(crate) fn find_overlap(
    c: &Connection,
    start: i64,
    end: Option<i64>,
    this: Option<EntryId>,
) -> Result<Option<EntryId>> {
    let starts_inside: Option<EntryId> = c
        .prepare_cached(
            "SELECT id FROM entries WHERE deleted_at IS NULL
               AND started_at >= ?1 AND started_at < ?2 AND id IS NOT ?3 LIMIT 1",
        )?
        .query_row(params![start, end.unwrap_or(i64::MAX), this], |r| r.get(0))
        .optional()?;
    if starts_inside.is_some() {
        return Ok(starts_inside);
    }
    let before: Option<(EntryId, Option<i64>)> = c
        .prepare_cached(
            "SELECT id, ended_at FROM entries WHERE deleted_at IS NULL
               AND started_at < ?1 AND id IS NOT ?2 ORDER BY started_at DESC LIMIT 1",
        )?
        .query_row(params![start, this], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    Ok(before.and_then(|(id, ended)| match ended {
        Some(ended) if ended <= start => None,
        _ => Some(id),
    }))
}
