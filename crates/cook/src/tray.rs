//! What the tray shows (SPEC.md 4.1): the tooltip and the right-click menu.
//! The icon is the pan from `crate::icon`; the platform layer puts them on
//! screen.
#![cfg_attr(not(windows), allow(dead_code))]

use cook_core::jiff::Timestamp;
use cook_core::{EntryId, Project, ProjectId, format_clock};

/// How many recent projects the menu lists.
pub const RECENT: usize = 5;
/// Project and task names are cut to this many characters in the tooltip
/// and menu. Windows tooltips hold 127 characters.
const NAME_CHARS: usize = 40;

/// The running timer, as the tray shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Timer {
    pub entry: EntryId,
    pub project_id: ProjectId,
    pub start: Timestamp,
    pub project: String,
    pub task: Option<String>,
    /// Palette index.
    pub color: u8,
}

/// `Webapp · Fix login · 1:23`, or with `idle` set (a question waits, see
/// `crate::idle`), `Webapp · Fix login · idle since 14:05`.
pub fn timer_line(timer: &Timer, now: Timestamp, idle: Option<&str>) -> String {
    let mut parts = vec![short(&timer.project)];
    if let Some(task) = &timer.task {
        parts.push(short(task));
    }
    parts.push(match idle {
        Some(idle) => idle.to_owned(),
        None => format_clock(now.as_second() - timer.start.as_second()),
    });
    parts.join(" · ")
}

pub fn tooltip(timer: Option<&Timer>, now: Timestamp, idle: Option<&str>) -> String {
    match timer {
        Some(timer) => timer_line(timer, now, idle),
        None => "No timer running".to_owned(),
    }
}

fn short(name: &str) -> String {
    if name.chars().count() <= NAME_CHARS {
        name.to_owned()
    } else {
        let mut cut: String = name.chars().take(NAME_CHARS - 1).collect();
        cut.push('…');
        cut
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuAction {
    Stop,
    Start(ProjectId),
    Open,
    Quit,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuItem {
    /// Greyed-out text.
    Label(String),
    Action(String, MenuAction),
    Separator,
}

/// The right-click menu (SPEC.md 4.1): the running timer with Stop, the
/// last 5 projects, Open and Quit ("Quit demo" in demo mode).
pub fn menu(line: Option<String>, recent: &[Project], demo: bool) -> Vec<MenuItem> {
    let mut items = Vec::new();
    match line {
        Some(line) => {
            items.push(MenuItem::Label(line));
            items.push(MenuItem::Action("Stop".into(), MenuAction::Stop));
        }
        None => items.push(MenuItem::Label("No timer running".into())),
    }
    if !recent.is_empty() {
        items.push(MenuItem::Separator);
        for p in recent {
            items.push(MenuItem::Action(short(&p.name), MenuAction::Start(p.id)));
        }
    }
    items.push(MenuItem::Separator);
    items.push(MenuItem::Action("Open".into(), MenuAction::Open));
    let quit = if demo { "Quit demo" } else { "Quit" };
    items.push(MenuItem::Action(quit.into(), MenuAction::Quit));
    items
}

/// The projects the menu offers: not archived, not the one already
/// running, most recently used first, then never-used ones in sidebar
/// order.
pub fn recent_projects(mut projects: Vec<Project>, running: Option<ProjectId>) -> Vec<Project> {
    projects.retain(|p| !p.is_archived() && Some(p.id) != running);
    // `projects()` comes in sidebar order, and the sort is stable.
    projects.sort_by(|a, b| b.last_used.cmp(&a.last_used));
    projects.truncate(RECENT);
    projects
}

#[cfg(test)]
mod tests {
    use super::*;
    use cook_core::Db;

    fn at(s: &str) -> Timestamp {
        format!("2026-03-10T{s}Z").parse().unwrap()
    }

    fn timer(task: Option<&str>) -> Timer {
        Timer {
            entry: "019a0000-0000-7000-8000-000000000001".parse().unwrap(),
            project_id: "019a0000-0000-7000-8000-000000000002".parse().unwrap(),
            start: at("09:00:00"),
            project: "Webapp".into(),
            task: task.map(Into::into),
            color: 0,
        }
    }

    #[test]
    fn tooltips_follow_the_spec() {
        let now = at("10:23:59");
        assert_eq!(
            tooltip(Some(&timer(Some("Fix login"))), now, None),
            "Webapp · Fix login · 1:23"
        );
        assert_eq!(tooltip(Some(&timer(None)), now, None), "Webapp · 1:23");
        assert_eq!(
            tooltip(Some(&timer(None)), now, Some("idle since 09:40")),
            "Webapp · idle since 09:40"
        );
        assert_eq!(tooltip(None, now, None), "No timer running");
    }

    #[test]
    fn long_names_are_cut() {
        let mut t = timer(Some(&"t".repeat(300)));
        t.project = "p".repeat(300);
        let tip = tooltip(Some(&t), at("10:00:00"), None);
        assert!(tip.chars().count() < 100, "{tip}");
        assert!(tip.contains('…'));
    }

    #[test]
    fn the_menu_has_the_timer_projects_open_and_quit() {
        let mut db = Db::open_in_memory().unwrap();
        let p = db.create_project("Webapp").unwrap();
        let items = menu(Some("Webapp · 1:23".into()), &db.projects().unwrap(), false);
        assert_eq!(
            items,
            [
                MenuItem::Label("Webapp · 1:23".into()),
                MenuItem::Action("Stop".into(), MenuAction::Stop),
                MenuItem::Separator,
                MenuItem::Action("Webapp".into(), MenuAction::Start(p.id)),
                MenuItem::Separator,
                MenuItem::Action("Open".into(), MenuAction::Open),
                MenuItem::Action("Quit".into(), MenuAction::Quit),
            ]
        );
        assert_eq!(menu(None, &[], false).len(), 4);
        assert_eq!(
            menu(None, &[], true).last(),
            Some(&MenuItem::Action("Quit demo".into(), MenuAction::Quit))
        );
    }

    #[test]
    fn recent_projects_are_the_last_five_used_and_not_archived() {
        let mut db = Db::open_in_memory().unwrap();
        db.set_clock(Some(at("08:00:00")));
        let ids: Vec<ProjectId> = (0..8)
            .map(|i| db.create_project(&format!("P{i}")).unwrap().id)
            .collect();
        // Used in the order P3, P1, P5, P6 (P6 last, still running).
        for (i, p) in [3, 1, 5, 6].into_iter().enumerate() {
            db.set_clock(Some(at(&format!("{:02}:00:00", 8 + i))));
            db.start(ids[p], None, "").unwrap();
        }
        db.archive_project(ids[5]).unwrap();
        let names: Vec<String> = recent_projects(db.projects().unwrap(), Some(ids[6]))
            .into_iter()
            .map(|p| p.name)
            .collect();
        // P6 runs, P5 is archived; then never-used ones in sidebar order.
        assert_eq!(names, ["P1", "P3", "P0", "P2", "P4"]);
    }
}
