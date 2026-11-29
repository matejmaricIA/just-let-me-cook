//! A developer tool for trying the background process by hand before the
//! window process can edit anything (steps 3–5). Never part of `cook.exe`.
//!
//! It works on the data folder in `COOK_DATA_DIR`, the same variable that
//! points a test instance of `cook` at it:
//!
//! ```text
//! $env:COOK_DATA_DIR = "F:\scratch\cook-data"
//! cargo run -p cook --example dbtool -- seed            # projects, tasks, past entries
//! cargo run -p cook --example dbtool -- start Webapp    # writes, then tells cook "changed"
//! cargo run -p cook --example dbtool -- set idle_minutes 1
//! cargo run -p cook --example dbtool -- state           # timer, settings, app_state
//! ```
//!
//! Commands: `seed`, `seed-week` (two weeks of made-up work, for looking at
//! the main window), `seed-calendar` (fixed weeks around Wed 25 Nov 2026,
//! for step 4's Week view tour with `COOK_TOUR_NOW=2026-11-25T15:00`),
//! `start <project> [task]`, `stop`, `set idle_minutes <n>`,
//! `set hotkey <text>`, `set theme dark|light|system`, `set start_with_os true|false`,
//! `set week_start monday|sunday`, `set clock 24h|12h`, `set day_start <HH:MM>`,
//! `set last_seen <seconds ago>`, `backdate <seconds>`,
//! `idle <minutes>` / `away <minutes>` (an idle question for the running
//! entry, the user back now), `answer continue|stop|keep` (what the idle
//! popup's buttons do), `app_state <key> <value>`, `state`,
//! `entries [days]` (the last 2 days, or `days`, in local time), `notify`.

use std::io::{Read, Write};
use std::path::PathBuf;

use cook_core::jiff::{Timestamp, ToSpan};
use cook_core::{Db, EntryInput, IdleChoice, format_hm};

fn main() {
    let dir = PathBuf::from(std::env::var_os("COOK_DATA_DIR").expect("set COOK_DATA_DIR"));
    std::fs::create_dir_all(&dir).unwrap();
    let mut db = Db::open(dir.join("cook.db")).unwrap();
    // The tour's frozen clock (local time), so states line up with it.
    if let Some(at) = std::env::var("COOK_TOUR_NOW")
        .ok()
        .and_then(|t| t.parse::<cook_core::jiff::civil::DateTime>().ok())
        .and_then(|t| t.to_zoned(db.time_zone().clone()).ok())
    {
        db.set_clock(Some(at.timestamp()));
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let wrote = match args.as_slice() {
        ["seed"] => seed(&mut db),
        ["seed-week"] => seed_week(&mut db),
        ["seed-calendar"] => seed_calendar(&mut db),
        ["set", "theme", theme] => {
            let mut s = db.settings().unwrap();
            s.theme = match *theme {
                "light" => cook_core::Theme::Light,
                "system" => cook_core::Theme::System,
                _ => cook_core::Theme::Dark,
            };
            db.save_settings(&s).unwrap();
            true
        }
        ["start", project, task @ ..] => start(&mut db, project, task.first().copied()),
        ["stop"] => {
            println!("{:?}", db.stop().unwrap().map(|s| s.discarded));
            true
        }
        ["set", "idle_minutes", n] => {
            let mut s = db.settings().unwrap();
            s.idle_minutes = n.parse().unwrap();
            db.save_settings(&s).unwrap();
            true
        }
        ["set", "hotkey", text] => {
            let mut s = db.settings().unwrap();
            s.hotkey = (*text).to_owned();
            db.save_settings(&s).unwrap();
            true
        }
        [
            "set",
            key @ ("start_with_os" | "week_start" | "clock" | "day_start"),
            value,
        ] => {
            let mut s = db.settings().unwrap();
            match *key {
                "start_with_os" => s.start_with_os = *value == "true",
                "week_start" => {
                    s.week_start = if *value == "sunday" {
                        cook_core::jiff::civil::Weekday::Sunday
                    } else {
                        cook_core::jiff::civil::Weekday::Monday
                    }
                }
                "clock" => s.clock_24h = *value != "12h",
                _ => {
                    let (h, m) = value.split_once(':').expect("HH:MM");
                    s.day_start_minutes =
                        h.parse::<u16>().unwrap() * 60 + m.parse::<u16>().unwrap();
                }
            }
            db.save_settings(&s).unwrap();
            true
        }
        // Pretends Cook stopped `secs` seconds ago (run while it's not running).
        ["set", "last_seen", secs] => {
            let ago: i64 = secs.parse().unwrap();
            db.set_last_seen(db.now() - ago.seconds()).unwrap();
            false
        }
        ["answer", choice] => answer(&mut db, choice),
        // Sets an `app_state` value, such as `hotkey_unavailable`.
        ["app_state", key, value] => {
            db.set_state(key, value).unwrap();
            true
        }
        // Saves an idle question for the running entry, as if the user had
        // been idle for the last `minutes` and is back now.
        // `away <minutes>`: the same as "Cook wasn't running" (SPEC.md 4.3).
        [kind @ ("idle" | "away"), minutes] => {
            let e = db.running().unwrap().expect("no timer runs");
            let now = db.now().as_second();
            let from = now - minutes.parse::<i64>().unwrap() * 60;
            db.set_state("idle_question", &format!("{kind} {} {from} {now}", e.id))
                .unwrap();
            true
        }
        // Moves the running entry's start `secs` seconds back.
        ["backdate", secs] => {
            let e = db.running().unwrap().expect("no timer runs");
            let mut input = EntryInput::from(&e);
            input.start = e.start - secs.parse::<i64>().unwrap().seconds();
            db.update_entry(e.id, &input).unwrap();
            true
        }
        ["state"] => {
            state(&db);
            false
        }
        ["entries"] => {
            entries(&db, 2);
            false
        }
        ["entries", days] => {
            entries(&db, days.parse().unwrap());
            false
        }
        ["projects"] => {
            for p in db.projects().unwrap() {
                println!(
                    "{} color={} order={}{}",
                    p.name,
                    p.color,
                    p.sort_order,
                    if p.is_archived() { " archived" } else { "" }
                );
                for t in db.tasks(p.id).unwrap() {
                    println!(
                        "  - {} estimate={:?} spent={} done={}",
                        t.title,
                        t.estimate_secs.map(format_hm),
                        format_hm(t.spent_secs),
                        t.is_done()
                    );
                }
                let notes = db.project_notes(p.id).unwrap();
                if !notes.is_empty() {
                    println!("  notes: {notes:?}");
                }
            }
            false
        }
        ["notify"] => true,
        _ => {
            eprintln!(
                "commands: seed | start <project> [task] | stop | set idle_minutes <n> | \
                 set hotkey <text> | state | entries | notify"
            );
            std::process::exit(2);
        }
    };
    if wrote {
        notify();
    }
}

fn seed(db: &mut Db) -> bool {
    let now = Timestamp::now();
    let names = [
        "Webapp",
        "Thesis",
        "Client site",
        "Infra",
        "Reading",
        "R&D",
        "Admin",
    ];
    for (i, name) in names.iter().enumerate() {
        let p = db.create_project(name).unwrap();
        db.create_task(p.id, "Fix login", None).unwrap();
        // One past entry each, an hour apart, so the tray's "last 5" has an order.
        let start = now - ((names.len() - i) as i64 * 2).hours();
        db.add_entry(&EntryInput {
            project_id: p.id,
            task_id: None,
            start,
            end: Some(start + 30.minutes()),
            note: String::new(),
        })
        .unwrap();
    }
    let archived = db.create_project("Old archived project").unwrap();
    db.archive_project(archived.id).unwrap();
    println!("seeded {} projects", names.len() + 1);
    true
}

/// Two weeks of made-up work for looking at the main window: projects with
/// tasks (some estimated, some done), Markdown notes, entries with notes,
/// one across midnight, and a running timer.
fn seed_week(db: &mut Db) -> bool {
    use cook_core::jiff::{Zoned, civil::Time};
    let projects = [
        (
            "Webapp",
            &[
                ("Fix login", "3h"),
                ("Password reset email", "1h30m"),
                ("Dark mode toggle", ""),
                ("Code review", ""),
            ][..],
        ),
        (
            "Thesis",
            &[
                ("Chapter 3 draft", "12h"),
                ("Literature review", ""),
                ("Figures for results", "4h"),
            ],
        ),
        (
            "Client site",
            &[("Contact form", "2h"), ("Image gallery", "")],
        ),
        ("Infra", &[("Backup script", "45m")]),
        ("Reading", &[]),
    ];
    let notes = "# Webapp\n\nRelease **v2.3** before Friday.\n\n## Next\n- [ ] ship the login fix\n- [x] reproduce the bug on staging\n- [ ] ask Ana about the email templates\n\n## Links\n1. staging: stage.example.test\n2. design doc in the shared drive\n";
    let mut ids = Vec::new();
    for (name, tasks) in projects {
        let p = db.create_project(name).unwrap();
        let mut task_ids = Vec::new();
        for (title, estimate) in tasks {
            let t = db
                .create_task(p.id, title, cook_core::parse_duration(estimate))
                .unwrap();
            task_ids.push(t.id);
        }
        ids.push((p.id, task_ids));
    }
    db.set_project_notes(ids[0].0, notes).unwrap();
    let tz = db.time_zone().clone();
    let today = Zoned::now().with_time_zone(tz.clone()).date();
    let at = |days_back: i64, h: i8, m: i8| {
        today
            .checked_sub(days_back.days())
            .unwrap()
            .to_datetime(Time::new(h, m, 0, 0).unwrap())
            .to_zoned(tz.clone())
            .unwrap()
            .timestamp()
    };
    let notes_pool = [
        "",
        "pairing with Ana",
        "",
        "blocked on the API",
        "first pass",
        "",
        "almost done",
    ];
    let mut n = 0;
    for back in (0..14).rev() {
        let weekday = today.checked_sub(back.days()).unwrap().weekday();
        if weekday == cook_core::jiff::civil::Weekday::Sunday && back != 0 {
            continue;
        }
        let mut h = 8i8;
        let mut m = 30i8;
        let end_hour = if back == 0 { 12 } else { 17 };
        while h < end_hour {
            let (p, tasks) = &ids[n % 4];
            let task = (!tasks.is_empty() && n % 3 != 2).then(|| tasks[n % tasks.len()]);
            let len = 35 + (n * 37 % 80) as i64;
            let start = at(back, h, m);
            let end = start + len.minutes();
            if end >= Timestamp::now() {
                break;
            }
            db.add_entry(&EntryInput {
                project_id: *p,
                task_id: task,
                start,
                end: Some(end),
                note: notes_pool[n % notes_pool.len()].to_owned(),
            })
            .unwrap();
            let next = end + (10 + (n * 13 % 25) as i64).minutes();
            let local = next.to_zoned(tz.clone());
            h = local.hour();
            m = local.minute();
            n += 1;
        }
    }
    // An evening session across midnight into yesterday.
    let start = at(2, 22, 40);
    db.add_entry(&EntryInput {
        project_id: ids[1].0,
        task_id: Some(ids[1].1[0]),
        start,
        end: Some(start + 110.minutes()),
        note: "late writing".into(),
    })
    .unwrap();
    db.set_task_done(ids[0].1[3], true).unwrap();
    db.set_task_done(ids[2].1[0], true).unwrap();
    let archived = db.create_project("Old archived project").unwrap();
    db.archive_project(archived.id).unwrap();
    db.start(ids[0].0, Some(ids[0].1[0]), "staging repro")
        .unwrap();
    db.update_entry(
        db.running().unwrap().unwrap().id,
        &EntryInput {
            start: Timestamp::now() - 47.minutes(),
            ..EntryInput::from(&db.running().unwrap().unwrap())
        },
    )
    .ok();
    println!("seeded {} entries over two weeks", n + 1);
    true
}

/// Fixed weeks for step 4's Week view tour: the week of Mon 23 Nov 2026 up
/// to Wed 25 Nov 15:00 with a timer running since 14:13 and a late session
/// across midnight, the whole week before, the autumn and spring clock
/// change weeks, and nothing in the week of 2 Nov. Times are local.
fn seed_calendar(db: &mut Db) -> bool {
    use cook_core::jiff::civil::DateTime;
    let tz = db.time_zone().clone();
    let at = |local: &str| {
        local
            .parse::<DateTime>()
            .unwrap()
            .to_zoned(tz.clone())
            .unwrap()
            .timestamp()
    };
    db.set_clock(Some(at("2026-11-25T15:00")));
    let mut project = |name: &str, tasks: &[(&str, &str)]| {
        let p = db.create_project(name).unwrap();
        let ids: Vec<_> = tasks
            .iter()
            .map(|(title, estimate)| {
                db.create_task(p.id, title, cook_core::parse_duration(estimate))
                    .unwrap()
                    .id
            })
            .collect();
        (p.id, ids)
    };
    let web = project(
        "Webapp",
        &[
            ("Fix login", "3h"),
            ("Code review", ""),
            ("Password reset email", "1h30m"),
        ],
    );
    let thesis = project(
        "Thesis",
        &[("Chapter 3 draft", "12h"), ("Literature review", "")],
    );
    let client = project("Client site", &[("Contact form", "2h")]);
    let reading = project("Reading", &[]);
    let (w, t, c, r) = (&web, &thesis, &client, &reading);
    #[rustfmt::skip]
    let entries = [
        // The week before (Mon 16 – Sun 22 Nov).
        (w.0, Some(w.1[0]), "2026-11-16T09:00", "2026-11-16T10:00", "login bug"),
        (t.0, Some(t.1[0]), "2026-11-16T10:30", "2026-11-16T12:00", ""),
        (c.0, Some(c.1[0]), "2026-11-16T13:00", "2026-11-16T14:30", "form layout"),
        (w.0, Some(w.1[1]), "2026-11-17T08:30", "2026-11-17T10:15", ""),
        (t.0, Some(t.1[0]), "2026-11-17T11:00", "2026-11-17T12:30", ""),
        (w.0, Some(w.1[0]), "2026-11-17T14:00", "2026-11-17T17:00", "staging repro"),
        (t.0, Some(t.1[1]), "2026-11-18T09:15", "2026-11-18T11:45", "notes"),
        (w.0, None, "2026-11-18T14:00", "2026-11-18T16:00", ""),
        (c.0, None, "2026-11-19T09:00", "2026-11-19T12:00", ""),
        (t.0, Some(t.1[0]), "2026-11-19T22:00", "2026-11-20T01:00", "late writing"),
        (r.0, None, "2026-11-20T10:00", "2026-11-20T12:00", "DDIA ch. 5"),
        (w.0, Some(w.1[2]), "2026-11-20T13:00", "2026-11-20T15:30", ""),
        (r.0, None, "2026-11-21T10:00", "2026-11-21T11:00", ""),
        // This week, up to Wednesday 15:00.
        (w.0, Some(w.1[0]), "2026-11-23T08:45", "2026-11-23T10:30", ""),
        (t.0, Some(t.1[0]), "2026-11-23T10:45", "2026-11-23T12:15", "outline"),
        (c.0, Some(c.1[0]), "2026-11-23T13:30", "2026-11-23T16:45", ""),
        (w.0, Some(w.1[1]), "2026-11-24T09:00", "2026-11-24T10:00", ""),
        (t.0, Some(t.1[1]), "2026-11-24T10:15", "2026-11-24T12:00", ""),
        (r.0, None, "2026-11-24T13:00", "2026-11-24T14:00", ""),
        (w.0, Some(w.1[0]), "2026-11-24T14:30", "2026-11-24T16:00", "pairing with Ana"),
        (t.0, Some(t.1[0]), "2026-11-24T22:40", "2026-11-25T00:30", "late writing"),
        (c.0, None, "2026-11-25T08:30", "2026-11-25T09:45", ""),
        (w.0, Some(w.1[0]), "2026-11-25T10:00", "2026-11-25T12:30", "blocked on the API"),
        (r.0, None, "2026-11-25T13:15", "2026-11-25T13:50", ""),
        // The autumn change (25 Oct 2026, 03:00 → 02:00): a night session
        // across midnight and the change, 23:30 CEST to 04:00 CET.
        (w.0, None, "2026-10-23T09:00", "2026-10-23T12:00", ""),
        (t.0, Some(t.1[0]), "2026-10-24T23:30", "2026-10-25T04:00", "night shift"),
        (r.0, None, "2026-10-25T10:00", "2026-10-25T12:00", ""),
        // The spring change (29 Mar 2026, 02:00 → 03:00).
        (w.0, None, "2026-03-28T10:00", "2026-03-28T12:00", ""),
        (t.0, None, "2026-03-29T01:00", "2026-03-29T04:00", "across the change"),
        (r.0, None, "2026-03-29T10:00", "2026-03-29T11:30", ""),
    ];
    for (project, task, from, to, note) in entries {
        db.add_entry(&EntryInput {
            project_id: project,
            task_id: task,
            start: at(from),
            end: Some(at(to)),
            note: note.into(),
        })
        .unwrap();
    }
    let archived = db.create_project("Old archived project").unwrap();
    db.archive_project(archived.id).unwrap();
    db.set_clock(Some(at("2026-11-25T14:13")));
    db.start(web.0, Some(web.1[0]), "staging repro").unwrap();
    db.set_clock(None);
    println!("seeded {} entries and a running timer", entries.len());
    true
}

fn start(db: &mut Db, project: &str, task: Option<&str>) -> bool {
    let p = db
        .projects()
        .unwrap()
        .into_iter()
        .find(|p| p.name == project)
        .expect("no such project");
    let task = task.map(|title| {
        db.tasks(p.id)
            .unwrap()
            .into_iter()
            .find(|t| t.title == title)
            .expect("no such task")
            .id
    });
    let started = db.start(p.id, task, "").unwrap();
    println!("started {} at {}", p.name, started.entry.start);
    true
}

/// Answers the waiting idle question the way the popup's buttons do:
/// `resolve_idle`, clear the question, then "changed".
fn answer(db: &mut Db, choice: &str) -> bool {
    let choice = match choice {
        "continue" => IdleChoice::DiscardAndContinue,
        "stop" => IdleChoice::DiscardAndStop,
        "keep" => IdleChoice::Keep,
        _ => panic!("answer continue|stop|keep"),
    };
    let text = db.state("idle_question").unwrap().unwrap_or_default();
    let parts: Vec<&str> = text.split(' ').collect();
    let [_kind, entry, from, back] = parts[..] else {
        panic!("no question waits: {text:?}");
    };
    let from = Timestamp::from_second(from.parse().unwrap()).unwrap();
    let back = Timestamp::from_second(back.parse().expect("the user isn't back yet")).unwrap();
    let outcome = db
        .resolve_idle(entry.parse().unwrap(), from, back, choice)
        .unwrap();
    db.set_state("idle_question", "").unwrap();
    println!("{outcome:?}");
    true
}

fn state(db: &Db) {
    let running = db.running().unwrap();
    match &running {
        Some(e) => println!(
            "running: {} {:?} since {} ({})",
            db.project(e.project_id).unwrap().name,
            e.task_title,
            e.start,
            format_hm(e.duration_secs(db.now()))
        ),
        None => println!("running: none"),
    }
    let s = db.settings().unwrap();
    println!(
        "settings: idle_minutes={} hotkey={:?} day_start={:02}:{:02} start_with_os={} \
         theme={:?} week_start={:?} clock_24h={}",
        s.idle_minutes,
        s.hotkey,
        s.day_start_minutes / 60,
        s.day_start_minutes % 60,
        s.start_with_os,
        s.theme,
        s.week_start,
        s.clock_24h
    );
    for key in [
        "last_seen",
        "last_backup",
        "idle_question",
        "hotkey_unavailable",
        "main_window",
    ] {
        let value = db.state(key).unwrap();
        let shown = match (key, &value) {
            ("last_seen", Some(v)) => {
                let t = Timestamp::from_second(v.parse().unwrap()).unwrap();
                format!("{v} ({t}, {} s ago)", db.now().as_second() - t.as_second())
            }
            (_, Some(v)) => format!("{v:?}"),
            (_, None) => "-".into(),
        };
        println!("app_state {key}: {shown}");
    }
}

/// Entries of the last `days` days in local time: `Mon 16 Nov 07:15:00 -
/// Mon 16 Nov 08:45:00  1h 30m  Thesis > Literature review  "reading notes"`.
fn entries(db: &Db, days: i64) {
    let now = db.now();
    let tz = db.time_zone().clone();
    let local = |t: Timestamp| {
        t.to_zoned(tz.clone())
            .strftime("%a %d %b %H:%M:%S")
            .to_string()
    };
    for e in db.entries_between(now - (days * 24).hours(), now).unwrap() {
        let mut what = db.project(e.project_id).map(|p| p.name).unwrap_or_default();
        if let Some(task) = &e.task_title {
            what = format!("{what} > {task}");
        }
        let note = if e.note.is_empty() {
            String::new()
        } else {
            format!("  {:?}", e.note)
        };
        println!(
            "{} - {}  {:>7}  {what}{note}",
            local(e.start),
            e.end.map_or("running".into(), local),
            format_hm(e.duration_secs(now)),
        );
    }
}

/// Tells a `COOK_DATA_DIR` instance of `cook` that the data changed, over
/// the same pipe the window process uses.
fn notify() {
    let mut session = 0u32;
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::{
            RemoteDesktop::ProcessIdToSessionId, Threading::GetCurrentProcessId,
        };
        let _ = ProcessIdToSessionId(GetCurrentProcessId(), &mut session);
    }
    // The instance on this data folder: `paths::instance_tag` (a copy of
    // `paths::folder_hash`, which tests the value).
    let dir = std::env::var("COOK_DATA_DIR").unwrap_or_default();
    let text = dir.to_lowercase().replace('/', "\\");
    let hash = text
        .trim_end_matches('\\')
        .bytes()
        .fold(0x811c_9dc5u32, |h, b| {
            (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
        });
    let name = format!(r"\\.\pipe\just-let-me-cook-dev-{hash:08x}-{session}");
    match std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&name)
    {
        Ok(mut pipe) => {
            pipe.write_all(b"changed").unwrap();
            let mut reply = [0u8; 1];
            let _ = pipe.read_exact(&mut reply);
            println!("notified cook: {}", reply[0] as char);
        }
        Err(_) => println!("cook isn't running (no {name})"),
    }
}
