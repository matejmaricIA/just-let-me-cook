//! A developer check, in debug builds only (or with the `tour` feature).
//! With `COOK_TOUR=<folder>` the main window goes through its screens; with
//! `COOK_TOUR_CLICKS=<folder>` it plays a script of clicks, drags and
//! typing as egui input events. Each saves PNGs from the window's own
//! framebuffer (`ViewportCommand::Screenshot`, so nothing else on the
//! screen is captured) and closes the window at the end.
//!
//! Step 3's scripts click fixed points of a 1100×720 window at 100% scale,
//! laid out as `dbtool seed-week` leaves the data. Step 4's Week scripts
//! (`COOK_TOUR_WEEK`, `COOK_TOUR_WEEK_CLICKS`) run on `dbtool seed-calendar`
//! with the clock frozen by `COOK_TOUR_NOW` (local time, such as
//! `2026-11-25T15:00`), and aim at times in the Week view ([`Spot`])
//! instead of pixels. `COOK_TOUR_WEEK_SYNC` runs with the background
//! process and the real clock.
//!
//! Step 5 moved the tour from the main window to the window process, so it
//! also drives the switcher and the idle popup, on their own or over the
//! main window: its input goes to the window a step names, through an egui
//! plugin (which sees every window's input), and rows and buttons are
//! clicked by their label. Its scripts are text ([`parse`]).

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cook_core::Db;
use cook_core::jiff::civil::{Date, date};
use eframe::egui::{
    self, Event, Key, Modifiers, PointerButton, Pos2, ViewportCommand, ViewportId, pos2,
};

use super::project_page::Tab;

#[derive(Clone, Copy, Debug)]
pub enum Stop {
    /// The Day view, `n` days before today.
    Day(i64),
    /// The page of the `n`th active project.
    Project(usize, Tab),
    /// The delete confirmation for the first archived project.
    ConfirmDelete,
    /// The Week view, `n` weeks before this one.
    Week(i32),
    /// The Week view of the week with this day.
    WeekOf(Date),
    /// The Day view of this day.
    DayOf(Date),
    /// The entry popup for the `n`th entry the Day or Week view shows.
    Edit(usize),
    /// The entry popup for the running timer.
    EditRunning,
    /// Scrolls the Week view so now is in sight.
    ScrollToNow,
    /// Moves the frozen clock on by this many minutes (`COOK_TOUR_NOW`).
    Clock(i64),
    /// Draws the switcher and the popup over the main window inside it, for
    /// screenshots (`Context::set_embed_viewports`).
    Embed(bool),
}

/// A point in the Week view, found from where it was drawn last frame.
#[derive(Clone, Copy, Debug)]
pub enum Spot {
    /// Column (0 = the week's first day) and a clock time on that day.
    At(usize, i8, i8),
    /// The running entry's start plus this many minutes.
    Running(i32),
}

#[derive(Clone, Copy, Debug)]
enum Step {
    Go(Stop),
    Shot(&'static str),
    /// A trace mark only (with COOK_TRACE: the private working set here).
    Mark(&'static str),
    /// Scrolls by `dy` points with the pointer at `(x, y)`.
    Wheel(f32, f32, f32),
    Click(f32, f32),
    RightClick(f32, f32),
    Drag(f32, f32, f32, f32),
    /// A click at a spot in the Week view.
    ClickAt(Spot),
    /// A drag between two spots in the Week view, with these modifiers held.
    DragAt(Spot, Spot, Modifiers),
    /// The pointer moved between two spots, no button held.
    MoveAt(Spot, Spot),
    Type(&'static str),
    Key(Key, Modifiers),
    WaitMs(u64),
    /// Waits without asking for frames: only the window's own repaints
    /// happen meanwhile (each `ui_frame` in `COOK_TRACE`).
    Idle(u64),
    /// Where the input steps after this go.
    To(Win),
    /// A click on a switcher row or a popup button, by its label.
    ClickLabel(&'static str),
    /// The pointer moved onto a label, no button pressed (step 6: hover
    /// texts on the Stats screen).
    HoverLabel(&'static str),
    /// Holds the UI thread for this many ms, as a slow disk or GPU driver
    /// would (step 7: the window must survive commands meanwhile).
    Stall(u64),
}

use Step::*;

const SCREENS: &[Step] = &[
    Go(Stop::Day(0)),
    Shot("1-day-today"),
    Go(Stop::Day(2)),
    Shot("2-day-before"),
    Go(Stop::Project(0, Tab::Tasks)),
    Shot("3-tasks"),
    Go(Stop::Project(0, Tab::Notes)),
    Shot("4-notes"),
    Go(Stop::Project(0, Tab::Log)),
    Shot("5-log"),
    Go(Stop::Project(1, Tab::Tasks)),
    Shot("6-tasks-other"),
    Go(Stop::ConfirmDelete),
    Shot("7-confirm-delete"),
    Key(Key::Escape, NONE),
    Go(Stop::Day(2)),
    // The switcher as a second window (Ctrl+K): the main window's text
    // must stay intact while it's open.
    Key(Key::K, CTRL),
    WaitMs(800),
    Shot("8-with-switcher-open"),
];

const NONE: Modifiers = Modifiers::NONE;
const CTRL: Modifiers = Modifiers::COMMAND;
const ALT: Modifiers = Modifiers::ALT;
const CTRL_SHIFT: Modifiers = Modifiers {
    alt: false,
    ctrl: true,
    shift: true,
    mac_cmd: false,
    command: true,
};

/// Starts on the Day view with Webapp › Fix login running (seed-week).
const CLICKS: &[Step] = &[
    Shot("a0-start"),
    // A new project from the sidebar: it opens on its Tasks tab.
    Click(70.0, 432.0),
    Type("Garden"),
    Key(Key::Enter, NONE),
    WaitMs(300),
    Shot("a1-created"),
    // A task with an estimate typed with a decimal comma.
    Click(580.0, 106.0),
    Type("Plant tulips"),
    Click(975.0, 106.0),
    Type("1,5h"),
    Key(Key::Enter, NONE),
    WaitMs(300),
    Shot("a2-task"),
    // Start its timer (stops Webapp, which ran long enough to keep).
    Click(1032.0, 146.0),
    WaitMs(300),
    Shot("a3-started"),
    // Recolor from the header's dot: the third swatch (green).
    Click(263.0, 31.0),
    WaitMs(300),
    Shot("a4-colors"),
    Click(330.0, 62.0),
    WaitMs(300),
    // Notes save about a second after typing stops.
    Click(272.0, 69.0),
    WaitMs(200),
    Click(600.0, 200.0),
    Type("# Plan"),
    Key(Key::Enter, NONE),
    Type("- [ ] bulbs"),
    WaitMs(1500),
    Shot("a5-notes"),
    // Day view, a day back with ←, and today again with T.
    Key(Key::Num1, CTRL),
    Key(Key::ArrowLeft, NONE),
    WaitMs(200),
    Shot("a6-day-before"),
    Key(Key::T, NONE),
    WaitMs(200),
    // Drag Garden (last in the sidebar) to the top.
    Drag(100.0, 430.0, 100.0, 262.0),
    WaitMs(300),
    Shot("a7-reordered"),
    // Archive it from its context menu: the timer on it stops (under a
    // minute, so it's thrown away and the window says so).
    RightClick(100.0, 270.0),
    WaitMs(300),
    Shot("a8-menu"),
    Click(130.0, 290.0),
    WaitMs(300),
    Shot("a9-archived"),
    // Open the Archived group (higher up now that no timer runs), then
    // delete Garden from its context menu.
    Click(70.0, 402.0),
    WaitMs(300),
    RightClick(100.0, 434.0),
    WaitMs(300),
    Shot("b0-archived-menu"),
    Click(130.0, 484.0),
    WaitMs(300),
    Shot("b1-confirm"),
    Key(Key::Enter, NONE),
    WaitMs(300),
    Shot("b2-deleted"),
];

/// The screens again, without screenshots (their buffers would count): for
/// the memory on each screen, from `COOK_TRACE` (`COOK_TOUR_RAM`).
const RAM: &[Step] = &[
    WaitMs(1500),
    Mark("day-today"),
    Go(Stop::Day(2)),
    WaitMs(1500),
    Mark("day-before"),
    Go(Stop::Project(0, Tab::Tasks)),
    WaitMs(1500),
    Mark("tasks"),
    Go(Stop::Project(0, Tab::Notes)),
    WaitMs(1500),
    Mark("notes"),
    Go(Stop::Project(0, Tab::Log)),
    WaitMs(1500),
    Mark("log"),
    // Scroll the Log down through several pages.
    Wheel(600.0, 400.0, -6000.0),
    WaitMs(300),
    Wheel(600.0, 400.0, -6000.0),
    WaitMs(1500),
    Mark("log-scrolled"),
    Go(Stop::Week(0)),
    WaitMs(1500),
    Mark("week"),
    Go(Stop::Week(1)),
    WaitMs(1500),
    Mark("week-before"),
    // Scroll the week up and down, then open the popup.
    Wheel(600.0, 400.0, 600.0),
    WaitMs(300),
    Wheel(600.0, 400.0, -1200.0),
    WaitMs(1500),
    Mark("week-scrolled"),
    Go(Stop::Edit(0)),
    WaitMs(1500),
    Mark("week-popup"),
    Key(Key::Escape, NONE),
    Go(Stop::Day(0)),
    WaitMs(1500),
    Mark("day-again"),
    Key(Key::K, CTRL),
    WaitMs(1500),
    Mark("with-switcher"),
    WaitMs(5000),
    Mark("with-switcher-5s-later"),
];

/// For checking "changed" both ways with the background process running:
/// the measuring script runs `cook toggle` between the shots, and the last
/// click stops the timer from the sidebar.
const SYNC: &[Step] = &[
    Shot("s0-running"),
    WaitMs(3000),
    Shot("s1-after-toggle"),
    WaitMs(3000),
    Shot("s2-after-second-toggle"),
    Click(208.0, 80.0),
    WaitMs(1500),
    Shot("s3-stopped-here"),
];

/// The Week view's screens on `seed-calendar`, clock at Wed 25 Nov 2026
/// 15:00 (`COOK_TOUR_WEEK`).
const WEEK_SCREENS: &[Step] = &[
    Go(Stop::Week(0)),
    WaitMs(300),
    Shot("w1-this-week"),
    Go(Stop::Week(1)),
    WaitMs(300),
    Shot("w2-last-week"),
    // The clock change weeks, scrolled to the top: the night of the change.
    Go(Stop::WeekOf(date(2026, 10, 25))),
    Wheel(700.0, 400.0, 2000.0),
    WaitMs(300),
    Shot("w3-dst-autumn"),
    Go(Stop::WeekOf(date(2026, 3, 29))),
    WaitMs(300),
    Shot("w4-dst-spring"),
    Wheel(700.0, 400.0, -300.0),
    WaitMs(300),
    Go(Stop::WeekOf(date(2026, 11, 4))),
    WaitMs(300),
    Shot("w5-empty-week"),
    // The popup for Tuesday's late session, across midnight.
    Go(Stop::Week(0)),
    WaitMs(300),
    Go(Stop::Edit(7)),
    WaitMs(300),
    Shot("w6-popup-edit"),
    Key(Key::Escape, NONE),
    WaitMs(200),
    // A new entry dragged out early on Wednesday, and its popup.
    DragAt(Spot::At(2, 7, 10), Spot::At(2, 8, 20), NONE),
    WaitMs(300),
    Shot("w7-popup-new"),
    Type("thes"),
    WaitMs(300),
    Shot("w8-popup-search"),
    Key(Key::Escape, NONE),
    WaitMs(200),
    // The running timer's popup, and the Day view's.
    Go(Stop::EditRunning),
    WaitMs(300),
    Shot("w9-popup-running"),
    Key(Key::Escape, NONE),
    Go(Stop::DayOf(date(2026, 11, 24))),
    WaitMs(200),
    Go(Stop::Edit(0)),
    WaitMs(300),
    Shot("x0-day-popup"),
    Key(Key::Escape, NONE),
];

/// Editing on `seed-calendar` with the clock at Wed 25 Nov 2026 15:00
/// (`COOK_TOUR_WEEK_CLICKS`). `dbtool entries 14` afterwards shows what
/// each step left (see docs/step4-results.md).
const WEEK_CLICKS: &[Step] = &[
    Go(Stop::Week(1)),
    WaitMs(300),
    Shot("c0-last-week"),
    // Drag out Monday 07:15–08:45 and pick Thesis › Literature review by
    // typing; Enter picks, a note, Enter saves.
    DragAt(Spot::At(0, 7, 15), Spot::At(0, 8, 45), NONE),
    WaitMs(300),
    Type("thesis lit"),
    WaitMs(200),
    Shot("c1-search"),
    Key(Key::Enter, NONE),
    WaitMs(200),
    Type("reading notes"),
    Key(Key::Enter, NONE),
    WaitMs(300),
    Shot("c2-created"),
    // Move Tuesday's 08:30–10:15, grabbed at 09:00, up to 07:30: 07:00–08:45.
    DragAt(Spot::At(1, 9, 0), Spot::At(1, 7, 30), NONE),
    WaitMs(300),
    Shot("c3-moved"),
    // Wednesday's 09:15–11:45: its top edge up to 08:00, then its bottom
    // edge with Alt to 12:07 exactly.
    DragAt(Spot::At(2, 9, 16), Spot::At(2, 8, 0), NONE),
    WaitMs(300),
    DragAt(Spot::At(2, 11, 44), Spot::At(2, 12, 7), ALT),
    WaitMs(300),
    Shot("c4-resized"),
    // Monday's 10:30–12:00 dragged up over 09:00–10:00 stops against it:
    // 10:00–11:30.
    DragAt(Spot::At(0, 11, 0), Spot::At(0, 9, 30), NONE),
    WaitMs(300),
    Shot("c5-stopped-at-neighbour"),
    // This week: dragging out Thursday (ahead of now) makes nothing, and
    // the running timer's start dragged into the future stops at now.
    Go(Stop::Week(0)),
    WaitMs(300),
    DragAt(Spot::At(3, 9, 0), Spot::At(3, 11, 0), NONE),
    WaitMs(300),
    DragAt(Spot::At(2, 14, 14), Spot::At(2, 17, 0), NONE),
    WaitMs(300),
    Shot("c6-future"),
    // The Day view's popup: Tuesday's last entry ends at 17:30 instead.
    Go(Stop::DayOf(date(2026, 11, 24))),
    WaitMs(200),
    Go(Stop::Edit(3)),
    WaitMs(300),
    Key(Key::Tab, NONE),
    Key(Key::Tab, NONE),
    Key(Key::A, CTRL),
    Type("17:30"),
    WaitMs(200),
    Shot("c7-day-popup"),
    Key(Key::Enter, NONE),
    WaitMs(300),
    Shot("c8-day-changed"),
    // Back to last week: click Friday's Reading block (the popup opens),
    // Esc, and Delete deletes the selected entry.
    Go(Stop::Week(1)),
    WaitMs(300),
    ClickAt(Spot::At(4, 11, 0)),
    WaitMs(300),
    Key(Key::Escape, NONE),
    WaitMs(200),
    Key(Key::Delete, NONE),
    WaitMs(300),
    Shot("c9-deleted"),
    // Undo three times (the delete, the Day view's end, the running
    // start), then redo once (the running start again).
    Key(Key::Z, CTRL),
    WaitMs(300),
    Shot("d0-undo-1"),
    Key(Key::Z, CTRL),
    WaitMs(300),
    Shot("d1-undo-2"),
    Key(Key::Z, CTRL),
    WaitMs(300),
    Shot("d2-undo-3"),
    Key(Key::Z, CTRL_SHIFT),
    WaitMs(300),
    Shot("d3-redo"),
];

/// With the background process and the real clock, on `seed-week`
/// (`COOK_TOUR_WEEK_SYNC`): the running timer's start dragged 30 minutes
/// earlier; the checking script then runs `cook toggle` (the tray's stop)
/// while the Week view shows it; `Ctrl+Z` undoes the moved start and keeps
/// the stop; a second `cook toggle` resumes.
const WEEK_SYNC: &[Step] = &[
    Go(Stop::Week(0)),
    WaitMs(500),
    Shot("y0-week"),
    Go(Stop::ScrollToNow),
    WaitMs(300),
    DragAt(Spot::Running(1), Spot::Running(-30), NONE),
    WaitMs(500),
    Shot("y1-moved-start"),
    WaitMs(4000),
    Shot("y2-stopped-by-tray"),
    Key(Key::Z, CTRL),
    WaitMs(500),
    Shot("y3-undone"),
    WaitMs(4000),
    Shot("y4-resumed"),
];

/// What a drag costs, and that nothing repaints after it
/// (`COOK_TOUR_WEEK_DRAG`, on `seed-calendar`): with the timer stopped from
/// the sidebar, a block is dragged around for 2 seconds, then the window
/// is left alone for 5. With `COOK_TRACE`, each frame is a `ui_frame` line.
const WEEK_DRAG: &[Step] = &[
    Click(208.0, 80.0),
    Go(Stop::Week(1)),
    WaitMs(500),
    // For comparison: the pointer moving over the week, no button held.
    Mark("hover-start"),
    MoveAt(Spot::At(0, 11, 15), Spot::At(4, 15, 0)),
    MoveAt(Spot::At(4, 15, 0), Spot::At(0, 8, 0)),
    MoveAt(Spot::At(0, 8, 0), Spot::At(2, 18, 0)),
    MoveAt(Spot::At(2, 18, 0), Spot::At(0, 11, 15)),
    Mark("hover-end"),
    Idle(1000),
    Mark("drag-start"),
    // Monday's 10:30–12:00, grabbed in the middle, around its free time
    // and across the week (it stops at its neighbours), and back.
    DragAt(Spot::At(0, 11, 15), Spot::At(4, 15, 0), NONE),
    DragAt(Spot::At(0, 11, 15), Spot::At(0, 8, 0), NONE),
    DragAt(Spot::At(0, 10, 45), Spot::At(2, 18, 0), NONE),
    DragAt(Spot::At(0, 11, 15), Spot::At(0, 11, 15), NONE),
    Mark("drag-end"),
    Idle(5000),
    Mark("idle-end"),
];

/// The step 5 scripts, in the text form of [`parse`]. Each runs on the
/// window it names: the switcher or the idle popup on its own (started with
/// `cook --ui switcher` / `--ui idle`), or the main window.
///
/// `COOK_TOUR_SWITCHER`: the switcher on its own, in whatever state the
/// data folder is in (a running timer, stopped, "idle since").
const SWITCHER_SCREENS: &str = "
    wait 300; shot 1-list;
    key down; key down; key down; wait 200; shot 2-moved;
    type web log; wait 200; shot 3-filtered;
    key ctrl+a; type Garden; wait 200; shot 4-create;
    key ctrl+a; key backspace; key tab; type staging repro; wait 200; shot 5-note;
    key esc";

/// `COOK_TOUR_SWITCHER_OVER`: over the main window, drawn inside it so its
/// framebuffer holds both (an immediate window can't take screenshots).
const SWITCHER_OVER: &str = "
    wait 300; embed on; key ctrl+k; wait 500; shot o1-over-main;
    type thes; wait 200; shot o2-over-main-filtered;
    key esc; wait 300; embed off; wait 200; shot o3-closed";

/// `COOK_TOUR_SWITCHER_CLICKS`: the plan's click script over the main
/// window, on `seed-calendar` with the clock frozen at Wed 25 Nov 2026
/// 15:00 (`COOK_TOUR_NOW`) and moved on between steps; `dbtool entries 1`
/// and `dbtool state` afterwards show what each step left.
const SWITCHER_CLICKS: &str = "
    wait 300; shot c0-start;
    to main; key ctrl+k; wait 400; to switcher; type web log; key enter; wait 400;
    mark c1-already-running;
    to main; key ctrl+k; wait 400; to switcher; type thes lit; key enter; wait 400; shot c2-thesis;
    to main; key ctrl+k; wait 400; to switcher; key tab; type reading notes; key esc; wait 400;
    shot c3-note;
    clock +10;
    to main; key ctrl+k; wait 400; to switcher; type Garden; key enter; wait 400; shot c4-garden;
    clock +5;
    to main; key ctrl+k; wait 400; to switcher; key enter; wait 400; shot c5-stopped;
    clock +5;
    to main; key ctrl+k; wait 400; to switcher; key enter; wait 400; shot c6-resumed;
    to main; key ctrl+k; wait 400; to switcher; type web log; key enter; wait 400;
    mark c7-discarded-message; key esc; wait 400;
    clock +5;
    to main; key ctrl+k; wait 400; to switcher; type read; wait 200; click Reading; wait 400;
    shot c8-clicked-reading";

/// `COOK_TOUR_IDLE`: the idle popup, on its own or over the main window,
/// whichever this process is. An `Enter` while it doesn't have the
/// keyboard must not answer it; then `Keep` is clicked, unless
/// `COOK_TOUR_IDLE_ANSWER` names another button.
const IDLE: &str = "
    wait 500; shot i1-popup; to idle; key enter; wait 400; shot i2-after-enter-unfocused";

/// The step 7 scripts. `COOK_TOUR_SETTINGS`: the Settings screen in each
/// state, on any data (`dbtool app_state hotkey_unavailable <hotkey>` first
/// shows the "used by another program" line).
const SETTINGS_SCREENS: &str = "
    wait 300; click Settings; wait 400; shot s1-settings;
    click Change; wait 300; shot s2-recording;
    key ctrl+k; wait 300; shot s3-refused; key esc; wait 300;
    click idle-minutes; key ctrl+a; type abc; key enter; wait 300; shot s4-wrong-minutes;
    click idle-minutes; key esc; wait 300;
    click day-start; key ctrl+a; type 25:00; key enter; wait 300; shot s5-wrong-time;
    click day-start; key esc; wait 300; shot s6-back";

/// `COOK_TOUR_SETTINGS_CLICKS`: every setting changed once, then Back up
/// now, Open data folder (with `COOK_TOUR_DRY_OPEN`, so no Explorer window)
/// and the Day and Week views as they now look; `dbtool state` afterwards
/// shows what each click saved.
const SETTINGS_CLICKS: &str = "
    wait 300; click Settings; wait 400; shot k0-settings;
    click Change; wait 200; key ctrl+alt+shift+k; wait 400; shot k1-hotkey;
    click idle-minutes; key ctrl+a; type 5; key enter; wait 300;
    click day-start; key ctrl+a; type 4:30; key enter; wait 300;
    click Start with Windows; wait 300;
    click Sunday; wait 300; click 12-hour; wait 300; shot k2-changed;
    click Light; wait 600; shot k3-light;
    click Back up now; wait 3000; shot k4-backed-up;
    click Open data folder; wait 300;
    click Day; wait 400; shot k5-day;
    click Week; wait 600; shot k6-week;
    click Settings; wait 300; click System; wait 300";

/// The step 6 scripts. `COOK_TOUR_STATS`: the Stats screen in each state,
/// on any data with projects: each range kind, a bar's and a day's hover
/// text, narrowed, Custom (a long range and a wrong date), an empty range.
const STATS_SCREENS: &str = "
    wait 600; click Stats; wait 900; shot t1-week;
    hover bar 2; wait 500; shot t2-bar-hover;
    click range Month; wait 700; shot t3-month;
    click range Year; wait 700; shot t4-year;
    hover heat today; wait 500; shot t5-heat-hover;
    click project #0; wait 700; shot t6-narrowed;
    click range Custom; wait 500; shot t7-custom;
    click custom-from; key ctrl+a; type 1.1.2016; key enter; wait 900; shot t8-custom-long;
    click custom-to; key ctrl+a; type soon; key enter; wait 400; shot t9-wrong-date;
    click custom-to; key esc; wait 300;
    click widen; wait 700; shot u1-all-again;
    click range Day; wait 600; shot u2-day;
    click range Year; key left; key left; key left; key left; key left; key left; key left;
    key left; key left; key left; key left; key left; wait 900; shot u3-empty-year";

/// `COOK_TOUR_STATS_CLICKS`: the plan's click script on `seed-calendar` with
/// the clock frozen at Wed 25 Nov 2026 15:00 (`COOK_TOUR_NOW`). Each read
/// leaves a `ui_stats:<kind>:<first>:<last>:<project>:<total>` trace mark.
const STATS_CLICKS: &str = "
    wait 400; click Stats; wait 700; shot k0-week;
    click range Month; wait 500; click prev range; wait 500; shot k1-october;
    click range today; wait 500; click range Year; wait 600; shot k2-year;
    click project Thesis; wait 600; shot k3-thesis;
    click project Webapp; wait 600; shot k4-webapp;
    click widen; wait 600;
    click range Custom; wait 400; click custom-from; key ctrl+a; type 16.11.; key enter; wait 400;
    click custom-to; key ctrl+a; type 2026-11-25; key enter; wait 600; shot k5-custom;
    key left; wait 500; shot k6-custom-before; key t; wait 500;
    click heat 2026-11-24; wait 600; shot k7-day-view;
    key ctrl+3; wait 600; shot k8-back-to-stats;
    click range Month; wait 500; click range Year; wait 500; click bar 47; wait 700; shot k9-week-view";

/// The memory soak (SPEC.md 11, `COOK_TOUR_SOAK`, release with the `tour`
/// feature and `COOK_TRACE`): the switcher opened over the main window and
/// closed again 50 times, a mark with the private working set after each.
fn soak_script() -> String {
    let mut s = String::from("wait 1500; mark soak-start;");
    for i in 1..=50 {
        s.push_str(&format!(
            "to main; key ctrl+k; wait 700; mark soak-open-{i}; to switcher; type web; wait 200; \
             key esc; wait 500; mark soak-closed-{i};"
        ));
    }
    s.push_str("idle 3000; mark soak-end");
    s
}

/// A script from text: steps separated by `;`, each a command and its
/// argument: `type <text>`, `key <ctrl+shift+name>`, `click <row or
/// button label>`, `to main|switcher|idle` (where the input goes), `wait
/// <ms>`, `idle <ms>`, `shot <name>`, `mark <name>`, `clock +<minutes>`,
/// `embed on|off`, `stall <ms>`, `hover <label>`. For one-off runs: `COOK_TOUR_SCRIPT`, with the
/// screenshots in `COOK_TOUR_SHOTS`.
fn parse(script: &str) -> Vec<Step> {
    let leak = |s: &str| -> &'static str { Box::leak(s.to_owned().into_boxed_str()) };
    script
        .split(';')
        .filter_map(|part| {
            let part = part.trim();
            let (cmd, arg) = part
                .split_once(' ')
                .map_or((part, ""), |(c, a)| (c, a.trim()));
            let step = match cmd {
                "" => return None,
                "shot" => Shot(leak(arg)),
                "mark" => Mark(leak(arg)),
                "wait" => WaitMs(arg.parse().ok()?),
                "idle" => Idle(arg.parse().ok()?),
                "type" => Type(leak(arg)),
                "key" => {
                    let (key, modifiers) = parse_key(arg)?;
                    Key(key, modifiers)
                }
                "click" => ClickLabel(leak(arg)),
                "hover" => HoverLabel(leak(arg)),
                "to" => To(match arg {
                    "main" => Win::Root,
                    "switcher" => Win::Switcher,
                    "idle" => Win::Idle,
                    _ => return None,
                }),
                "clock" => Go(Stop::Clock(arg.trim_start_matches('+').parse().ok()?)),
                "embed" => Go(Stop::Embed(arg == "on")),
                "stall" => Stall(arg.parse().ok()?),
                _ => return None,
            };
            Some(step)
        })
        .collect()
}

/// `ctrl+shift+z`, `enter`, `esc`, `down`, `k`.
fn parse_key(text: &str) -> Option<(Key, Modifiers)> {
    let mut modifiers = NONE;
    let mut key = None;
    for part in text.split('+').map(str::trim) {
        match part.to_ascii_lowercase().as_str() {
            "ctrl" => modifiers |= CTRL,
            "shift" => modifiers.shift = true,
            "alt" => modifiers.alt = true,
            "enter" => key = Some(Key::Enter),
            "esc" | "escape" => key = Some(Key::Escape),
            "tab" => key = Some(Key::Tab),
            "up" => key = Some(Key::ArrowUp),
            "down" => key = Some(Key::ArrowDown),
            "left" => key = Some(Key::ArrowLeft),
            "right" => key = Some(Key::ArrowRight),
            "backspace" => key = Some(Key::Backspace),
            "delete" => key = Some(Key::Delete),
            other => key = Key::from_name(&other.to_ascii_uppercase()),
        }
    }
    Some((key?, modifiers))
}

/// `COOK_TOUR_NOW`: freezes the window's clock at this local time, so the
/// scripts' times are the same on every run.
pub fn freeze_clock(db: &mut Db) {
    let Some(text) = std::env::var_os("COOK_TOUR_NOW") else {
        return;
    };
    let local = text
        .to_str()
        .and_then(|t| t.parse::<cook_core::jiff::civil::DateTime>().ok());
    if let Some(at) = local.and_then(|l| l.to_zoned(db.time_zone().clone()).ok()) {
        db.set_clock(Some(at.timestamp()));
    }
}

/// Where the tour's input goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Win {
    /// The process's first window: the main window, or the switcher or the
    /// popup on its own.
    Root,
    /// The switcher over the main window.
    Switcher,
    /// The idle popup over the main window.
    Idle,
}

/// One frame's input for one window: the events, and the modifiers held
/// meanwhile.
struct Batch {
    target: ViewportId,
    events: Vec<Event>,
    modifiers: Option<Modifiers>,
}

type Queue = Arc<Mutex<VecDeque<Batch>>>;

/// Hands the tour's input to the window it's for, before egui sees it. A
/// plugin sees every window's input; eframe's `raw_input_hook` only the
/// first window's.
struct Feed(Queue);

impl egui::Plugin for Feed {
    fn debug_name(&self) -> &'static str {
        "tour input"
    }

    fn input_hook(&mut self, _ctx: &egui::Context, raw: &mut egui::RawInput) {
        // The real mouse doesn't take part: a script's clicks in a window
        // the pointer happens to be over would otherwise be disturbed.
        raw.events.retain(|e| {
            !matches!(
                e,
                Event::PointerMoved(_)
                    | Event::MouseMoved(_)
                    | Event::PointerButton { .. }
                    | Event::PointerGone
                    | Event::MouseWheel { .. }
            )
        });
        let Ok(mut queue) = self.0.lock() else { return };
        if queue.front().is_none_or(|b| b.target != raw.viewport_id) {
            return;
        }
        let Some(batch) = queue.pop_front() else {
            return;
        };
        for e in &batch.events {
            if let Event::Key { modifiers, .. } = e {
                raw.modifiers = *modifiers;
            }
        }
        if let Some(m) = batch.modifiers {
            raw.modifiers = m;
        }
        raw.events.extend(batch.events);
    }
}

/// Labelled points the switcher's rows and the popup's buttons were drawn
/// at, for `click <label>`: (label, window, point).
static LABELS: Mutex<Vec<(String, ViewportId, Pos2)>> = Mutex::new(Vec::new());
static ACTIVE: AtomicBool = AtomicBool::new(false);

/// Called by widgets the scripts click by label.
pub fn note_spot(ctx: &egui::Context, label: &str, at: Pos2) {
    if !ACTIVE.load(Ordering::Relaxed) {
        return;
    }
    let id = ctx.viewport_id();
    if let Ok(mut labels) = LABELS.lock() {
        match labels.iter_mut().find(|(l, v, _)| l == label && *v == id) {
            Some(entry) => entry.2 = at,
            None => labels.push((label.to_owned(), id, at)),
        }
    }
}

pub struct Tour {
    dir: PathBuf,
    steps: &'static [Step],
    index: usize,
    /// Input still to send, one batch per frame and window.
    input: Queue,
    /// Where `Type`, `Key` and `Click` go.
    target: Win,
    /// The ids of the switcher and the popup over the main window.
    windows: (ViewportId, ViewportId),
    started: bool,
    until: Option<Instant>,
    shot_requested: bool,
    frames: u32,
}

/// What the window process does for the tour this frame.
pub enum Next {
    Go(Stop),
    Wait,
}

impl Tour {
    /// The script named by the environment, if any. `windows` are the ids
    /// of the switcher and the idle popup when they're over the main window.
    pub fn from_env(ctx: &egui::Context, windows: (ViewportId, ViewportId)) -> Option<Tour> {
        let var = |name| std::env::var_os(name);
        let scripts = [
            ("COOK_TOUR", SCREENS),
            ("COOK_TOUR_CLICKS", CLICKS),
            ("COOK_TOUR_RAM", RAM),
            ("COOK_TOUR_SYNC", SYNC),
            ("COOK_TOUR_WEEK", WEEK_SCREENS),
            ("COOK_TOUR_WEEK_CLICKS", WEEK_CLICKS),
            ("COOK_TOUR_WEEK_SYNC", WEEK_SYNC),
            ("COOK_TOUR_WEEK_DRAG", WEEK_DRAG),
        ];
        let texts: [(&str, &dyn Fn() -> String); 10] = [
            ("COOK_TOUR_SWITCHER", &|| SWITCHER_SCREENS.to_owned()),
            ("COOK_TOUR_SWITCHER_OVER", &|| SWITCHER_OVER.to_owned()),
            ("COOK_TOUR_SWITCHER_CLICKS", &|| SWITCHER_CLICKS.to_owned()),
            ("COOK_TOUR_IDLE", &|| {
                let answer = std::env::var("COOK_TOUR_IDLE_ANSWER").unwrap_or("Keep".into());
                format!("{IDLE}; click {answer}; wait 600; shot i3-answered")
            }),
            ("COOK_TOUR_SOAK", &soak_script),
            ("COOK_TOUR_SETTINGS", &|| SETTINGS_SCREENS.to_owned()),
            ("COOK_TOUR_SETTINGS_CLICKS", &|| SETTINGS_CLICKS.to_owned()),
            ("COOK_TOUR_STATS", &|| STATS_SCREENS.to_owned()),
            ("COOK_TOUR_STATS_CLICKS", &|| STATS_CLICKS.to_owned()),
            ("COOK_TOUR_SHOTS", &|| {
                std::env::var("COOK_TOUR_SCRIPT").unwrap_or_default()
            }),
        ];
        let (dir, steps) = scripts
            .into_iter()
            .find_map(|(name, steps)| Some((var(name)?, steps)))
            .or_else(|| {
                texts.iter().find_map(|(name, text)| {
                    let dir = var(name)?;
                    let steps: &'static [Step] = parse(&text()).leak();
                    Some((dir, steps))
                })
            })?;
        let dir = PathBuf::from(dir);
        std::fs::create_dir_all(&dir).ok()?;
        let input = Queue::default();
        ctx.add_plugin(Feed(input.clone()));
        ACTIVE.store(true, Ordering::Relaxed);
        Some(Tour {
            dir,
            steps,
            index: 0,
            input,
            target: Win::Root,
            windows,
            started: false,
            until: None,
            shot_requested: false,
            frames: 0,
        })
    }

    /// Called first thing each frame: labels are noted afresh as drawn.
    pub fn begin_frame(&self) {
        if let Ok(mut labels) = LABELS.lock() {
            labels.clear();
        }
    }

    fn pending(&self) -> usize {
        self.input.lock().map_or(0, |q| q.len())
    }

    fn target_id(&self, ctx: &egui::Context) -> ViewportId {
        match self.target {
            // Drawn inside the main window (`embed on`): its input is the
            // main window's.
            _ if ctx.embed_viewports() => ViewportId::ROOT,
            Win::Root => ViewportId::ROOT,
            Win::Switcher => self.windows.0,
            Win::Idle => self.windows.1,
        }
    }

    fn send_to(&mut self, target: ViewportId, events: Vec<Event>, modifiers: Option<Modifiers>) {
        if let Ok(mut queue) = self.input.lock() {
            queue.push_back(Batch {
                target,
                events,
                modifiers,
            });
        }
    }

    fn send(&mut self, ctx: &egui::Context, events: Vec<Event>) {
        let target = self.target_id(ctx);
        self.send_to(target, events, None);
    }

    /// Input for a window that has gone (or never came) is dropped, so the
    /// script goes on.
    fn drop_stale_input(&mut self, ctx: &egui::Context) {
        let Ok(mut queue) = self.input.lock() else {
            return;
        };
        let alive = |id: &ViewportId| {
            *id == ViewportId::ROOT || ctx.input(|i| i.raw.viewports.contains_key(id))
        };
        if queue.front().is_some_and(|b| !alive(&b.target)) {
            crate::trace::mark("tour_input_dropped");
            queue.retain(|b| alive(&b.target));
        }
    }

    /// `spot` finds a Week view spot on screen.
    pub fn next(&mut self, ctx: &egui::Context, spot: &dyn Fn(Spot) -> Option<Pos2>) -> Next {
        self.drop_stale_input(ctx);
        let pending = self.pending();
        if !matches!(self.steps.get(self.index), Some(Idle(_))) || pending > 0 {
            ctx.request_repaint();
        }
        if pending > 0 {
            return Next::Wait;
        }
        let Some(&step) = self.steps.get(self.index) else {
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return Next::Wait;
        };
        self.frames += 1;
        let first = !self.started;
        self.started = true;
        let done = match step {
            Go(stop) => {
                if first {
                    self.advance();
                    return Next::Go(stop);
                }
                true
            }
            Shot(name) => self.shot(ctx, name, first),
            Wheel(x, y, dy) => {
                if first {
                    self.send(ctx, vec![Event::PointerMoved(pos2(x, y))]);
                    self.send(
                        ctx,
                        vec![Event::MouseWheel {
                            unit: egui::MouseWheelUnit::Point,
                            delta: egui::vec2(0.0, dy),
                            phase: egui::TouchPhase::Move,
                            modifiers: NONE,
                        }],
                    );
                    self.send(ctx, Vec::new());
                }
                !first
            }
            Mark(name) => {
                crate::trace::mark(&format!("tour_{name}"));
                true
            }
            Click(x, y) => self.click(ctx, first, pos2(x, y), PointerButton::Primary),
            RightClick(x, y) => self.click(ctx, first, pos2(x, y), PointerButton::Secondary),
            Drag(x0, y0, x1, y1) => {
                if first {
                    self.drag(ctx, pos2(x0, y0), pos2(x1, y1), NONE);
                }
                !first
            }
            ClickAt(at) => {
                if first {
                    match spot(at) {
                        Some(p) => {
                            self.click(ctx, true, p, PointerButton::Primary);
                            return Next::Wait;
                        }
                        None => crate::trace::mark("tour_spot_missing"),
                    }
                }
                true
            }
            HoverLabel(label) => {
                if first {
                    match find_label(label) {
                        Some((id, at)) => {
                            self.send_to(id, vec![Event::PointerMoved(at)], None);
                            self.send_to(id, Vec::new(), None);
                            return Next::Wait;
                        }
                        None => crate::trace::mark("tour_label_missing"),
                    }
                }
                true
            }
            ClickLabel(label) => {
                if first {
                    match find_label(label) {
                        Some((id, at)) => {
                            for event in [
                                Event::PointerMoved(at),
                                button(at, PointerButton::Primary, true, NONE),
                                button(at, PointerButton::Primary, false, NONE),
                            ] {
                                self.send_to(id, vec![event], None);
                            }
                            self.send_to(id, Vec::new(), None);
                            return Next::Wait;
                        }
                        None => crate::trace::mark("tour_label_missing"),
                    }
                }
                true
            }
            MoveAt(from, to) => {
                if first {
                    match (spot(from), spot(to)) {
                        (Some(a), Some(b)) => {
                            for i in 0..=31 {
                                let p = a + (b - a) * (i.min(30) as f32 / 30.0);
                                self.send(ctx, vec![Event::PointerMoved(p)]);
                            }
                            return Next::Wait;
                        }
                        _ => crate::trace::mark("tour_spot_missing"),
                    }
                }
                true
            }
            DragAt(from, to, modifiers) => {
                if first {
                    match (spot(from), spot(to)) {
                        (Some(a), Some(b)) => {
                            self.drag(ctx, a, b, modifiers);
                            return Next::Wait;
                        }
                        _ => crate::trace::mark("tour_spot_missing"),
                    }
                }
                true
            }
            Type(text) => {
                if first {
                    self.send(ctx, vec![Event::Text(text.to_owned())]);
                    self.send(ctx, Vec::new());
                }
                !first
            }
            Key(key, modifiers) => {
                if first {
                    let event = |pressed| Event::Key {
                        key,
                        physical_key: Some(key),
                        pressed,
                        repeat: false,
                        modifiers,
                    };
                    self.send(ctx, vec![event(true)]);
                    self.send(ctx, vec![event(false)]);
                    self.send(ctx, Vec::new());
                }
                !first
            }
            To(win) => {
                self.target = win;
                true
            }
            Stall(ms) => {
                crate::trace::mark("tour_stall_start");
                std::thread::sleep(Duration::from_millis(ms));
                crate::trace::mark("tour_stall_end");
                true
            }
            WaitMs(ms) => {
                let until = *self
                    .until
                    .get_or_insert_with(|| Instant::now() + Duration::from_millis(ms));
                if Instant::now() < until {
                    ctx.request_repaint_after(Duration::from_millis(20));
                    false
                } else {
                    true
                }
            }
            Idle(ms) => {
                let until = *self
                    .until
                    .get_or_insert_with(|| Instant::now() + Duration::from_millis(ms));
                // One frame at the end, to go on. Asked again on any frame
                // in between, since each frame drops the request.
                let left = until.saturating_duration_since(Instant::now());
                ctx.request_repaint_after(left);
                left.is_zero()
            }
        };
        if done {
            self.advance();
        }
        Next::Wait
    }

    fn advance(&mut self) {
        self.index += 1;
        self.started = false;
        self.until = None;
        self.shot_requested = false;
        self.frames = 0;
    }

    fn click(&mut self, ctx: &egui::Context, first: bool, at: Pos2, which: PointerButton) -> bool {
        if first {
            self.send(ctx, vec![Event::PointerMoved(at)]);
            self.send(ctx, vec![button(at, which, true, NONE)]);
            self.send(ctx, vec![button(at, which, false, NONE)]);
            self.send(ctx, Vec::new());
        }
        !first
    }

    /// Press at `from`, move to `to` in 30 steps (one per frame, like a
    /// mouse at 60 Hz for half a second), release; `modifiers` held
    /// throughout.
    fn drag(&mut self, ctx: &egui::Context, from: Pos2, to: Pos2, modifiers: Modifiers) {
        let target = self.target_id(ctx);
        let mut batch = |events| self.send_to(target, events, Some(modifiers));
        batch(vec![Event::PointerMoved(from)]);
        batch(vec![button(from, PointerButton::Primary, true, modifiers)]);
        for i in 1..=30 {
            batch(vec![Event::PointerMoved(
                from + (to - from) * (i as f32 / 30.0),
            )]);
        }
        batch(vec![button(to, PointerButton::Primary, false, modifiers)]);
        self.send(ctx, Vec::new());
    }

    fn shot(&mut self, ctx: &egui::Context, name: &str, first: bool) -> bool {
        if first {
            return false;
        }
        if !self.shot_requested {
            // With COOK_TRACE: the private working set on this screen,
            // before the screenshot's own buffers.
            crate::trace::mark(&format!("tour_{name}"));
            ctx.send_viewport_cmd(ViewportCommand::Screenshot(Default::default()));
            self.shot_requested = true;
            return false;
        }
        let image = ctx.input(|i| {
            i.raw.events.iter().find_map(|e| match e {
                Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        match image {
            Some(image) => {
                let [w, h] = image.size;
                let rgba: Vec<u8> = image.pixels.iter().flat_map(|c| c.to_array()).collect();
                let _ = std::fs::write(self.dir.join(format!("{name}.png")), png(w, h, &rgba));
                true
            }
            // No screenshot came: skip it.
            None => self.frames > 120,
        }
    }
}

/// Where a label was drawn last frame, and in which window.
fn find_label(label: &str) -> Option<(ViewportId, Pos2)> {
    let labels = LABELS.lock().ok()?;
    labels
        .iter()
        .find(|(l, _, _)| l == label)
        .map(|&(_, id, at)| (id, at))
}

fn button(pos: Pos2, button: PointerButton, pressed: bool, modifiers: Modifiers) -> Event {
    Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers,
    }
}

/// An RGBA PNG with stored (uncompressed) deflate blocks: no dependency.
fn png(width: usize, height: usize, rgba: &[u8]) -> Vec<u8> {
    let mut raw = Vec::with_capacity((width * 4 + 1) * height);
    for row in rgba.chunks(width * 4) {
        raw.push(0);
        raw.extend_from_slice(row);
    }
    let mut z = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = raw.chunks(65535).collect();
    for (i, block) in blocks.iter().enumerate() {
        z.push(u8::from(i + 1 == blocks.len()));
        let len = block.len() as u16;
        z.extend_from_slice(&len.to_le_bytes());
        z.extend_from_slice(&(!len).to_le_bytes());
        z.extend_from_slice(block);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in &raw {
        a = (a + u32::from(byte)) % 65521;
        b = (b + a) % 65521;
    }
    z.extend_from_slice(&((b << 16) | a).to_be_bytes());

    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&(width as u32).to_be_bytes());
    ihdr.extend_from_slice(&(height as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    for (kind, data) in [(&b"IHDR"[..], &ihdr[..]), (b"IDAT", &z), (b"IEND", &[])] {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let start = out.len();
        out.extend_from_slice(kind);
        out.extend_from_slice(data);
        let crc = crc32(&out[start..]);
        out.extend_from_slice(&crc.to_be_bytes());
    }
    out
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}
