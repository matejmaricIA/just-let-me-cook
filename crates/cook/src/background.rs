//! The background process (SPEC.md 7.1): it holds the database, keeps the
//! tray up to date, runs idle and away detection and the heartbeat, makes
//! the daily backup, and starts the window process on demand (or forwards
//! requests to it). The OS event loop that drives it, and the tray, hotkey
//! and input calls, live in `platform`.
//!
//! Every write is one `core` transaction, followed by "changed" to the
//! window process. When the window process writes, it sends "changed" here
//! and this process re-reads the database: it holds no state of its own
//! that the database doesn't have.

use std::path::PathBuf;
use std::process::{Child, Command as Process};

use cook_core::jiff::{Timestamp, civil::Date};
use cook_core::{Calendar, Db, Settings};

use crate::{
    autostart, backup,
    idle::{self, Question, Running},
    ipc::{Command, Reply},
    palette, paths,
    platform::{self, Endpoint, SendError, Shell},
    timer, trace,
    tray::{self, MenuAction, Timer},
};

/// How long to wait for the window process to answer. A window process that
/// was just started answers only once eframe and OpenGL are up, which takes
/// 1–2 s on the first start after boot (docs/step0-results.md); one that
/// runs answers within about a second, `Busy` if its UI thread is busy.
const FORWARD_TIMEOUT_MS: u32 = 5000;
const REPLY_TIMEOUT_MS: u32 = 1500;
/// How long a window process that said it's closing (or was told to quit)
/// gets to exit: it saves typing and its window's place first, and the
/// disk can be slow. Killing it earlier would lose them.
const CLOSING_TIMEOUT_MS: u32 = 10_000;
/// How long one that has stopped answering (`Hung`, or a dead pipe) gets
/// before it's killed.
const STUCK_TIMEOUT_MS: u32 = 3000;
/// A failed backup is tried again after this long, not on every wake.
const BACKUP_RETRY_SECS: i64 = 3600;
/// `app_state` key: the hotkey text when `RegisterHotKey` failed, else empty.
/// For the first-launch message and the settings (steps 3 and 7): the
/// window process hears "changed" when it changes.
pub const HOTKEY_UNAVAILABLE: &str = "hotkey_unavailable";

/// What the platform's event loop hands over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// From the pipe, or from the command line that started this process.
    Command(Command),
    Hotkey,
    TrayClick,
    TrayMenu,
    /// The mouse is over the tray icon: bring the tooltip's clock up to date.
    TrayHover,
    /// The first keyboard or mouse input while waiting for the user's return.
    Input,
    /// The PC resumed from sleep or hibernation.
    Resumed,
    /// The time [`Background::next_wake`] asked for has come.
    Wake,
    /// The window process exited.
    UiExited,
    Quit,
}

/// Where idle and away detection stands (see `crate::idle`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// No timer runs, or detection is off.
    Off,
    Watching,
    /// The question is saved; waiting for the first input.
    Away,
    /// The popup waits for an answer.
    Asking,
}

pub struct Background {
    db: Db,
    dir: PathBuf,
    exe: PathBuf,
    /// The window process, while it runs. At most one exists at a time.
    ui: Option<Child>,
    settings: Settings,
    timer: Option<Timer>,
    question: Option<Question>,
    /// When the last check while Watching ran, and the seconds since the
    /// last input it saw.
    last_check: Timestamp,
    idle_secs: i64,
    last_heartbeat: Option<Timestamp>,
    /// The PC resumed from sleep since the last check.
    woke: bool,
    /// Away time found at startup while an older question still waited
    /// (from, back). Asked once that one is answered.
    deferred_away: Option<(Timestamp, Timestamp)>,
    backed_up: Option<Date>,
    backup_retry_at: Option<Timestamp>,
    /// The hotkey text in effect, registered or not.
    hotkey: Option<String>,
    /// `cook --demo` (SPEC.md 4.14): no hotkey, no backups, no start with
    /// Windows, and "demo" in the tray.
    demo: bool,
    /// Start with Windows: the `Run` value's name for this instance, and
    /// the command that starts this exe in the tray.
    autostart: (String, String),
}

impl Background {
    /// Opens (or creates) the data folder and the database.
    pub fn new(dir: PathBuf) -> Result<Self, String> {
        let file = paths::db_file(&dir);
        std::fs::create_dir_all(paths::backups(&dir))
            .map_err(|e| format!("Can't create the data folder {}:\n{e}", dir.display()))?;
        let db = Db::open(&file)
            .map_err(|e| format!("Can't open the data file {}:\n{e}", file.display()))?;
        let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("cook.exe"));
        let now = db.now();
        let autostart = (
            autostart::value_name(&paths::instance_tag()),
            autostart::command(&exe),
        );
        Ok(Self {
            settings: db.settings().unwrap_or_default(),
            db,
            dir,
            exe,
            ui: None,
            timer: None,
            question: None,
            last_check: now,
            idle_secs: 0,
            last_heartbeat: None,
            woke: false,
            deferred_away: None,
            backed_up: None,
            backup_retry_at: None,
            hotkey: None,
            demo: paths::is_demo(),
            autostart,
        })
    }

    /// Right after the tray icon exists: reads the database, finds away time
    /// from before this start, runs `first` (the command line's request) and
    /// asks about the away time.
    pub fn start(&mut self, shell: &mut Shell, first: Option<Command>) {
        self.read();
        self.sync_autostart(shell);
        let now = self.db.now();
        let last_seen = self.db.last_seen().ok().flatten();
        let away = self
            .running()
            .and_then(|r| idle::at_startup(r, last_seen, now, self.threshold()));
        match &mut self.question {
            // The user went idle, and Cook stopped before they came back:
            // this start is their return.
            Some(q) if q.back.is_none() => {
                q.back = Some(now);
                let _ = q.save(&mut self.db);
            }
            Some(_) => self.deferred_away = away.map(|q| (q.from, now)),
            None => {
                if let Some(q) = away {
                    let _ = q.save(&mut self.db);
                    self.question = Some(q);
                }
            }
        }
        self.idle_secs = platform::idle_secs();
        self.last_check = now;
        self.heartbeat(now);
        self.sync(shell);
        self.maybe_backup(now, shell);
        match first {
            Some(Command::Main) => self.open_main(),
            Some(Command::Switcher) => self.open_switcher(false),
            Some(command) => {
                self.handle(Event::Command(command), shell);
                self.ask();
            }
            None => self.ask(),
        }
    }

    /// Handles one event. `false` means quit.
    pub fn handle(&mut self, event: Event, shell: &mut Shell) -> bool {
        match event {
            Event::Command(Command::Main) | Event::TrayClick => {
                self.user_back(shell);
                self.open_main();
            }
            Event::Command(Command::Switcher) | Event::Hotkey => {
                let asked = self.user_back(shell);
                self.open_switcher(asked);
            }
            Event::Command(Command::Toggle) => {
                self.user_back(shell);
                self.toggle(shell);
            }
            Event::Command(Command::Idle) => self.ask(),
            Event::Command(Command::Changed) => self.refresh(shell),
            Event::Command(Command::Quit) | Event::Quit => {
                self.quit();
                return false;
            }
            Event::TrayMenu => {
                self.user_back(shell);
                return self.tray_menu(shell);
            }
            Event::TrayHover => self.update_tray(shell),
            Event::Input => {
                self.user_back(shell);
            }
            Event::Resumed => {
                self.woke = true;
                self.check(shell);
            }
            Event::Wake => self.check(shell),
            Event::UiExited => self.ui_exited(),
        }
        true
    }

    /// When the event loop should wake this process without an event, if
    /// at all. Never while no timer runs (SPEC.md 6).
    pub fn next_wake(&self) -> Option<Timestamp> {
        let threshold = self.threshold();
        match self.mode() {
            Mode::Watching => Some(idle::next_check(
                self.last_check,
                self.idle_secs,
                threshold,
                self.last_heartbeat,
            )),
            // The heartbeat goes on while the popup waits, so "Cook wasn't
            // running" still starts at the right time if Cook stops now.
            Mode::Asking if self.timer.is_some() && threshold > 0 => {
                let next = self
                    .last_heartbeat
                    .map_or(0, |t| t.as_second() + idle::HEARTBEAT_SECS);
                Timestamp::from_second(next.max(self.db.now().as_second() + idle::MIN_CHECK_SECS))
                    .ok()
            }
            _ => None,
        }
    }

    pub fn ui_process(&self) -> Option<&Child> {
        self.ui.as_ref()
    }

    /// The tray's content right now, for adding the icon again after
    /// Explorer restarts.
    pub fn tray_state(&self) -> (String, [u8; 3]) {
        (self.tooltip(), self.icon_color())
    }

    // ---- reading the database ------------------------------------------------

    /// Reads settings, the running timer and the question.
    fn read(&mut self) {
        if let Ok(settings) = self.db.settings() {
            self.settings = settings;
        }
        self.timer = self.load_timer();
        self.question = Question::load(&self.db).ok().flatten();
    }

    fn load_timer(&self) -> Option<Timer> {
        let entry = self.db.running().ok()??;
        let project = self.db.project(entry.project_id).ok()?;
        Some(Timer {
            entry: entry.id,
            project_id: project.id,
            start: entry.start,
            project: project.name,
            task: entry.task_title,
            color: project.color,
        })
    }

    /// After a write by either process: re-reads everything and brings the
    /// tray, the hotkey and idle detection in line.
    fn refresh(&mut self, shell: &mut Shell) {
        trace::mark("bg_refresh");
        let before = self.timer.as_ref().map(|t| t.entry);
        let had_question = self.question.is_some();
        let settings_before = self.settings.clone();
        self.read();
        self.settings_changed(&settings_before, shell);
        let now = self.db.now();
        let running = self.timer.as_ref().map(|t| t.entry);
        if running != before {
            // A new timer (or none): watch it from now, with a fresh heartbeat.
            self.idle_secs = platform::idle_secs();
            self.last_check = now;
            self.last_heartbeat = None;
            self.heartbeat(now);
        }
        // The timer stopped or switched while the user was away: someone is
        // back, so the question can be answered now.
        let mut ask = false;
        if let Some(q) = &mut self.question
            && q.back.is_none()
            && running != Some(q.entry)
        {
            q.back = Some(now);
            let _ = q.save(&mut self.db);
            ask = true;
        }
        if had_question && self.question.is_none() {
            self.after_answer(now);
        }
        self.sync(shell);
        if ask {
            self.ask();
        }
        self.maybe_backup(now, shell);
    }

    /// After a settings change (SPEC.md 4.9): start with Windows follows at
    /// once; the hotkey and the idle threshold follow in `sync` and
    /// `next_wake`. The trace marks are for checking that by hand.
    fn settings_changed(&mut self, before: &Settings, shell: &mut Shell) {
        let now = &self.settings;
        if now.idle_minutes != before.idle_minutes {
            trace::mark(&format!("bg_settings_idle_{}", now.idle_minutes));
        }
        if now.start_with_os != before.start_with_os {
            trace::mark(&format!("bg_settings_autostart_{}", now.start_with_os));
            self.sync_autostart(shell);
        }
    }

    /// Makes the `Run` value match the setting (step 7, Decision 6): written
    /// with this exe's path, or removed if it points at this exe. Never in
    /// demo mode.
    fn sync_autostart(&mut self, shell: &mut Shell) {
        if self.demo {
            return;
        }
        let (name, ours) = &self.autostart;
        let current = platform::run_value(name);
        let result = match autostart::fix(self.settings.start_with_os, current.as_deref(), ours) {
            autostart::Fix::Write => {
                platform::set_run_value(name, ours).map(|()| "bg_autostart_written")
            }
            autostart::Fix::Remove => {
                platform::delete_run_value(name).map(|()| "bg_autostart_removed")
            }
            autostart::Fix::Keep => Ok("bg_autostart_kept"),
        };
        match result {
            Ok(mark) => trace::mark(mark),
            Err(e) => shell.balloon(&e),
        }
    }

    /// The popup was answered. Away time found at startup behind it is
    /// asked about next, on whatever timer runs now.
    fn after_answer(&mut self, now: Timestamp) {
        self.idle_secs = platform::idle_secs();
        self.last_check = now;
        let (Some((from, back)), Some(running)) = (self.deferred_away.take(), self.running())
        else {
            return;
        };
        if let Some(q) = idle::at_startup(running, Some(from), back, self.threshold()) {
            let _ = q.save(&mut self.db);
            self.question = Some(q);
            self.ask();
        }
    }

    // ---- idle and away (SPEC.md 4.3) -------------------------------------------

    fn threshold(&self) -> i64 {
        i64::from(self.settings.idle_minutes) * 60
    }

    fn running(&self) -> Option<Running> {
        self.timer.as_ref().map(|t| Running {
            entry: t.entry,
            start: t.start,
        })
    }

    fn mode(&self) -> Mode {
        match &self.question {
            Some(q) if q.back.is_none() => Mode::Away,
            Some(_) => Mode::Asking,
            None if self.timer.is_some() && self.threshold() > 0 => Mode::Watching,
            None => Mode::Off,
        }
    }

    /// A timer wake, or a wake from sleep.
    fn check(&mut self, shell: &mut Shell) {
        trace::mark("bg_check");
        let now = self.db.now();
        let woke = std::mem::take(&mut self.woke);
        match self.mode() {
            Mode::Watching => {
                let idle_secs = platform::idle_secs();
                let found = self
                    .running()
                    .and_then(|r| idle::check(r, now, idle_secs, self.threshold(), woke));
                if let Some(q) = found {
                    trace::mark("bg_idle");
                    let _ = q.save(&mut self.db);
                    self.question = Some(q);
                    self.sync(shell);
                    self.notify_ui();
                } else {
                    self.idle_secs = idle_secs;
                    self.last_check = now;
                    self.heartbeat(now);
                }
            }
            Mode::Asking if self.timer.is_some() && self.threshold() > 0 => self.heartbeat(now),
            _ => {}
        }
        self.maybe_backup(now, shell);
    }

    /// Input, or an action only a person takes: if the user was away, they
    /// are back now, and the popup can ask. `true` if it asked.
    fn user_back(&mut self, shell: &mut Shell) -> bool {
        let Some(q) = &mut self.question else {
            return false;
        };
        if q.back.is_some() {
            return false;
        }
        trace::mark("bg_back");
        q.back = Some(self.db.now());
        let _ = q.save(&mut self.db);
        self.last_heartbeat = None;
        self.heartbeat(self.db.now());
        self.sync(shell);
        self.notify_ui();
        self.ask();
        true
    }

    /// Saves the "last seen" time once a minute while a timer runs.
    fn heartbeat(&mut self, now: Timestamp) {
        if self.timer.is_none() || self.threshold() == 0 || self.mode() == Mode::Away {
            return;
        }
        if idle::heartbeat_due(now, self.last_heartbeat) && self.db.set_last_seen(now).is_ok() {
            trace::mark("bg_heartbeat");
            self.last_heartbeat = Some(now);
        }
    }

    /// Asks the window process to show the popup, if a question can be
    /// answered.
    fn ask(&mut self) {
        if self.question.as_ref().is_some_and(Question::answerable) {
            self.open(Command::Idle);
        }
    }

    /// Brings the tray, the hotkey and input listening in line with what
    /// was read.
    fn sync(&mut self, shell: &mut Shell) {
        shell.listen_for_input(self.mode() == Mode::Away);
        self.update_hotkey(shell);
        self.update_tray(shell);
    }

    // ---- the timer --------------------------------------------------------------

    /// `cook toggle`: stops the running timer, or resumes the last entry
    /// with its project, task and note.
    fn toggle(&mut self, shell: &mut Shell) {
        let result = match self.db.running() {
            Ok(Some(_)) => self.db.stop().map(drop),
            Ok(None) => timer::resume(&mut self.db).map(drop),
            Err(e) => Err(e),
        };
        self.wrote(result, shell);
    }

    /// After a write from this process: reports a refusal, re-reads, and
    /// tells the window process.
    fn wrote(&mut self, result: cook_core::Result<()>, shell: &mut Shell) {
        if let Err(e) = result {
            shell.balloon(&e.to_string());
        }
        self.refresh(shell);
        self.notify_ui();
    }

    // ---- the tray (SPEC.md 4.1) ---------------------------------------------------

    fn idle_label(&self) -> Option<String> {
        let (q, t) = (self.question.as_ref()?, self.timer.as_ref()?);
        (q.entry == t.entry)
            .then(|| idle::idle_since(q.from, self.db.time_zone(), self.settings.clock_24h))
    }

    fn tooltip(&self) -> String {
        let tip = tray::tooltip(
            self.timer.as_ref(),
            self.db.now(),
            self.idle_label().as_deref(),
        );
        if self.demo {
            format!("Demo · {tip}")
        } else {
            tip
        }
    }

    fn icon_color(&self) -> [u8; 3] {
        self.timer
            .as_ref()
            .map_or(palette::NO_TIMER, |t| palette::color(t.color))
    }

    fn update_tray(&mut self, shell: &mut Shell) {
        shell.set_tray(&self.tooltip(), self.icon_color());
    }

    /// Shows the right-click menu and runs the choice. `false` means quit.
    fn tray_menu(&mut self, shell: &mut Shell) -> bool {
        let line = self
            .timer
            .as_ref()
            .map(|t| tray::timer_line(t, self.db.now(), self.idle_label().as_deref()));
        let projects = self.db.projects().unwrap_or_default();
        let running = self.timer.as_ref().map(|t| t.project_id);
        let items = tray::menu(line, &tray::recent_projects(projects, running), self.demo);
        match shell.show_menu(&items) {
            Some(MenuAction::Stop) => {
                let result = self.db.stop().map(drop);
                self.wrote(result, shell);
            }
            Some(MenuAction::Start(project)) => {
                let result = self.db.start(project, None, "").map(drop);
                self.wrote(result, shell);
            }
            Some(MenuAction::Open) => self.open_main(),
            Some(MenuAction::Quit) => {
                self.quit();
                return false;
            }
            None => {}
        }
        true
    }

    /// Registers the hotkey from the settings (`COOK_HOTKEY` overrides it
    /// for testing), and says so when another program owns it: in the
    /// window's Settings and first-launch message if a window is open
    /// (which hears "changed"), else in a balloon (Decision 14). Demo mode
    /// has no hotkey, so it can't take a real instance's (Decision 8).
    fn update_hotkey(&mut self, shell: &mut Shell) {
        if self.demo {
            return;
        }
        let wanted = std::env::var("COOK_HOTKEY")
            .ok()
            .filter(|h| !h.is_empty())
            .unwrap_or_else(|| self.settings.hotkey.clone());
        if self.hotkey.as_deref() == Some(wanted.as_str()) {
            return;
        }
        let unavailable = match shell.register_hotkey(&wanted) {
            Ok(()) => {
                trace::mark("bg_hotkey_registered");
                String::new()
            }
            Err(why) => {
                trace::mark("bg_hotkey_unavailable");
                if self.ui.is_none() {
                    shell.balloon(&why);
                }
                wanted.clone()
            }
        };
        self.hotkey = Some(wanted);
        if self
            .db
            .state(HOTKEY_UNAVAILABLE)
            .ok()
            .flatten()
            .unwrap_or_default()
            != unavailable
            && self.db.set_state(HOTKEY_UNAVAILABLE, &unavailable).is_ok()
        {
            self.notify_ui();
        }
    }

    // ---- backups (SPEC.md 4.10) -------------------------------------------------

    fn maybe_backup(&mut self, now: Timestamp, shell: &mut Shell) {
        // The demo's data is made up and deleted on quit.
        if self.demo || self.backup_retry_at.is_some_and(|t| now < t) {
            return;
        }
        let cal = Calendar::new(
            self.db.time_zone().clone(),
            self.settings.day_start_minutes,
            self.settings.week_start,
        );
        let today = cal.today(now);
        if self.backed_up == Some(today) {
            return;
        }
        if !backup::due(&self.db, today).unwrap_or(false) {
            self.backed_up = Some(today);
            return;
        }
        trace::mark("bg_backup_start");
        match backup::run(&mut self.db, &paths::backups(&self.dir), today) {
            Ok(()) => {
                trace::mark("bg_backup_done");
                self.backed_up = Some(today);
                self.backup_retry_at = None;
            }
            Err(e) => {
                trace::mark("bg_backup_failed");
                if self.backup_retry_at.is_none() {
                    shell.balloon(&format!("Today's backup failed: {e}"));
                }
                self.backup_retry_at =
                    Timestamp::from_second(now.as_second() + BACKUP_RETRY_SECS).ok();
            }
        }
    }

    // ---- the window process --------------------------------------------------------

    /// The hotkey or `cook switch`. A waiting question comes first (SPEC.md
    /// 4.3): the popup shows if it isn't up yet (`asked` says it was just
    /// asked for), and the window process then gives it the keyboard
    /// instead of opening the switcher.
    fn open_switcher(&mut self, asked: bool) {
        if !asked {
            self.ask();
        }
        self.open(Command::Switcher);
    }

    /// The main window, and the popup over it if a question waits.
    fn open_main(&mut self) {
        self.open(Command::Main);
        self.ask();
    }

    /// Shows the main window, the switcher or the idle popup.
    fn open(&mut self, command: Command) {
        if let Some(child) = self.ui.take() {
            let wait = match forward(&child, command) {
                Forwarded::Taken => {
                    trace::mark("bg_forwarded");
                    self.ui = Some(child);
                    return;
                }
                // Let it finish, then start a fresh one.
                Forwarded::Closing => CLOSING_TIMEOUT_MS,
                Forwarded::Stuck => {
                    trace::mark("bg_ui_stuck");
                    STUCK_TIMEOUT_MS
                }
            };
            end(child, wait);
        }
        self.spawn(command);
    }

    /// Tells the window process, if one runs, to re-read the database.
    fn notify_ui(&mut self) {
        if self.ui.is_some() {
            let _ = platform::send(Endpoint::Window, Command::Changed, REPLY_TIMEOUT_MS);
        }
    }

    fn ui_exited(&mut self) {
        if let Some(mut child) = self.ui.take() {
            let _ = child.wait();
        }
    }

    fn quit(&mut self) {
        trace::mark("bg_quit");
        // "Cook wasn't running from..." starts now (SPEC.md 4.3).
        if self.timer.is_some() && self.threshold() > 0 && self.mode() != Mode::Away {
            let _ = self.db.set_last_seen(self.db.now());
        }
        if let Some(child) = self.ui.take() {
            // Done or Busy, it closes once its UI thread gets to it.
            let wait = match platform::send(Endpoint::Window, Command::Quit, REPLY_TIMEOUT_MS) {
                Ok(Reply::Hung) => STUCK_TIMEOUT_MS,
                _ => CLOSING_TIMEOUT_MS,
            };
            end(child, wait);
        }
    }

    fn spawn(&mut self, command: Command) {
        // The background process may set the foreground window right now
        // (it just received the hotkey or the click); pass that on, so the new
        // window comes up focused.
        platform::allow_foreground(None);
        let role = match command {
            Command::Switcher => "switcher",
            Command::Idle => "idle",
            _ => "main",
        };
        match Process::new(&self.exe).args(["--ui", role]).spawn() {
            Ok(child) => {
                trace::mark("bg_spawned");
                self.ui = Some(child);
            }
            Err(_) => trace::mark("bg_spawn_failed"),
        }
    }
}

/// What became of a command handed to the running window process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Forwarded {
    /// It took it: done, or waiting its turn while the UI thread is busy (a
    /// window process that then can't do it hands it back).
    Taken,
    /// It's closing, or can't become that window: a new window process is
    /// needed once this one has exited.
    Closing,
    /// It has stopped answering (its UI thread hung, or its pipe is dead):
    /// it gets a moment to exit, then it's killed.
    Stuck,
}

/// What a reply from the window process means (`ipc::Relay` explains
/// `Busy` and `Hung`). A failed send means the pipe thread itself didn't
/// answer in [`FORWARD_TIMEOUT_MS`], when it always answers within about a
/// second.
fn forwarded(reply: Result<Reply, SendError>) -> Forwarded {
    match reply {
        Ok(Reply::Done | Reply::Busy) => Forwarded::Taken,
        Ok(Reply::Respawn) => Forwarded::Closing,
        Ok(Reply::Hung) | Err(SendError::Failed) => Forwarded::Stuck,
        // It exited between the send and now.
        Err(SendError::NotRunning) => Forwarded::Closing,
    }
}

/// Hands `command` to the running window process.
fn forward(child: &Child, command: Command) -> Forwarded {
    platform::allow_foreground(Some(child.id()));
    // A window process that was just started may not have opened its pipe
    // yet; one that is exiting has already closed it. Tell them apart by
    // checking whether the process is still alive.
    for _ in 0..40 {
        match platform::send(Endpoint::Window, command, FORWARD_TIMEOUT_MS) {
            Err(SendError::NotRunning) => {
                if platform::wait_for_exit(child, 50) {
                    return Forwarded::Closing;
                }
            }
            reply => {
                if let Ok(Reply::Busy) = reply {
                    trace::mark("bg_forward_busy");
                }
                return forwarded(reply);
            }
        }
    }
    // Alive for two seconds without a pipe.
    Forwarded::Stuck
}

/// Waits up to `wait_ms` for a window process to exit, and kills it if it
/// hasn't.
fn end(mut child: Child, wait_ms: u32) {
    if !platform::wait_for_exit(&child, wait_ms) {
        trace::mark("bg_ui_killed");
        let _ = child.kill();
    }
    let _ = child.wait();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_window_that_stopped_answering_is_killed() {
        // Busy is taken: a slow UI thread is never killed for it (step 7).
        assert_eq!(forwarded(Ok(Reply::Done)), Forwarded::Taken);
        assert_eq!(forwarded(Ok(Reply::Busy)), Forwarded::Taken);
        // Closing: waited for, up to ten seconds.
        assert_eq!(forwarded(Ok(Reply::Respawn)), Forwarded::Closing);
        assert_eq!(forwarded(Err(SendError::NotRunning)), Forwarded::Closing);
        // Stopped answering: a short wait, then killed.
        assert_eq!(forwarded(Ok(Reply::Hung)), Forwarded::Stuck);
        assert_eq!(forwarded(Err(SendError::Failed)), Forwarded::Stuck);
    }
}
