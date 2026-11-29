//! Projects (SPEC.md 3, Projects).

use rusqlite::{Connection, Row, params};

use crate::db::{clean_name, get_opt_ts, get_ts};
use crate::entries::stop_running;
use crate::{Db, Error, PALETTE_SIZE, Project, ProjectId, Result, Stopped};

const PROJECT_SELECT: &str = "
SELECT p.id, p.name, p.color, p.sort_order, p.archived_at, p.created_at,
  (SELECT MAX(e.started_at) FROM entries e
    WHERE e.project_id = p.id AND e.deleted_at IS NULL)
FROM projects p";

fn project_from_row(row: &Row<'_>) -> rusqlite::Result<Project> {
    Ok(Project {
        id: row.get(0)?,
        name: row.get(1)?,
        color: row.get(2)?,
        sort_order: row.get(3)?,
        archived_at: get_opt_ts(row, 4)?,
        created_at: get_ts(row, 5)?,
        last_used: get_opt_ts(row, 6)?,
    })
}

/// What deleting a project takes with it, for the confirmation: "This
/// permanently deletes 47 entries (31 h)".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeleteSummary {
    pub entries: u64,
    pub tasks: u64,
    pub secs: i64,
}

/// The project row, or `NotFound` if it's missing or deleted.
pub(crate) fn alive_project(c: &Connection, id: ProjectId) -> Result<Project> {
    Ok(c.prepare_cached(&format!(
        "{PROJECT_SELECT} WHERE p.id = ?1 AND p.deleted_at IS NULL"
    ))?
    .query_row([id], project_from_row)?)
}

impl Db {
    /// All projects that aren't deleted, archived ones included, in sidebar
    /// order.
    pub fn projects(&self) -> Result<Vec<Project>> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "{PROJECT_SELECT} WHERE p.deleted_at IS NULL ORDER BY p.sort_order, p.id"
        ))?;
        let rows = stmt.query_map([], project_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn project(&self, id: ProjectId) -> Result<Project> {
        alive_project(&self.conn, id)
    }

    /// Creates a project at the end of the sidebar, with the next palette
    /// color in rotation.
    pub fn create_project(&mut self, name: &str) -> Result<Project> {
        let name = clean_name(name)?;
        self.write(|c, now| {
            let id = ProjectId::new();
            let (count, next_order): (i64, i64) = c.query_row(
                "SELECT COUNT(*),
                   (SELECT COALESCE(MAX(sort_order) + 1, 0) FROM projects WHERE deleted_at IS NULL)
                 FROM projects",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            let color = (count % i64::from(PALETTE_SIZE)) as u8;
            c.execute(
                "INSERT INTO projects (id, name, color, sort_order, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![id, name, color, next_order, now.secs, now.ms],
            )?;
            alive_project(c, id)
        })
    }

    pub fn rename_project(&mut self, id: ProjectId, name: &str) -> Result<()> {
        let name = clean_name(name)?;
        self.update_project(id, "name = ?3", name)
    }

    pub fn set_project_color(&mut self, id: ProjectId, color: u8) -> Result<()> {
        if color >= PALETTE_SIZE {
            return Err(Error::BadColor);
        }
        self.update_project(id, "color = ?3", color)
    }

    /// The project's Markdown notes page.
    pub fn project_notes(&self, id: ProjectId) -> Result<String> {
        Ok(self
            .conn
            .prepare_cached("SELECT notes FROM projects WHERE id = ?1 AND deleted_at IS NULL")?
            .query_row([id], |r| r.get(0))?)
    }

    pub fn set_project_notes(&mut self, id: ProjectId, notes: &str) -> Result<()> {
        self.update_project(id, "notes = ?3", notes)
    }

    /// Sets the sidebar order: `ids[0]` first. Projects not listed keep
    /// their position numbers.
    pub fn reorder_projects(&mut self, ids: &[ProjectId]) -> Result<()> {
        self.write(|c, now| {
            let mut stmt = c.prepare_cached(
                "UPDATE projects SET sort_order = ?2, updated_at = ?3
                 WHERE id = ?1 AND deleted_at IS NULL",
            )?;
            for (i, id) in ids.iter().enumerate() {
                stmt.execute(params![id, i as i64, now.ms])?;
            }
            Ok(())
        })
    }

    /// Hides the project from the switcher and the sidebar list. Its time
    /// still counts in Stats. A timer running on it is stopped, under the
    /// usual 1-minute rule.
    pub fn archive_project(&mut self, id: ProjectId) -> Result<Option<Stopped>> {
        self.write(|c, now| {
            let p = alive_project(c, id)?;
            if p.is_archived() {
                return Ok(None);
            }
            let running_here: bool = c.query_row(
                "SELECT EXISTS (SELECT 1 FROM entries
                  WHERE ended_at IS NULL AND deleted_at IS NULL AND project_id = ?1)",
                [id],
                |r| r.get(0),
            )?;
            let stopped = if running_here {
                stop_running(c, now)?
            } else {
                None
            };
            c.execute(
                "UPDATE projects SET archived_at = ?2, updated_at = ?3 WHERE id = ?1",
                params![id, now.secs, now.ms],
            )?;
            Ok(stopped)
        })
    }

    pub fn unarchive_project(&mut self, id: ProjectId) -> Result<()> {
        self.update_project(id, "archived_at = ?3", None::<i64>)
    }

    /// What [`Db::delete_project`] would delete.
    pub fn project_delete_summary(&self, id: ProjectId) -> Result<DeleteSummary> {
        self.read(|c, now| {
            alive_project(c, id)?;
            let (entries, secs): (i64, i64) = c.query_row(
                "SELECT COUNT(*), COALESCE(SUM(COALESCE(ended_at, MAX(started_at, ?2))) - SUM(started_at), 0)
                 FROM entries WHERE project_id = ?1 AND deleted_at IS NULL",
                params![id, now.secs],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            let tasks: i64 = c.query_row(
                "SELECT COUNT(*) FROM tasks WHERE project_id = ?1 AND deleted_at IS NULL",
                [id],
                |r| r.get(0),
            )?;
            Ok(DeleteSummary { entries: entries as u64, tasks: tasks as u64, secs })
        })
    }

    /// Deletes an archived project with its tasks and entries. The rows stay
    /// as tombstones with their content cleared (SPEC.md 7.3).
    pub fn delete_project(&mut self, id: ProjectId) -> Result<()> {
        self.write(|c, now| {
            let p = alive_project(c, id)?;
            if !p.is_archived() {
                return Err(Error::NotArchived);
            }
            c.execute(
                "UPDATE entries SET note = '', deleted_at = ?2, updated_at = ?3
                 WHERE project_id = ?1 AND deleted_at IS NULL",
                params![id, now.secs, now.ms],
            )?;
            c.execute(
                "UPDATE tasks SET title = '', estimate_secs = NULL, deleted_at = ?2, updated_at = ?3
                 WHERE project_id = ?1 AND deleted_at IS NULL",
                params![id, now.secs, now.ms],
            )?;
            c.execute(
                "UPDATE projects SET name = '', notes = '', deleted_at = ?2, updated_at = ?3
                 WHERE id = ?1",
                params![id, now.secs, now.ms],
            )?;
            Ok(())
        })
    }

    /// One `SET` on a live project, bumping `updated_at`. `set` refers to
    /// the new value as `?3`.
    fn update_project(
        &mut self,
        id: ProjectId,
        set: &str,
        value: impl rusqlite::ToSql,
    ) -> Result<()> {
        let sql = format!(
            "UPDATE projects SET {set}, updated_at = ?2 WHERE id = ?1 AND deleted_at IS NULL"
        );
        self.write(|c, now| {
            let n = c
                .prepare_cached(&sql)?
                .execute(params![id, now.ms, value])?;
            if n == 0 { Err(Error::NotFound) } else { Ok(()) }
        })
    }
}
