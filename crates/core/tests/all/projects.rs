//! Projects and tasks (SPEC.md 3): archive and delete, task delete.

use cook_core::{DeleteSummary, Error, PALETTE_SIZE};

use crate::common::*;

#[test]
fn new_projects_rotate_colors_and_go_last() {
    let mut db = db_at("2026-03-10 09:00");
    let projects: Vec<_> = (0..14)
        .map(|i| db.create_project(&format!("P{i}")).unwrap())
        .collect();
    let colors: Vec<u8> = projects.iter().map(|p| p.color).collect();
    assert_eq!(colors, [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 0, 1]);
    let names: Vec<_> = db.projects().unwrap().into_iter().map(|p| p.name).collect();
    assert_eq!(names[0], "P0");
    assert_eq!(names[13], "P13");

    db.set_project_color(projects[0].id, 7).unwrap();
    assert_eq!(db.project(projects[0].id).unwrap().color, 7);
    assert!(matches!(
        db.set_project_color(projects[0].id, PALETTE_SIZE),
        Err(Error::BadColor)
    ));
}

#[test]
fn names_are_trimmed_and_required_but_not_unique() {
    let mut db = db_at("2026-03-10 09:00");
    assert!(matches!(db.create_project("  \n "), Err(Error::EmptyName)));
    let a = db.create_project("  Webapp ").unwrap();
    assert_eq!(a.name, "Webapp");
    db.create_project("Webapp").unwrap();
    db.rename_project(a.id, "Old webapp").unwrap();
    assert_eq!(db.project(a.id).unwrap().name, "Old webapp");
    assert!(matches!(
        db.create_task(a.id, "", None),
        Err(Error::EmptyName)
    ));
}

#[test]
fn reordering_sets_the_sidebar_order() {
    let mut db = db_at("2026-03-10 09:00");
    let a = db.create_project("A").unwrap();
    let b = db.create_project("B").unwrap();
    let c = db.create_project("C").unwrap();
    db.reorder_projects(&[c.id, a.id, b.id]).unwrap();
    let order: Vec<_> = db.projects().unwrap().into_iter().map(|p| p.id).collect();
    assert_eq!(order, [c.id, a.id, b.id]);
}

#[test]
fn notes_are_saved_per_project() {
    let mut db = db_at("2026-03-10 09:00");
    let a = db.create_project("A").unwrap();
    assert_eq!(db.project_notes(a.id).unwrap(), "");
    db.set_project_notes(a.id, "# Plan\n- [ ] ship\n").unwrap();
    assert_eq!(db.project_notes(a.id).unwrap(), "# Plan\n- [ ] ship\n");
}

#[test]
fn archiving_stops_the_project_timer_and_keeps_its_time() {
    let mut db = db_at("2026-03-10 09:00");
    let (a, _) = project_with_task(&mut db, "A");
    let e = db.start(a.id, None, "").unwrap().entry;
    set_now(&mut db, "2026-03-10 10:00");
    let stopped = db.archive_project(a.id).unwrap().unwrap();
    assert_eq!(stopped.entry.id, e.id);
    assert!(db.running().unwrap().is_none());
    assert_eq!(db.entry(e.id).unwrap().end, Some(at("2026-03-10 10:00")));

    let p = db.project(a.id).unwrap();
    assert_eq!(p.archived_at, Some(at("2026-03-10 10:00")));
    assert!(
        db.projects().unwrap().iter().any(|p| p.id == a.id),
        "archived projects are still listed"
    );
    assert_eq!(db.project_total(a.id, None).unwrap(), H);

    assert!(matches!(
        db.start(a.id, None, ""),
        Err(Error::ProjectArchived)
    ));
    assert!(
        db.open_tasks().unwrap().is_empty(),
        "the switcher hides archived projects' tasks"
    );

    db.unarchive_project(a.id).unwrap();
    assert!(!db.project(a.id).unwrap().is_archived());
    db.start(a.id, None, "").unwrap();
}

#[test]
fn archiving_leaves_another_project_timer_running() {
    let mut db = db_at("2026-03-10 09:00");
    let a = db.create_project("A").unwrap();
    let b = db.create_project("B").unwrap();
    db.start(b.id, None, "").unwrap();
    assert_eq!(db.archive_project(a.id).unwrap(), None);
    assert_eq!(db.running().unwrap().unwrap().project_id, b.id);
}

#[test]
fn only_archived_projects_can_be_deleted_and_they_take_everything_with_them() {
    let mut db = db_at("2026-03-12 09:00");
    let (a, t) = project_with_task(&mut db, "A");
    let (b, _) = project_with_task(&mut db, "B");
    db.add_entry(&input(
        a.id,
        Some(t.id),
        "2026-03-10 09:00",
        "2026-03-10 10:00",
    ))
    .unwrap();
    add(&mut db, a.id, "2026-03-11 09:00", "2026-03-11 09:30");
    let kept = add(&mut db, b.id, "2026-03-11 10:00", "2026-03-11 11:00");

    assert!(matches!(db.delete_project(a.id), Err(Error::NotArchived)));
    db.archive_project(a.id).unwrap();
    assert_eq!(
        db.project_delete_summary(a.id).unwrap(),
        DeleteSummary {
            entries: 2,
            tasks: 1,
            secs: 90 * MIN
        }
    );
    db.delete_project(a.id).unwrap();

    assert!(matches!(db.project(a.id), Err(Error::NotFound)));
    assert!(matches!(db.task(t.id), Err(Error::NotFound)));
    assert_eq!(db.projects().unwrap().len(), 1);
    let left = db
        .entries_between(at("2026-03-10 00:00"), at("2026-03-12 00:00"))
        .unwrap();
    assert_eq!(left, [kept]);
    assert!(matches!(
        db.create_task(a.id, "x", None),
        Err(Error::NotFound)
    ));
}

#[test]
fn deleting_a_task_keeps_its_entries_in_the_project() {
    let mut db = db_at("2026-03-12 09:00");
    let (a, t) = project_with_task(&mut db, "A");
    let e = db
        .add_entry(&input(
            a.id,
            Some(t.id),
            "2026-03-10 09:00",
            "2026-03-10 10:00",
        ))
        .unwrap();
    db.delete_task(t.id).unwrap();
    let e = db.entry(e.id).unwrap();
    assert_eq!((e.project_id, e.task_id, e.task_title), (a.id, None, None));
    assert_eq!(db.project_total(a.id, None).unwrap(), H);
    assert!(db.tasks(a.id).unwrap().is_empty());
    assert!(matches!(db.delete_task(t.id), Err(Error::NotFound)));
}

#[test]
fn tasks_are_a_checklist_with_done_ones_last() {
    let mut db = db_at("2026-03-10 09:00");
    let p = db.create_project("A").unwrap();
    let t1 = db.create_task(p.id, "One", None).unwrap();
    let t2 = db.create_task(p.id, "Two", Some(90 * MIN)).unwrap();
    let t3 = db.create_task(p.id, "Three", Some(0)).unwrap();
    assert_eq!(t3.estimate_secs, None, "a zero estimate means none");
    db.reorder_tasks(&[t3.id, t1.id, t2.id]).unwrap();
    db.set_task_done(t1.id, true).unwrap();
    set_now(&mut db, "2026-03-10 10:00");
    db.set_task_done(t3.id, true).unwrap();

    let order: Vec<_> = db.tasks(p.id).unwrap().into_iter().map(|t| t.id).collect();
    assert_eq!(
        order,
        [t2.id, t3.id, t1.id],
        "open first, then most recently done"
    );
    assert_eq!(
        db.task(t1.id).unwrap().done_at,
        Some(at("2026-03-10 09:00"))
    );

    let done_today = db
        .tasks_done_between(at("2026-03-10 00:00"), at("2026-03-11 00:00"))
        .unwrap();
    assert_eq!(
        done_today.iter().map(|t| t.id).collect::<Vec<_>>(),
        [t1.id, t3.id]
    );

    db.set_task_done(t1.id, false).unwrap();
    assert!(!db.task(t1.id).unwrap().is_done());
    db.set_task_estimate(t2.id, None).unwrap();
    db.rename_task(t2.id, "Two!").unwrap();
    let t2 = db.task(t2.id).unwrap();
    assert_eq!((t2.title.as_str(), t2.estimate_secs), ("Two!", None));
}

#[test]
fn last_used_orders_the_switcher() {
    let mut db = db_at("2026-03-12 18:00");
    let (a, ta) = project_with_task(&mut db, "A");
    let (b, tb) = project_with_task(&mut db, "B");
    db.add_entry(&input(
        a.id,
        Some(ta.id),
        "2026-03-10 09:00",
        "2026-03-10 10:00",
    ))
    .unwrap();
    db.add_entry(&input(
        b.id,
        Some(tb.id),
        "2026-03-11 09:00",
        "2026-03-11 10:00",
    ))
    .unwrap();
    let c = db.create_project("Never used").unwrap();

    let last = |id| {
        db.projects()
            .unwrap()
            .into_iter()
            .find(|p| p.id == id)
            .unwrap()
            .last_used
    };
    assert_eq!(last(a.id), Some(at("2026-03-10 09:00")));
    assert_eq!(last(b.id), Some(at("2026-03-11 09:00")));
    assert_eq!(last(c.id), None);
    let tasks = db.open_tasks().unwrap();
    assert_eq!(
        tasks.iter().find(|t| t.id == tb.id).unwrap().last_used,
        Some(at("2026-03-11 09:00"))
    );
    assert_eq!(db.last_entry().unwrap().unwrap().project_id, b.id);
}
