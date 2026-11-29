//! The database handle, shared-file setup, settings and app state.

use std::path::Path;
use std::time::Duration;

use jiff::Timestamp;
use jiff::civil::Weekday;
use jiff::tz::TimeZone;
use rusqlite::{Connection, OptionalExtension, Row, TransactionBehavior};

use crate::calendar::Calendar;
use crate::schema::{self, MIGRATIONS};
use crate::{Error, Result};

/// How long a write waits for the other process's write to finish before
/// giving up. Writes are tiny, so this is only reached if something is stuck.
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// One open `cook.db`. Each process holds one; the file is shared through
/// SQLite's write-ahead log, and the database is the single source of truth
/// (SPEC.md 7.1). Reads take `&self`, writes `&mut self`, and every write is
/// one `BEGIN IMMEDIATE` transaction that either applies fully or not at all.
pub struct Db {
    pub(crate) conn: Connection,
    tz: TimeZone,
    clock: Option<Timestamp>,
}

/// The current time, read once per operation: whole seconds for entries,
/// milliseconds for `updated_at` (SPEC.md 7.3).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Now {
    pub secs: i64,
    pub ms: i64,
}

impl Db {
    /// Opens or creates the database at `path` and brings its schema up to
    /// date. Uses the OS time zone.
    pub fn open(path: impl AsRef<Path>) -> Result<Db> {
        Self::setup(Connection::open(path)?, MIGRATIONS)
    }

    /// A private in-memory database, for tests and demo data.
    pub fn open_in_memory() -> Result<Db> {
        Self::setup(Connection::open_in_memory()?, MIGRATIONS)
    }

    pub(crate) fn setup(mut conn: Connection, migrations: &[&str]) -> Result<Db> {
        conn.busy_timeout(BUSY_TIMEOUT)?;
        set_wal(&conn)?;
        conn.pragma_update(None, "foreign_keys", true)?;
        schema::migrate(&mut conn, migrations)?;
        Ok(Db {
            conn,
            tz: TimeZone::system(),
            clock: None,
        })
    }

    /// Freezes the clock at `now`, or with `None` goes back to the system
    /// clock. For tests, and for demo data.
    pub fn set_clock(&mut self, now: Option<Timestamp>) {
        self.clock = now;
    }

    /// The current time: the system clock unless frozen with [`Db::set_clock`].
    pub fn now(&self) -> Timestamp {
        self.clock.unwrap_or_else(Timestamp::now)
    }

    pub(crate) fn now_parts(&self) -> Now {
        let now = self.now();
        Now {
            secs: now.as_second(),
            ms: now.as_millisecond(),
        }
    }

    /// Sets the time zone used for days and weeks. Defaults to the OS's.
    pub fn set_time_zone(&mut self, tz: TimeZone) {
        self.tz = tz;
    }

    pub fn time_zone(&self) -> &TimeZone {
        &self.tz
    }

    /// The calendar from the current settings: time zone, "day starts at"
    /// and the first day of the week.
    pub fn calendar(&self) -> Result<Calendar> {
        let s = self.settings()?;
        Ok(Calendar::new(
            self.tz.clone(),
            s.day_start_minutes,
            s.week_start,
        ))
    }

    /// Runs `f` in one write transaction. An error rolls everything back.
    pub(crate) fn write<T>(&mut self, f: impl FnOnce(&Connection, Now) -> Result<T>) -> Result<T> {
        let now = self.now_parts();
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let out = f(&tx, now)?;
        tx.commit()?;
        Ok(out)
    }

    /// Runs `f` on one consistent snapshot, so the other process can't
    /// commit between its queries.
    pub(crate) fn read<T>(&self, f: impl FnOnce(&Connection, Now) -> Result<T>) -> Result<T> {
        let now = self.now_parts();
        let tx = self.conn.unchecked_transaction()?;
        f(&tx, now)
    }

    // ---- settings (SPEC.md 4.9) -------------------------------------------

    /// The user's settings, with defaults for anything unset or unreadable.
    pub fn settings(&self) -> Result<Settings> {
        let mut s = Settings::default();
        let mut stmt = self
            .conn
            .prepare_cached("SELECT key, value FROM settings")?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let key: String = row.get(0)?;
            let value: String = row.get(1)?;
            s.apply(&key, &value);
        }
        Ok(s)
    }

    /// Saves all settings.
    pub fn save_settings(&mut self, settings: &Settings) -> Result<()> {
        self.write(|c, _| {
            let mut stmt = c.prepare_cached(
                "INSERT INTO settings (key, value) VALUES (?1, ?2)
                 ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            )?;
            for (key, value) in settings.pairs() {
                stmt.execute((key, value))?;
            }
            Ok(())
        })
    }

    // ---- app state: local, never synced (SPEC.md 7.3) ----------------------

    pub fn state(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .prepare_cached("SELECT value FROM app_state WHERE key = ?1")?
            .query_row([key], |r| r.get(0))
            .optional()?)
    }

    pub fn set_state(&mut self, key: &str, value: &str) -> Result<()> {
        self.write(|c, _| {
            c.prepare_cached(
                "INSERT INTO app_state (key, value) VALUES (?1, ?2)
                 ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            )?
            .execute((key, value))?;
            Ok(())
        })
    }

    /// The "last seen" heartbeat for away detection (SPEC.md 4.3).
    pub fn last_seen(&self) -> Result<Option<Timestamp>> {
        Ok(self
            .state(LAST_SEEN)?
            .and_then(|v| v.parse::<i64>().ok())
            .and_then(|s| Timestamp::from_second(s).ok()))
    }

    pub fn set_last_seen(&mut self, at: Timestamp) -> Result<()> {
        self.set_state(LAST_SEEN, &at.as_second().to_string())
    }

    // ---- backups (SPEC.md 4.10) ---------------------------------------------

    /// Writes a consistent copy of the whole database to `path`, which must
    /// not exist yet. Uses SQLite's `VACUUM INTO`, which reads one snapshot,
    /// so it's safe while the other process reads or writes.
    ///
    /// Copying reads every page, so the page cache is freed afterwards: the
    /// background process keeps its memory small (SPEC.md 6).
    pub fn backup_to(&self, path: impl AsRef<Path>) -> Result<()> {
        let path = path.as_ref();
        let text = path
            .to_str()
            .ok_or_else(|| rusqlite::Error::InvalidPath(path.to_owned()))?;
        let copied = self.conn.execute("VACUUM INTO ?1", [text]);
        let _ = self.conn.execute_batch("PRAGMA shrink_memory");
        copied?;
        Ok(())
    }
}

const LAST_SEEN: &str = "last_seen";

/// Switches the file to write-ahead logging, which lets one process read
/// while the other writes. The mode is stored in the file, so after the
/// first open this is a no-op.
///
/// When two processes create the file at the same moment, the switch can
/// fail with "database is locked" at once instead of waiting out the busy
/// timeout (SQLite won't wait while holding a read lock it needs to
/// upgrade). So it's retried for as long as the busy timeout.
fn set_wal(conn: &Connection) -> Result<()> {
    let deadline = std::time::Instant::now() + BUSY_TIMEOUT;
    loop {
        match conn.pragma_update_and_check(None, "journal_mode", "WAL", |r| r.get::<_, String>(0)) {
            Ok(_) => return Ok(()),
            Err(rusqlite::Error::SqliteFailure(e, _))
                if e.code == rusqlite::ErrorCode::DatabaseBusy
                    && std::time::Instant::now() < deadline =>
            {
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(e) => return Err(e.into()),
        }
    }
}

/// The user's settings (SPEC.md 4.9), stored as text in `settings`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    /// The global hotkey, as text such as `Ctrl+Alt+Space`.
    pub hotkey: String,
    /// Idle threshold; 0 turns idle and away detection off.
    pub idle_minutes: u32,
    /// "Day starts at", in minutes after midnight (0..1440).
    pub day_start_minutes: u16,
    pub start_with_os: bool,
    pub theme: Theme,
    /// Monday or Sunday.
    pub week_start: Weekday,
    pub clock_24h: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Theme {
    Dark,
    Light,
    System,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            hotkey: "Ctrl+Alt+Space".into(),
            idle_minutes: 15,
            day_start_minutes: 0,
            start_with_os: false,
            theme: Theme::Dark,
            week_start: Weekday::Monday,
            clock_24h: true,
        }
    }
}

impl Settings {
    fn apply(&mut self, key: &str, value: &str) {
        match key {
            "hotkey" if !value.is_empty() => self.hotkey = value.into(),
            "idle_minutes" => {
                if let Ok(v) = value.parse() {
                    self.idle_minutes = v;
                }
            }
            "day_start" => {
                if let Some(v) = parse_hhmm(value) {
                    self.day_start_minutes = v;
                }
            }
            "start_with_os" => self.start_with_os = value == "true",
            "theme" => {
                self.theme = match value {
                    "light" => Theme::Light,
                    "system" => Theme::System,
                    _ => Theme::Dark,
                }
            }
            "week_start" => {
                self.week_start = if value == "sunday" {
                    Weekday::Sunday
                } else {
                    Weekday::Monday
                }
            }
            "clock" => self.clock_24h = value != "12h",
            _ => {}
        }
    }

    fn pairs(&self) -> [(&'static str, String); 7] {
        let m = self.day_start_minutes.min(1439);
        [
            ("hotkey", self.hotkey.clone()),
            ("idle_minutes", self.idle_minutes.to_string()),
            ("day_start", format!("{:02}:{:02}", m / 60, m % 60)),
            ("start_with_os", self.start_with_os.to_string()),
            (
                "theme",
                match self.theme {
                    Theme::Dark => "dark",
                    Theme::Light => "light",
                    Theme::System => "system",
                }
                .into(),
            ),
            (
                "week_start",
                if self.week_start == Weekday::Sunday {
                    "sunday"
                } else {
                    "monday"
                }
                .into(),
            ),
            ("clock", if self.clock_24h { "24h" } else { "12h" }.into()),
        ]
    }
}

fn parse_hhmm(s: &str) -> Option<u16> {
    let (h, m) = s.split_once(':')?;
    let (h, m): (u16, u16) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

// ---- row helpers -------------------------------------------------------------

pub(crate) fn ts(secs: i64) -> rusqlite::Result<Timestamp> {
    Timestamp::from_second(secs).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Integer, Box::new(e))
    })
}

pub(crate) fn get_ts(row: &Row<'_>, idx: usize) -> rusqlite::Result<Timestamp> {
    ts(row.get(idx)?)
}

pub(crate) fn get_opt_ts(row: &Row<'_>, idx: usize) -> rusqlite::Result<Option<Timestamp>> {
    row.get::<_, Option<i64>>(idx)?.map(ts).transpose()
}

/// Trims a name or title, and refuses an empty one.
pub(crate) fn clean_name(name: &str) -> Result<String> {
    let name = one_line(name);
    if name.is_empty() {
        Err(Error::EmptyName)
    } else {
        Ok(name)
    }
}

/// Notes on entries are one line (SPEC.md 3): line breaks become spaces.
pub(crate) fn one_line(text: &str) -> String {
    text.split(['\n', '\r', '\t'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}
