//! The rows `core` hands out (SPEC.md 3 and 7.3).

use std::fmt;
use std::str::FromStr;

use jiff::Timestamp;
use rusqlite::types::{FromSql, FromSqlError, FromSqlResult, ToSql, ToSqlOutput, ValueRef};
use uuid::Uuid;

macro_rules! id_type {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
        pub struct $name(pub Uuid);

        impl $name {
            /// A new UUIDv7: sortable by creation time (SPEC.md 7.3).
            pub(crate) fn new() -> Self {
                Self(Uuid::now_v7())
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.0.hyphenated().fmt(f)
            }
        }

        impl FromStr for $name {
            type Err = uuid::Error;
            fn from_str(s: &str) -> Result<Self, Self::Err> {
                Uuid::try_parse(s).map(Self)
            }
        }

        impl ToSql for $name {
            fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
                Ok(ToSqlOutput::from(self.0.hyphenated().to_string()))
            }
        }

        impl FromSql for $name {
            fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
                let text = value.as_str()?;
                Uuid::try_parse(text).map(Self).map_err(|e| FromSqlError::Other(Box::new(e)))
            }
        }
    };
}

id_type!(
    /// A project's ID.
    ProjectId
);
id_type!(
    /// A task's ID.
    TaskId
);
id_type!(
    /// A time entry's ID.
    EntryId
);

/// Number of fixed palette colors (SPEC.md 3, Projects).
pub const PALETTE_SIZE: u8 = 12;

/// A project, without its notes page (that can be long: see
/// [`Db::project_notes`](crate::Db::project_notes)).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Project {
    pub id: ProjectId,
    pub name: String,
    /// Index into the 12-color palette.
    pub color: u8,
    /// Sidebar position, ascending.
    pub sort_order: i64,
    /// `Some` when archived.
    pub archived_at: Option<Timestamp>,
    pub created_at: Timestamp,
    /// Start of the project's most recent entry: the switcher and the tray
    /// menu list projects most recently used first.
    pub last_used: Option<Timestamp>,
}

impl Project {
    pub fn is_archived(&self) -> bool {
        self.archived_at.is_some()
    }
}

/// A task in a project's checklist.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Task {
    pub id: TaskId,
    pub project_id: ProjectId,
    pub title: String,
    pub estimate_secs: Option<i64>,
    /// Checklist position, ascending.
    pub sort_order: i64,
    /// `Some` when done.
    pub done_at: Option<Timestamp>,
    pub created_at: Timestamp,
    /// Time spent: the sum of the task's entries, the running one up to now.
    /// Shown against the estimate, as in `2h 10m / 3h`.
    pub spent_secs: i64,
    /// Start of the task's most recent entry.
    pub last_used: Option<Timestamp>,
}

impl Task {
    pub fn is_done(&self) -> bool {
        self.done_at.is_some()
    }
}

/// A time entry. The running timer is the one entry without an end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub id: EntryId,
    pub project_id: ProjectId,
    pub task_id: Option<TaskId>,
    pub start: Timestamp,
    /// `None` while running.
    pub end: Option<Timestamp>,
    pub note: String,
    /// The task's title, for display. It's read from the task, not stored
    /// on the entry, and ignored by writes.
    pub task_title: Option<String>,
}

impl Entry {
    pub fn is_running(&self) -> bool {
        self.end.is_none()
    }

    /// Length in seconds, with a running entry counted up to `now`.
    pub fn duration_secs(&self, now: Timestamp) -> i64 {
        let end = self.end.unwrap_or(now);
        (end.as_second() - self.start.as_second()).max(0)
    }
}

/// The fields of an entry that a typed edit or a calendar drag sets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntryInput {
    pub project_id: ProjectId,
    pub task_id: Option<TaskId>,
    pub start: Timestamp,
    /// `None` only for the running entry, whose end can't be set by an edit.
    pub end: Option<Timestamp>,
    pub note: String,
}

impl From<&Entry> for EntryInput {
    fn from(e: &Entry) -> Self {
        EntryInput {
            project_id: e.project_id,
            task_id: e.task_id,
            start: e.start,
            end: e.end,
            note: e.note.clone(),
        }
    }
}

/// What happened to an entry that was stopped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stopped {
    /// The entry as stopped. If `discarded`, it no longer exists.
    pub entry: Entry,
    /// It was shorter than a minute and was thrown away (SPEC.md 3).
    pub discarded: bool,
}
