//! Tasks: a flat checklist per project (SPEC.md 3, Tasks).

use std::collections::HashMap;

use jiff::Timestamp;
use rusqlite::{Connection, Row, Statement, ToSql, params};

use crate::db::{clean_name, get_opt_ts, get_ts, ts};
use crate::projects::alive_project;
use crate::{Db, Error, ProjectId, Result, Task, TaskId};

/// One task with its time. `?1` is now, in Unix seconds, for the running
/// entry's share of `spent_secs`. A running entry that starts after now
/// (the clock went back) counts as zero.
const TASK_SELECT: &str = "
SELECT t.id, t.project_id, t.title, t.estimate_secs, t.sort_order, t.done_at, t.created_at,
  (SELECT COALESCE(SUM(COALESCE(e.ended_at, MAX(e.started_at, ?1))) - SUM(e.started_at), 0)
     FROM entries e WHERE e.task_id = t.id AND e.deleted_at IS NULL),
  (SELECT MAX(e.started_at) FROM entries e WHERE e.task_id = t.id AND e.deleted_at IS NULL)
FROM tasks t";

/// Task lists: the columns alone. The time is added from [`TIMES_SELECT`],
/// one grouped pass instead of two subqueries per task.
const TASK_LIST: &str = "
SELECT t.id, t.project_id, t.title, t.estimate_secs, t.sort_order, t.done_at, t.created_at, 0, NULL
FROM tasks t";

/// Spent and last used per task, for the tasks matched by a filter on `t`.
const TIMES_SELECT: &str = "
SELECT e.task_id, SUM(COALESCE(e.ended_at, MAX(e.started_at, ?1))) - SUM(e.started_at), MAX(e.started_at)
FROM entries e WHERE e.deleted_at IS NULL AND e.task_id IN (SELECT t.id FROM tasks t";

/// Open tasks in checklist order, then done tasks, most recently done first.
const TASK_ORDER: &str = "
ORDER BY t.done_at IS NOT NULL,
  CASE WHEN t.done_at IS NULL THEN t.sort_order ELSE -t.done_at END, t.id";

fn task_from_row(row: &Row<'_>) -> rusqlite::Result<Task> {
    Ok(Task {
        id: row.get(0)?,
        project_id: row.get(1)?,
        title: row.get(2)?,
        estimate_secs: row.get(3)?,
        sort_order: row.get(4)?,
        done_at: get_opt_ts(row, 5)?,
        created_at: get_ts(row, 6)?,
        spent_secs: row.get(7)?,
        last_used: get_opt_ts(row, 8)?,
    })
}

/// The task row, or `NotFound` if it's missing or deleted.
pub(crate) fn alive_task(c: &Connection, id: TaskId, now: i64) -> Result<Task> {
    Ok(c.prepare_cached(&format!(
        "{TASK_SELECT} WHERE t.id = ?2 AND t.deleted_at IS NULL"
    ))?
    .query_row(params![now, id], task_from_row)?)
}

impl Db {
    /// A project's tasks: open ones in checklist order, then done ones, most
    /// recently done first.
    pub fn tasks(&self, project: ProjectId) -> Result<Vec<Task>> {
        self.list_tasks(
            "WHERE t.project_id = ?2 AND t.deleted_at IS NULL",
            TASK_ORDER,
            &[&project],
        )
    }

    /// Open tasks in projects that aren't archived, for the switcher. Sort
    /// by `last_used` for "most recently used first".
    pub fn open_tasks(&self) -> Result<Vec<Task>> {
        self.list_tasks(
            "WHERE t.done_at IS NULL AND t.deleted_at IS NULL AND t.project_id IN
               (SELECT id FROM projects WHERE archived_at IS NULL AND deleted_at IS NULL)",
            TASK_ORDER,
            &[],
        )
    }

    pub fn task(&self, id: TaskId) -> Result<Task> {
        alive_task(&self.conn, id, self.now().as_second())
    }

    /// Tasks marked done in `[from, to)`, for the Day view.
    pub fn tasks_done_between(&self, from: Timestamp, to: Timestamp) -> Result<Vec<Task>> {
        self.list_tasks(
            "WHERE t.done_at >= ?2 AND t.done_at < ?3 AND t.deleted_at IS NULL",
            "ORDER BY t.done_at, t.id",
            &[&from.as_second(), &to.as_second()],
        )
    }

    /// Tasks matching `filter` (on `t`, with its arguments from `?2`), with
    /// their time filled in.
    fn list_tasks(&self, filter: &str, order: &str, args: &[&dyn ToSql]) -> Result<Vec<Task>> {
        self.read(|c, now| {
            let mut all: Vec<&dyn ToSql> = vec![&now.secs];
            all.extend_from_slice(args);

            let mut stmt = c.prepare_cached(&format!("{TASK_LIST} {filter} {order}"))?;
            bind(&mut stmt, &all)?;
            let mut tasks = Vec::new();
            let mut rows = stmt.raw_query();
            while let Some(row) = rows.next()? {
                tasks.push(task_from_row(row)?);
            }

            let mut stmt =
                c.prepare_cached(&format!("{TIMES_SELECT} {filter}) GROUP BY e.task_id"))?;
            bind(&mut stmt, &all)?;
            let mut times: HashMap<TaskId, (i64, i64)> = HashMap::with_capacity(tasks.len());
            let mut rows = stmt.raw_query();
            while let Some(row) = rows.next()? {
                times.insert(row.get(0)?, (row.get(1)?, row.get(2)?));
            }
            for t in &mut tasks {
                if let Some(&(spent, last)) = times.get(&t.id) {
                    t.spent_secs = spent.max(0);
                    t.last_used = Some(ts(last)?);
                }
            }
            Ok(tasks)
        })
    }

    /// Adds a task at the end of the project's checklist. `estimate_secs` is
    /// typically from [`parse_duration`](crate::parse_duration).
    pub fn create_task(
        &mut self,
        project: ProjectId,
        title: &str,
        estimate_secs: Option<i64>,
    ) -> Result<Task> {
        let title = clean_name(title)?;
        self.write(|c, now| {
            alive_project(c, project)?;
            let id = TaskId::new();
            c.execute(
                "INSERT INTO tasks (id, project_id, title, estimate_secs, sort_order, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4,
                   (SELECT COALESCE(MAX(sort_order) + 1, 0) FROM tasks
                     WHERE project_id = ?2 AND deleted_at IS NULL),
                   ?5, ?6)",
                params![id, project, title, positive(estimate_secs), now.secs, now.ms],
            )?;
            alive_task(c, id, now.secs)
        })
    }

    pub fn rename_task(&mut self, id: TaskId, title: &str) -> Result<()> {
        let title = clean_name(title)?;
        self.update_task(id, "title = ?3", title)
    }

    /// Sets or clears the estimate. Zero or less clears it.
    pub fn set_task_estimate(&mut self, id: TaskId, estimate_secs: Option<i64>) -> Result<()> {
        self.update_task(id, "estimate_secs = ?3", positive(estimate_secs))
    }

    /// Marks a task done (now), or reopens it.
    pub fn set_task_done(&mut self, id: TaskId, done: bool) -> Result<()> {
        let at = done.then(|| self.now().as_second());
        self.update_task(id, "done_at = ?3", at)
    }

    /// Sets the checklist order: `ids[0]` first. Tasks not listed keep
    /// their position numbers.
    pub fn reorder_tasks(&mut self, ids: &[TaskId]) -> Result<()> {
        self.write(|c, now| {
            let mut stmt = c.prepare_cached(
                "UPDATE tasks SET sort_order = ?2, updated_at = ?3 WHERE id = ?1 AND deleted_at IS NULL",
            )?;
            for (i, id) in ids.iter().enumerate() {
                stmt.execute(params![id, i as i64, now.ms])?;
            }
            Ok(())
        })
    }

    /// Deletes a task. Its time entries stay in the project without the task
    /// link (SPEC.md 3). The task stays as a tombstone with its content
    /// cleared (SPEC.md 7.3).
    pub fn delete_task(&mut self, id: TaskId) -> Result<()> {
        self.write(|c, now| {
            let n = c.execute(
                "UPDATE tasks SET title = '', estimate_secs = NULL, deleted_at = ?2, updated_at = ?3
                 WHERE id = ?1 AND deleted_at IS NULL",
                params![id, now.secs, now.ms],
            )?;
            if n == 0 {
                return Err(Error::NotFound);
            }
            c.execute(
                "UPDATE entries SET task_id = NULL, updated_at = ?2 WHERE task_id = ?1",
                params![id, now.ms],
            )?;
            Ok(())
        })
    }

    /// One `SET` on a live task, bumping `updated_at`. `set` refers to the
    /// new value as `?3`.
    fn update_task(&mut self, id: TaskId, set: &str, value: impl rusqlite::ToSql) -> Result<()> {
        let sql =
            format!("UPDATE tasks SET {set}, updated_at = ?2 WHERE id = ?1 AND deleted_at IS NULL");
        self.write(|c, now| {
            let n = c
                .prepare_cached(&sql)?
                .execute(params![id, now.ms, value])?;
            if n == 0 { Err(Error::NotFound) } else { Ok(()) }
        })
    }
}

fn positive(secs: Option<i64>) -> Option<i64> {
    secs.filter(|&s| s > 0)
}

/// Binds `args` to `?1`, `?2`, ..., as many as the statement has.
fn bind(stmt: &mut Statement<'_>, args: &[&dyn ToSql]) -> rusqlite::Result<()> {
    for (i, arg) in args.iter().enumerate().take(stmt.parameter_count()) {
        stmt.raw_bind_parameter(i + 1, arg)?;
    }
    Ok(())
}
