//! Daily backups (SPEC.md 4.10): `backups/cook-YYYY-MM-DD.db`, written with
//! SQLite's `VACUUM INTO`, keeping the newest 14.
//!
//! The background process makes one on the first wake of each day: at
//! startup, on a data change, or on a timer check. It has no timer of its
//! own, so a day with no events gets no backup; but such a day also has no
//! changes to back up.
#![cfg_attr(not(windows), allow(dead_code))]

use std::path::Path;

use cook_core::Db;
use cook_core::jiff::civil::Date;

/// How many backups to keep.
pub const KEEP: usize = 14;

/// The `app_state` key holding the date of the last backup.
pub const LAST_BACKUP: &str = "last_backup";

pub type Error = Box<dyn std::error::Error>;

/// Whether `today` still needs its backup.
pub fn due(db: &Db, today: Date) -> cook_core::Result<bool> {
    Ok(db.state(LAST_BACKUP)?.as_deref() != Some(today.to_string().as_str()))
}

/// Writes today's backup into `dir`, records it, and deletes the oldest
/// ones beyond [`KEEP`]. A backup that already exists for `today` (from
/// "Back up now", step 7) is replaced.
pub fn run(db: &mut Db, dir: &Path, today: Date) -> Result<(), Error> {
    std::fs::create_dir_all(dir)?;
    let name = file_name(today);
    // Written under a temporary name and then renamed, so a crash halfway
    // never leaves a broken file that looks like a backup.
    let partial = dir.join(format!("{name}.partial"));
    match std::fs::remove_file(&partial) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
        _ => {}
    }
    db.backup_to(&partial)?;
    std::fs::rename(&partial, dir.join(&name))?;
    db.set_state(LAST_BACKUP, &today.to_string())?;
    prune(dir)?;
    Ok(())
}

pub fn file_name(date: Date) -> String {
    format!("cook-{date}.db")
}

/// Deletes all but the newest [`KEEP`] backups. Only touches files named
/// exactly like a backup.
fn prune(dir: &Path) -> std::io::Result<()> {
    let mut names = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        if let Some(name) = entry?.file_name().to_str()
            && is_backup_name(name)
        {
            names.push(name.to_owned());
        }
    }
    for name in to_delete(names) {
        std::fs::remove_file(dir.join(name))?;
    }
    Ok(())
}

/// The backups beyond the newest [`KEEP`]. ISO dates sort as text.
fn to_delete(mut names: Vec<String>) -> Vec<String> {
    names.sort_unstable_by(|a, b| b.cmp(a));
    names.split_off(KEEP.min(names.len()))
}

/// `cook-YYYY-MM-DD.db`.
fn is_backup_name(name: &str) -> bool {
    name.strip_prefix("cook-")
        .and_then(|rest| rest.strip_suffix(".db"))
        .is_some_and(|date| date.parse::<Date>().is_ok() && date.len() == 10)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cook_core::jiff::civil::date;

    #[test]
    fn keeps_the_newest_fourteen() {
        let names: Vec<String> = (1..=20).map(|d| file_name(date(2026, 3, d))).collect();
        let mut gone = to_delete(names);
        gone.sort();
        let expected: Vec<String> = (1..=6).map(|d| file_name(date(2026, 3, d))).collect();
        assert_eq!(gone, expected);
        assert!(to_delete(vec![file_name(date(2026, 3, 1))]).is_empty());
    }

    #[test]
    fn only_backups_count() {
        assert!(is_backup_name("cook-2026-11-25.db"));
        for other in [
            "cook.db",
            "cook-2026-11-25.db.partial",
            "cook-2026-13-01.db",
            "cook-2026-1-5.db",
            "notes-2026-11-25.db",
            "cook-2026-11-25.db-wal",
        ] {
            assert!(!is_backup_name(other), "{other}");
        }
    }

    #[test]
    fn writes_records_and_prunes() {
        let dir = std::env::temp_dir().join(format!("cook-backup-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for d in 1..=15 {
            std::fs::write(dir.join(file_name(date(2026, 3, d))), b"old").unwrap();
        }
        std::fs::write(dir.join("keep-me.txt"), b"not a backup").unwrap();

        let mut db = Db::open(dir.join("cook.db")).unwrap();
        db.create_project("Webapp").unwrap();
        let today = date(2026, 3, 20);
        assert!(due(&db, today).unwrap());
        run(&mut db, &dir, today).unwrap();
        assert!(!due(&db, today).unwrap());
        assert!(due(&db, date(2026, 3, 21)).unwrap());

        let copy = Db::open(dir.join(file_name(today))).unwrap();
        assert_eq!(copy.projects().unwrap()[0].name, "Webapp");
        drop(copy);
        // 16 backups were there: the two oldest went.
        assert!(!dir.join(file_name(date(2026, 3, 1))).exists());
        assert!(!dir.join(file_name(date(2026, 3, 2))).exists());
        assert!(dir.join(file_name(date(2026, 3, 3))).exists());
        assert!(dir.join("keep-me.txt").exists());

        // A second run the same day replaces the file.
        run(&mut db, &dir, today).unwrap();
        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
