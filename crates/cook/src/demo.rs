//! Demo mode (SPEC.md 4.14): `cook --demo` runs an instance of its own on a
//! `cook-demo` folder next to `cook.exe`, with made-up data, and deletes the
//! folder when it quits. It has its own pipe names (`paths::instance_tag`),
//! no global hotkey, no backups and no start with Windows (step 7,
//! Decision 8), so it never touches a real instance or its data.
//!
//! The data is about six weeks of work up to today, from a fixed pattern
//! (Decision 9). It's made in an in-memory database and written to the
//! folder as one file, since a few hundred single writes would take seconds
//! on a spinning disk.
#![cfg_attr(not(windows), allow(dead_code))]

use std::path::Path;
use std::time::Duration;

use cook_core::jiff::civil::{Date, Time, Weekday};
use cook_core::jiff::{Timestamp, ToSpan, tz::TimeZone};
use cook_core::{Db, EntryInput, ProjectId, TaskId, parse_duration};

use crate::paths;

/// The file that marks a folder as the demo's own: only a folder with it is
/// ever deleted.
pub const MARKER: &str = "demo.txt";

const MARKER_TEXT: &str = "This folder holds the made-up data of Just Let Me Cook!'s demo \
mode (cook --demo). It's deleted when the demo quits.\r\n";

/// How many days back the entries go.
const DAYS: i64 = 42;

/// How long the demo's timer has been running when it starts.
pub const RUNNING_MINUTES: i64 = 47;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Folder {
    Missing,
    Empty,
    /// Has the marker: left over from a demo that didn't quit (a crash, a
    /// shutdown).
    Ours,
    /// Something else that happens to have the name.
    Foreign,
}

fn folder(dir: &Path) -> Folder {
    if !dir.exists() {
        Folder::Missing
    } else if dir.join(MARKER).is_file() {
        Folder::Ours
    } else if std::fs::read_dir(dir).is_ok_and(|mut d| d.next().is_none()) {
        Folder::Empty
    } else {
        Folder::Foreign
    }
}

/// Makes `dir` the demo's data folder with fresh data as of `now`: a folder
/// left over from an earlier demo is wiped first; one that isn't the demo's
/// is refused. Called once this process owns the demo's pipe, so a demo that
/// is still running is never wiped.
pub fn prepare(dir: &Path, now: Timestamp) -> Result<(), String> {
    match folder(dir) {
        Folder::Foreign => {
            return Err(format!(
                "{} already exists and isn't the demo's folder, so the demo won't use it. \
                 Move it away or delete it, then try again.",
                dir.display()
            ));
        }
        Folder::Ours => remove_now(dir)
            .map_err(|e| format!("Can't clear the old demo folder {}:\n{e}", dir.display()))?,
        Folder::Missing | Folder::Empty => {}
    }
    let made = (|| -> Result<(), String> {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        std::fs::write(dir.join(MARKER), MARKER_TEXT).map_err(|e| e.to_string())?;
        let mut db = Db::open_in_memory().map_err(|e| e.to_string())?;
        seed(&mut db, now).map_err(|e| e.to_string())?;
        db.backup_to(paths::db_file(dir)).map_err(|e| e.to_string())
    })();
    made.map_err(|e| format!("Can't make the demo's data in {}:\n{e}", dir.display()))
}

/// Deletes the demo's folder once it has quit (its database closed). Tries
/// for a couple of seconds, in case a virus scanner still holds a file.
pub fn remove(dir: &Path) {
    if folder(dir) == Folder::Ours {
        let _ = remove_now(dir);
    }
}

fn remove_now(dir: &Path) -> std::io::Result<()> {
    let mut last = Ok(());
    for _ in 0..20 {
        match std::fs::remove_dir_all(dir) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => last = Err(e),
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    last
}

// ---- the made-up data --------------------------------------------------------------

/// A small fixed random sequence (xorshift), so every demo shows the same
/// pattern of work.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn below(&mut self, n: u64) -> i64 {
        (self.next() % n) as i64
    }

    fn chance(&mut self, percent: u64) -> bool {
        self.next() % 100 < percent
    }
}

/// A made-up project: its name, how often it's worked on, and its tasks
/// (title, estimate, and how many days ago it was finished, if it was).
type ProjectSpec = (
    &'static str,
    i64,
    &'static [(&'static str, &'static str, Option<i64>)],
);

struct Project {
    id: ProjectId,
    /// Open tasks, and done ones with the day they were finished: entries
    /// on a done task stop before that day.
    tasks: Vec<(TaskId, Option<i64>)>,
    /// How often it's picked for a block of work.
    weight: i64,
}

const WEBAPP_NOTES: &str = "# Webapp\n\nRelease **v2.4** before Friday.\n\n## Next\n\
- [ ] ship the login fix\n- [x] reproduce the bug on staging\n\
- [ ] ask Ana about the email templates\n\n## Links\n1. staging: stage.example.test\n\
2. design doc in the shared drive\n";

const THESIS_NOTES: &str = "# Thesis\n\nDraft of chapter 3 due **15 January**.\n\n\
## Chapter 3\n- [x] outline\n- [ ] methods section\n- [ ] results tables\n\n\
## Ask the supervisor\n1. scope of the case study\n2. which citation style\n";

const CLIENT_NOTES: &str = "# Client site\n\nSmall business site, fixed price.\n\n\
- [x] contact form\n- [ ] gallery with the new photos\n- [ ] launch checklist\n";

const ENTRY_NOTES: &[&str] = &[
    "pairing with Ana",
    "blocked on the API",
    "first pass",
    "almost done",
    "review comments",
    "call with the client",
    "notes from the meeting",
    "tests",
];

/// Fills `db` with about six weeks of work up to `now`, in `db`'s time zone:
/// six projects and an archived one, tasks with estimates (some done),
/// notes, weekday work with breaks and the odd evening or weekend session,
/// and a timer running on Webapp › Fix login for [`RUNNING_MINUTES`].
pub fn seed(db: &mut Db, now: Timestamp) -> cook_core::Result<()> {
    let tz = db.time_zone().clone();
    let today = tz.to_datetime(now).date();
    let at = |day: Date, minutes: i64| local(&tz, day, minutes);
    let back = |days: i64| today.checked_sub(days.days()).unwrap_or(today);
    db.set_clock(Some(at(back(DAYS + 7), 9 * 60)));

    let mut projects = Vec::new();
    let specs: [ProjectSpec; 6] = [
        (
            "Webapp",
            34,
            &[
                ("Fix login", "3h", None),
                ("Password reset email", "1h30m", None),
                ("Dark mode toggle", "4h", None),
                ("Code review", "", None),
                ("Release v2.3", "2h", Some(12)),
            ],
        ),
        (
            "Thesis",
            24,
            &[
                ("Chapter 3 draft", "12h", None),
                ("Literature review", "", None),
                ("Figures for results", "4h", None),
                ("Chapter 2 edits", "6h", Some(20)),
            ],
        ),
        (
            "Client site",
            16,
            &[
                ("Image gallery", "5h", None),
                ("Launch checklist", "1h", None),
                ("Contact form", "2h", Some(9)),
            ],
        ),
        (
            "Infra",
            8,
            &[
                ("Server updates", "", None),
                ("Backup script", "45m", Some(16)),
            ],
        ),
        ("Reading", 8, &[("Papers for chapter 3", "", None)]),
        ("Admin", 10, &[("Invoices", "", None), ("Email", "", None)]),
    ];
    for (name, weight, tasks) in specs {
        let p = db.create_project(name)?;
        let mut ids = Vec::new();
        for &(title, estimate, done) in tasks {
            let t = db.create_task(p.id, title, parse_duration(estimate))?;
            ids.push((t.id, done));
        }
        projects.push(Project {
            id: p.id,
            tasks: ids,
            weight,
        });
    }
    db.set_project_notes(projects[0].id, WEBAPP_NOTES)?;
    db.set_project_notes(projects[1].id, THESIS_NOTES)?;
    db.set_project_notes(projects[2].id, CLIENT_NOTES)?;
    // The site before this one: worked on in the first weeks, archived since.
    let old = db.create_project("Old site")?;
    let old = Project {
        id: old.id,
        tasks: Vec::new(),
        weight: 16,
    };

    // Each block of work ends this long before the running timer starts.
    let latest = now - (RUNNING_MINUTES + 3).minutes();
    let mut rng = Rng(0x5eed_c00c_2026_1128);
    let add = |db: &mut Db, rng: &mut Rng, days_back: i64, start: Timestamp, end: Timestamp| {
        if end > latest {
            return Ok(());
        }
        // Before it was archived, Old site took Client site's place.
        let pool: Vec<&Project> = if days_back > 28 {
            projects
                .iter()
                .enumerate()
                .map(|(i, p)| if i == 2 { &old } else { p })
                .collect()
        } else {
            projects.iter().collect()
        };
        let total: i64 = pool.iter().map(|p| p.weight).sum();
        let mut pick = rng.below(total as u64);
        let project = pool
            .iter()
            .find(|p| {
                pick -= p.weight;
                pick < 0
            })
            .unwrap_or(&pool[0]);
        let open: Vec<TaskId> = project
            .tasks
            .iter()
            .filter(|(_, done)| done.is_none_or(|d| days_back > d))
            .map(|(id, _)| *id)
            .collect();
        let task = (!open.is_empty() && rng.chance(75))
            .then(|| open[rng.below(open.len() as u64) as usize]);
        let note = if rng.chance(22) {
            ENTRY_NOTES[rng.below(ENTRY_NOTES.len() as u64) as usize]
        } else {
            ""
        };
        db.add_entry(&EntryInput {
            project_id: project.id,
            task_id: task,
            start,
            end: Some(end),
            note: note.to_owned(),
        })
        .map(drop)
    };

    db.set_clock(Some(now));
    for days_back in (0..=DAYS).rev() {
        let day = back(days_back);
        match day.weekday() {
            Weekday::Saturday => {
                if rng.chance(40) {
                    let start = at(day, 10 * 60 + rng.below(40));
                    let end = start + (60 + rng.below(60)).minutes();
                    add(db, &mut rng, days_back, start, end)?;
                }
            }
            Weekday::Sunday => {
                if rng.chance(25) {
                    let start = at(day, 20 * 60 + rng.below(30));
                    let end = start + (50 + rng.below(50)).minutes();
                    add(db, &mut rng, days_back, start, end)?;
                }
            }
            weekday => {
                let finish = if weekday == Weekday::Friday {
                    16 * 60
                } else {
                    17 * 60 + 30
                };
                let finish = finish + rng.below(50) as i32;
                let mut t = at(day, 8 * 60 + 30 + rng.below(40));
                let mut lunch = false;
                loop {
                    let len = 35 + rng.below(90);
                    let end = t + len.minutes();
                    if minutes_of(&tz, end) > finish {
                        break;
                    }
                    add(db, &mut rng, days_back, t, end)?;
                    let mut next = end + (5 + rng.below(15)).minutes();
                    if !lunch && minutes_of(&tz, next) >= 12 * 60 {
                        lunch = true;
                        next += (40 + rng.below(25)).minutes();
                    }
                    t = next;
                }
                if rng.chance(30) {
                    let start = at(day, 20 * 60 + 30 + rng.below(20));
                    let end = start + (45 + rng.below(45)).minutes();
                    add(db, &mut rng, days_back, start, end)?;
                }
            }
        }
    }

    // Finished tasks and the archived project, at the times they happened.
    for p in &projects {
        for &(id, done) in &p.tasks {
            if let Some(days) = done {
                db.set_clock(Some(at(back(days), 16 * 60 + 40)));
                db.set_task_done(id, true)?;
            }
        }
    }
    db.set_clock(Some(at(back(26), 18 * 60)));
    db.archive_project(old.id)?;

    db.set_clock(Some(now - RUNNING_MINUTES.minutes()));
    let webapp = &projects[0];
    db.start(webapp.id, Some(webapp.tasks[0].0), "staging repro")?;
    db.set_clock(None);
    Ok(())
}

/// The instant `minutes` after local midnight on `day`.
fn local(tz: &TimeZone, day: Date, minutes: i64) -> Timestamp {
    let m = minutes.clamp(0, 24 * 60 - 1);
    let time = Time::new((m / 60) as i8, (m % 60) as i8, 0, 0).unwrap_or(Time::midnight());
    day.to_datetime(time)
        .to_zoned(tz.clone())
        .map_or_else(|_| Timestamp::UNIX_EPOCH, |z| z.timestamp())
}

/// Minutes after local midnight.
fn minutes_of(tz: &TimeZone, t: Timestamp) -> i32 {
    let dt = tz.to_datetime(t);
    i32::from(dt.hour()) * 60 + i32::from(dt.minute())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cet() -> TimeZone {
        TimeZone::posix("CET-1CEST,M3.5.0,M10.5.0/3").unwrap()
    }

    fn demo_db(now: Timestamp) -> Db {
        let mut db = Db::open_in_memory().unwrap();
        db.set_time_zone(cet());
        seed(&mut db, now).unwrap();
        db.set_clock(Some(now));
        db
    }

    fn now() -> Timestamp {
        // Wed 25 Nov 2026, 15:00 in CET.
        "2026-11-25T14:00:00Z".parse().unwrap()
    }

    #[test]
    fn the_demo_has_projects_tasks_notes_and_six_weeks_of_work() {
        let db = demo_db(now());
        let projects = db.projects().unwrap();
        assert_eq!(projects.iter().filter(|p| !p.is_archived()).count(), 6);
        assert_eq!(projects.iter().filter(|p| p.is_archived()).count(), 1);
        let webapp = &projects[0];
        assert_eq!(webapp.name, "Webapp");
        assert!(db.project_notes(webapp.id).unwrap().starts_with("# Webapp"));
        let tasks = db.tasks(webapp.id).unwrap();
        assert!(tasks.iter().any(|t| t.is_done()));
        assert!(tasks.iter().any(|t| t.estimate_secs.is_some()));

        let from = now() - (DAYS * 24 + 24).hours();
        let entries = db.entries_between(from, now()).unwrap();
        assert!(entries.len() > 120, "{} entries", entries.len());
        // Most weekdays have work; nothing overlaps or lies ahead.
        let mut days: Vec<Date> = entries
            .iter()
            .map(|e| cet().to_datetime(e.start).date())
            .collect();
        days.dedup();
        assert!(days.len() >= 30, "{} days", days.len());
        for pair in entries.windows(2) {
            let end = pair[0].end.unwrap_or(now());
            assert!(end <= pair[1].start, "{:?} overlaps {:?}", pair[0], pair[1]);
        }
        assert!(entries.iter().all(|e| e.end.unwrap_or(now()) <= now()));
        assert!(entries.iter().any(|e| !e.note.is_empty()));
    }

    #[test]
    fn a_timer_runs_on_webapp_fix_login() {
        let db = demo_db(now());
        let running = db.running().unwrap().unwrap();
        assert_eq!(running.task_title.as_deref(), Some("Fix login"));
        assert_eq!(running.start, now() - RUNNING_MINUTES.minutes());
        assert_eq!(running.note, "staging repro");
    }

    #[test]
    fn the_same_day_gives_the_same_data() {
        let list = |db: &Db| {
            db.entries_between(now() - (DAYS * 24 + 24).hours(), now())
                .unwrap()
                .into_iter()
                .map(|e| (e.start, e.end, e.task_title, e.note))
                .collect::<Vec<_>>()
        };
        assert_eq!(list(&demo_db(now())), list(&demo_db(now())));
    }

    #[test]
    fn early_in_the_day_the_timer_still_fits() {
        // 00:20 on a Monday: last night's work ended before the timer.
        let db = demo_db("2026-11-29T23:20:00Z".parse().unwrap());
        assert!(db.running().unwrap().is_some());
    }

    #[test]
    fn only_the_demos_own_folder_is_wiped() {
        let base = std::env::temp_dir().join(format!("cook-demo-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let dir = base.join(paths::DEMO_DIR);
        // A fresh folder: made, with the marker and the data.
        prepare(&dir, now()).unwrap();
        assert!(dir.join(MARKER).is_file());
        let db = Db::open(paths::db_file(&dir)).unwrap();
        assert_eq!(db.projects().unwrap().len(), 7);
        drop(db);
        // Left over: wiped and made again.
        std::fs::write(dir.join("extra.txt"), b"left over").unwrap();
        prepare(&dir, now()).unwrap();
        assert!(!dir.join("extra.txt").exists());
        // Quitting removes it.
        remove(&dir);
        assert!(!dir.exists());
        // Someone else's folder of that name is refused and left alone.
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("mine.txt"), b"keep").unwrap();
        assert!(prepare(&dir, now()).is_err());
        remove(&dir);
        assert!(dir.join("mine.txt").is_file());
        let _ = std::fs::remove_dir_all(&base);
    }
}
