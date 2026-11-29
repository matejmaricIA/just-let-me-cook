//! Data model, rules, stats and migrations for Just Let Me Cook! (SPEC.md 7.2).
//!
//! No UI and no OS code: both processes of the app, and any future sync or
//! phone version, share this crate. Everything goes through [`Db`], one open
//! `cook.db`; the database is the single source of truth (SPEC.md 7.1).
//!
//! ```no_run
//! use cook_core::{Db, Period};
//! # fn main() -> cook_core::Result<()> {
//! let mut db = Db::open("cook.db")?;
//! let project = db.create_project("Webapp")?;
//! let task = db.create_task(project.id, "Fix login", cook_core::parse_duration("3h"))?;
//! db.start(project.id, Some(task.id), "")?;
//! // ...
//! db.stop()?;
//! let cal = db.calendar()?;
//! let week = cal.week(cal.today(db.now()));
//! let stats = db.stats(&cal, &week, None)?;
//! db.backup_to("backups/cook-2026-11-25.db")?;
//! println!("{} this week", cook_core::format_hm(stats.total_secs));
//! # Ok(()) }
//! ```

mod calendar;
mod db;
mod duration;
mod entries;
mod error;
mod model;
mod projects;
mod schema;
mod stats;
mod tasks;

#[cfg(test)]
mod sync_rules_tests;

pub use calendar::{Calendar, Period, PeriodKind};
pub use db::{Db, Settings, Theme};
pub use duration::{format_clock, format_hm, parse_duration};
pub use entries::{IdleChoice, IdleOutcome, MIN_ENTRY_SECS, Started};
pub use error::{Error, Result};
pub use model::{
    Entry, EntryId, EntryInput, PALETTE_SIZE, Project, ProjectId, Stopped, Task, TaskId,
};
pub use projects::DeleteSummary;
pub use schema::SCHEMA_VERSION;
pub use stats::{DayTotals, Stats};

/// The time library used in the API, re-exported so callers use the same
/// version.
pub use jiff;
