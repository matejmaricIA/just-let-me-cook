use std::fmt;

use crate::EntryId;

/// Everything `core` can refuse or fail with. The `Display` text is written
/// for the user, so the UI can show it as is.
#[derive(Debug)]
pub enum Error {
    /// The row doesn't exist, or it was deleted.
    NotFound,
    /// The entry would share time with another one (SPEC.md 3: no overlaps).
    Overlap {
        with: EntryId,
    },
    /// A finished entry must be at least a minute long (SPEC.md 3).
    TooShort,
    /// The end isn't after the start.
    EndBeforeStart,
    /// Entries can't start or end in the future.
    InFuture,
    /// A running entry has no end, and a finished one needs one.
    RunningMismatch,
    /// The task belongs to another project.
    TaskNotInProject,
    /// A project or task needs a name.
    EmptyName,
    /// Only an archived project can be deleted (SPEC.md 3).
    NotArchived,
    /// A timer can't run on an archived project.
    ProjectArchived,
    /// Not one of the 12 palette colors.
    BadColor,
    /// The file was written by a newer version of the app.
    DatabaseTooNew {
        found: u32,
        supported: u32,
    },
    Sqlite(rusqlite::Error),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NotFound => f.write_str("It doesn't exist any more."),
            Error::Overlap { .. } => f.write_str("That overlaps another entry."),
            Error::TooShort => f.write_str("An entry must be at least 1 minute long."),
            Error::EndBeforeStart => f.write_str("The end must be after the start."),
            Error::InFuture => f.write_str("Entries can't be in the future."),
            Error::RunningMismatch => f.write_str("The running timer has no end yet."),
            Error::TaskNotInProject => f.write_str("That task belongs to another project."),
            Error::EmptyName => f.write_str("The name can't be empty."),
            Error::NotArchived => f.write_str("Archive the project before deleting it."),
            Error::ProjectArchived => f.write_str("That project is archived. Unarchive it first."),
            Error::BadColor => f.write_str("Not a palette color."),
            Error::DatabaseTooNew { found, supported } => write!(
                f,
                "The data file is from a newer version of Just Let Me Cook! \
                 (schema {found}, this version knows up to {supported}). Update the app."
            ),
            Error::Sqlite(e) => write!(f, "Database error: {e}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Sqlite(e) => Some(e),
            _ => None,
        }
    }
}

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        match e {
            rusqlite::Error::QueryReturnedNoRows => Error::NotFound,
            e => Error::Sqlite(e),
        }
    }
}
