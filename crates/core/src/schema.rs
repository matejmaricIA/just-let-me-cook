//! Schema and numbered migrations (SPEC.md 7.3), tracked with `PRAGMA user_version`.
//!
//! Migration `n` (1-based) upgrades a database from `user_version = n - 1` to
//! `n`. Each runs in its own `BEGIN IMMEDIATE` transaction together with the
//! `user_version` bump, so a failed upgrade leaves the file as it was, and two
//! processes opening a new file at the same moment don't both migrate it.
//! Released migrations are never edited, only appended.

use rusqlite::{Connection, TransactionBehavior};

use crate::{Error, Result};

/// Version 1: the schema from SPEC.md 7.3. Its entry indexes cover what
/// the screens read and skip tombstones, so queries never read the table
/// rows: `entries_by_time` for days, weeks and stats, `entries_by_project`
/// and `entries_by_task` for the project page, the task list and the
/// switcher. That keeps ten years of entries under 10 ms (SPEC.md 6).
const V1: &str = "
CREATE TABLE projects (
  id          TEXT PRIMARY KEY,
  name        TEXT NOT NULL,
  color       INTEGER NOT NULL,
  notes       TEXT NOT NULL DEFAULT '',
  sort_order  INTEGER NOT NULL,
  archived_at INTEGER,
  created_at  INTEGER NOT NULL,
  updated_at  INTEGER NOT NULL,
  deleted_at  INTEGER
);

CREATE TABLE tasks (
  id            TEXT PRIMARY KEY,
  project_id    TEXT NOT NULL REFERENCES projects(id),
  title         TEXT NOT NULL,
  estimate_secs INTEGER,
  sort_order    INTEGER NOT NULL,
  done_at       INTEGER,
  created_at    INTEGER NOT NULL,
  updated_at    INTEGER NOT NULL,
  deleted_at    INTEGER
);
CREATE INDEX tasks_by_project ON tasks(project_id);

CREATE TABLE entries (
  id         TEXT PRIMARY KEY,
  project_id TEXT NOT NULL REFERENCES projects(id),
  task_id    TEXT REFERENCES tasks(id),
  started_at INTEGER NOT NULL,
  ended_at   INTEGER,
  note       TEXT NOT NULL DEFAULT '',
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  deleted_at INTEGER
);
CREATE UNIQUE INDEX one_running ON entries((ended_at IS NULL))
  WHERE ended_at IS NULL AND deleted_at IS NULL;
CREATE INDEX entries_by_time ON entries(started_at, ended_at, project_id, task_id)
  WHERE deleted_at IS NULL;
CREATE INDEX entries_by_project ON entries(project_id, started_at, ended_at, task_id)
  WHERE deleted_at IS NULL;
CREATE INDEX entries_by_task ON entries(task_id, started_at, ended_at)
  WHERE deleted_at IS NULL;

CREATE TABLE settings  (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE app_state (key TEXT PRIMARY KEY, value TEXT NOT NULL);
";

/// All migrations, in order. `MIGRATIONS.len()` is the current schema version.
pub(crate) const MIGRATIONS: &[&str] = &[V1];

/// The schema version this build writes.
pub const SCHEMA_VERSION: u32 = MIGRATIONS.len() as u32;

/// Brings the database up to `migrations.len()`.
///
/// Refuses a database written by a newer version of the app instead of
/// guessing at its schema.
pub(crate) fn migrate(conn: &mut Connection, migrations: &[&str]) -> Result<()> {
    let latest = migrations.len() as u32;
    loop {
        // Read the version inside the write lock, so a second process that
        // waited for the first one's migration sees its result.
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let version = user_version(&tx)?;
        if version > latest {
            return Err(Error::DatabaseTooNew {
                found: version,
                supported: latest,
            });
        }
        if version == latest {
            return Ok(());
        }
        tx.execute_batch(migrations[version as usize])?;
        tx.pragma_update(None, "user_version", version + 1)?;
        tx.commit()?;
    }
}

pub(crate) fn user_version(conn: &Connection) -> Result<u32> {
    Ok(conn.pragma_query_value(None, "user_version", |row| row.get(0))?)
}

#[cfg(test)]
mod tests {
    //! Schema upgrades between versions (SPEC.md 9). There is only version 1
    //! so far, so the upgrade path runs with made-up later migrations.

    use std::path::PathBuf;

    use super::*;
    use crate::Db;

    struct TempFile(PathBuf);

    impl TempFile {
        fn new(tag: &str) -> TempFile {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            TempFile(std::env::temp_dir().join(format!(
                "cook-schema-{tag}-{}-{nanos}.db",
                std::process::id()
            )))
        }
        fn conn(&self) -> Connection {
            Connection::open(&self.0).unwrap()
        }
    }

    impl Drop for TempFile {
        fn drop(&mut self) {
            for suffix in ["", "-wal", "-shm"] {
                let _ = std::fs::remove_file(format!("{}{suffix}", self.0.display()));
            }
        }
    }

    /// A pretend version 2 that adds a column and fills it from old data.
    const V2: &str = "
        ALTER TABLE projects ADD COLUMN emoji TEXT NOT NULL DEFAULT '';
        UPDATE projects SET emoji = 'x' WHERE name = 'Old';";

    fn tables(c: &Connection) -> Vec<String> {
        let mut stmt = c
            .prepare("SELECT name FROM sqlite_schema WHERE type = 'table' ORDER BY name")
            .unwrap();
        stmt.query_map([], |r| r.get(0))
            .unwrap()
            .map(|r| r.unwrap())
            .collect()
    }

    #[test]
    fn a_new_file_gets_the_current_schema() {
        let f = TempFile::new("new");
        drop(Db::open(&f.0).unwrap());
        let c = f.conn();
        assert_eq!(user_version(&c).unwrap(), SCHEMA_VERSION);
        assert_eq!(
            tables(&c),
            ["app_state", "entries", "projects", "settings", "tasks"]
        );
        let mode: String = c
            .pragma_query_value(None, "journal_mode", |r| r.get(0))
            .unwrap();
        assert_eq!(mode, "wal");
    }

    #[test]
    fn reopening_keeps_the_data_and_migrates_nothing() {
        let f = TempFile::new("reopen");
        let mut db = Db::open(&f.0).unwrap();
        let p = db.create_project("Webapp").unwrap();
        drop(db);
        let db = Db::open(&f.0).unwrap();
        assert_eq!(db.project(p.id).unwrap().name, "Webapp");
        assert_eq!(user_version(&db.conn).unwrap(), SCHEMA_VERSION);
    }

    #[test]
    fn an_older_file_is_upgraded_with_its_data() {
        let f = TempFile::new("upgrade");
        let mut db = Db::setup(f.conn(), &[V1]).unwrap();
        let old = db.create_project("Old").unwrap();
        drop(db);

        let db = Db::setup(f.conn(), &[V1, V2]).unwrap();
        assert_eq!(user_version(&db.conn).unwrap(), 2);
        let emoji: String = db
            .conn
            .query_row("SELECT emoji FROM projects WHERE id = ?1", [old.id], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(emoji, "x");
        assert_eq!(db.project(old.id).unwrap().name, "Old");
    }

    #[test]
    fn a_failed_upgrade_changes_nothing() {
        let f = TempFile::new("failed");
        let mut db = Db::setup(f.conn(), &[V1]).unwrap();
        db.create_project("Old").unwrap();
        drop(db);

        // Its first statement succeeds, its second fails: both must be undone.
        let broken = "ALTER TABLE projects ADD COLUMN emoji TEXT; SELECT * FROM no_such_table;";
        assert!(matches!(
            Db::setup(f.conn(), &[V1, broken]),
            Err(crate::Error::Sqlite(_))
        ));
        let c = f.conn();
        assert_eq!(user_version(&c).unwrap(), 1);
        let has_emoji: bool = c
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM pragma_table_info('projects') WHERE name = 'emoji')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(!has_emoji);
        // And the next start, with the migration fixed, upgrades normally.
        Db::setup(f.conn(), &[V1, V2]).unwrap();
    }

    #[test]
    fn a_file_from_a_newer_version_is_refused_untouched() {
        let f = TempFile::new("newer");
        drop(Db::setup(f.conn(), &[V1, V2]).unwrap());
        match Db::setup(f.conn(), &[V1]) {
            Err(crate::Error::DatabaseTooNew {
                found: 2,
                supported: 1,
            }) => {}
            other => panic!("expected DatabaseTooNew, got {:?}", other.err()),
        }
        assert_eq!(user_version(&f.conn()).unwrap(), 2);
    }

    #[test]
    fn the_schema_itself_allows_only_one_running_entry() {
        let db = Db::open_in_memory().unwrap();
        let c = &db.conn;
        c.execute_batch(
            "INSERT INTO projects (id, name, color, sort_order, created_at, updated_at)
               VALUES ('p', 'P', 0, 0, 0, 0);
             INSERT INTO entries (id, project_id, started_at, created_at, updated_at)
               VALUES ('a', 'p', 100, 0, 0);",
        )
        .unwrap();
        let second = c.execute(
            "INSERT INTO entries (id, project_id, started_at, created_at, updated_at) VALUES ('b', 'p', 200, 0, 0)",
            [],
        );
        assert!(second.is_err());
        // A deleted running row doesn't count.
        c.execute("UPDATE entries SET deleted_at = 1 WHERE id = 'a'", [])
            .unwrap();
        c.execute(
            "INSERT INTO entries (id, project_id, started_at, created_at, updated_at) VALUES ('b', 'p', 200, 0, 0)",
            [],
        )
        .unwrap();
    }

    #[test]
    fn sqlite_is_built_without_the_unused_extensions() {
        let db = Db::open_in_memory().unwrap();
        let mut stmt = db.conn.prepare("PRAGMA compile_options").unwrap();
        let options: Vec<String> = stmt
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        for gone in ["ENABLE_FTS5", "ENABLE_RTREE", "ENABLE_FTS3"] {
            assert!(!options.iter().any(|o| o == gone), "{gone} in {options:?}");
        }
        assert!(
            options.iter().any(|o| o == "OMIT_LOAD_EXTENSION"),
            "{options:?}"
        );
    }
}
