//! The loose project and task search (SPEC.md 4.2), shared by the quick
//! switcher and the entry popup. Plain data, no egui.
//!
//! The list holds the active projects, each followed by its open tasks,
//! most recently used first. Typing filters loosely: every word typed must
//! appear somewhere in "Project › Task", in any case, so `web log` finds
//! **Webapp › Fix login**.

use cook_core::jiff::Timestamp;
use cook_core::{Project, ProjectId, Task, TaskId};

/// One line of the list: a project, or one of its open tasks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub project: ProjectId,
    pub task: Option<TaskId>,
    pub project_name: String,
    pub task_title: Option<String>,
    /// `project_name › task_title`, lowercased, for matching.
    key: String,
}

/// `Webapp` or `Webapp › Fix login`.
pub fn label(project: &str, task: Option<&str>) -> String {
    match task {
        Some(task) => format!("{project} \u{203a} {task}"),
        None => project.to_owned(),
    }
}

/// Every item, in list order. `projects` may include archived ones (they're
/// left out); `tasks` are open tasks, as `Db::open_tasks` returns them.
pub fn items(projects: &[Project], tasks: &[Task]) -> Vec<Item> {
    let mut active: Vec<&Project> = projects.iter().filter(|p| !p.is_archived()).collect();
    // Most recently used first; never used ones keep the sidebar order
    // (the sort is stable).
    active.sort_by_key(|p| std::cmp::Reverse(p.last_used.unwrap_or(Timestamp::MIN)));
    let mut out = Vec::with_capacity(active.len() + tasks.len());
    for p in active {
        out.push(item(p, None));
        let mut own: Vec<&Task> = tasks
            .iter()
            .filter(|t| t.project_id == p.id && !t.is_done())
            .collect();
        own.sort_by_key(|t| std::cmp::Reverse(t.last_used.unwrap_or(Timestamp::MIN)));
        out.extend(own.into_iter().map(|t| item(p, Some(t))));
    }
    out
}

fn item(p: &Project, t: Option<&Task>) -> Item {
    let task_title = t.map(|t| t.title.clone());
    Item {
        project: p.id,
        task: t.map(|t| t.id),
        key: label(&p.name, task_title.as_deref()).to_lowercase(),
        project_name: p.name.clone(),
        task_title,
    }
}

/// The words typed, lowercased, for [`Item::matches`] and [`matches`].
pub fn words(query: &str) -> Vec<String> {
    query.split_whitespace().map(str::to_lowercase).collect()
}

/// Whether every word appears in `text`, in any case.
pub fn matches(text: &str, words: &[String]) -> bool {
    let text = text.to_lowercase();
    words.iter().all(|w| text.contains(w.as_str()))
}

impl Item {
    /// Whether every word appears in `Project › Task`.
    pub fn matches(&self, words: &[String]) -> bool {
        words.iter().all(|w| self.key.contains(w.as_str()))
    }
}

/// The items `query` matches, in list order. An empty query matches all.
pub fn filter<'a>(items: &'a [Item], query: &str) -> Vec<&'a Item> {
    let words = words(query);
    items.iter().filter(|item| item.matches(&words)).collect()
}

/// What typing `query` offers: the matches, or, when nothing matches,
/// creating a project by that name (SPEC.md 4.2).
#[derive(Debug, PartialEq, Eq)]
pub enum Offer<'a> {
    Matches(Vec<&'a Item>),
    Create(String),
}

pub fn offer<'a>(items: &'a [Item], query: &str) -> Offer<'a> {
    let matches = filter(items, query);
    let name = query.trim();
    if matches.is_empty() && !name.is_empty() {
        Offer::Create(name.to_owned())
    } else {
        Offer::Matches(matches)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cook_core::Db;
    use cook_core::jiff::{ToSpan, tz::TimeZone};

    fn db() -> Db {
        let mut db = Db::open_in_memory().unwrap();
        db.set_time_zone(TimeZone::UTC);
        db.set_clock(Some("2026-11-25T15:00:00Z".parse().unwrap()));
        db
    }

    fn entry(db: &mut Db, project: ProjectId, task: Option<TaskId>, hours_ago: i64) {
        let end = db.now() - hours_ago.hours();
        db.add_entry(&cook_core::EntryInput {
            project_id: project,
            task_id: task,
            start: end - 30.minutes(),
            end: Some(end),
            note: String::new(),
        })
        .unwrap();
    }

    fn labels(items: &[&Item]) -> Vec<String> {
        items
            .iter()
            .map(|i| label(&i.project_name, i.task_title.as_deref()))
            .collect()
    }

    #[test]
    fn web_log_finds_webapp_fix_login() {
        let mut db = db();
        let web = db.create_project("Webapp").unwrap();
        db.create_task(web.id, "Fix login", None).unwrap();
        db.create_task(web.id, "Dark mode", None).unwrap();
        let blog = db.create_project("Blog").unwrap();
        db.create_task(blog.id, "Write post", None).unwrap();
        let all = items(&db.projects().unwrap(), &db.open_tasks().unwrap());
        assert_eq!(labels(&filter(&all, "web log")), ["Webapp › Fix login"]);
        assert_eq!(
            labels(&filter(&all, "LOG")),
            ["Webapp › Fix login", "Blog", "Blog › Write post"]
        );
        assert_eq!(labels(&filter(&all, "  ")).len(), 5);
        assert_eq!(
            offer(&all, "web log"),
            Offer::Matches(filter(&all, "web log"))
        );
        assert_eq!(offer(&all, " Garden "), Offer::Create("Garden".into()));
        assert_eq!(offer(&all, ""), Offer::Matches(all.iter().collect()));
    }

    #[test]
    fn most_recently_used_first_without_archived_projects_or_done_tasks() {
        let mut db = db();
        let web = db.create_project("Webapp").unwrap();
        let login = db.create_task(web.id, "Fix login", None).unwrap();
        let review = db.create_task(web.id, "Code review", None).unwrap();
        let done = db.create_task(web.id, "Old task", None).unwrap();
        db.set_task_done(done.id, true).unwrap();
        let thesis = db.create_project("Thesis").unwrap();
        let unused = db.create_project("Unused").unwrap();
        let old = db.create_project("Old").unwrap();
        db.create_task(old.id, "Hidden", None).unwrap();
        db.archive_project(old.id).unwrap();
        entry(&mut db, web.id, Some(login.id), 5);
        entry(&mut db, web.id, Some(review.id), 3);
        entry(&mut db, thesis.id, None, 1);
        let all = items(&db.projects().unwrap(), &db.open_tasks().unwrap());
        assert_eq!(
            labels(&all.iter().collect::<Vec<_>>()),
            [
                "Thesis",
                "Webapp",
                "Webapp › Code review",
                "Webapp › Fix login",
                "Unused"
            ]
        );
        assert_eq!(all[2].task, Some(review.id));
        assert_eq!(all[2].project, web.id);
        let _ = unused;
    }
}
