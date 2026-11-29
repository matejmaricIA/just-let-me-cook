//! The window process (SPEC.md 7.1): egui on the glow (OpenGL) backend. It
//! shows the main window, the quick switcher or the idle popup, and it exits
//! when its last window closes, which hands all of its memory back to the OS.
//!
//! Step 3 built the main window on real data, step 4 its Week view, entry
//! editing and undo, and step 5 the switcher and the idle popup. Those two
//! open on their own (the process's only window, with a database connection
//! of their own) or over the main window (a second window, writing through
//! the main window's connection, which then re-reads). Either way each
//! write is followed by one "changed" to the background process. Step 7
//! added Settings to the main window, and the windows' icon; step 6 the
//! Stats screen.

mod data;
mod day_view;
mod entry_popup;
mod history;
mod idle_popup;
mod main_window;
mod markdown;
mod notifier;
mod project_page;
mod repaint;
mod search;
mod settings;
mod sidebar;
mod stats;
mod stats_view;
mod style;
mod switcher;
mod timeparse;
mod week;
mod week_view;
mod widgets;

#[cfg(test)]
mod perf_tests;
#[cfg(any(debug_assertions, feature = "tour"))]
mod tour;

use std::sync::{Arc, mpsc};
use std::time::Instant;

use cook_core::jiff::Timestamp;
use cook_core::{Db, EntryId, IdleChoice, Theme};
use eframe::egui::{self, Pos2, Vec2, ViewportCommand, ViewportId};

use crate::{
    icon,
    ipc::{Closing, Command, Relay, Reply, Request},
    paths,
    platform::{self, Endpoint, PipeServer},
    trace,
};
use idle_popup::IdlePopup;
use main_window::MainWindow;
use notifier::Notifier;
use switcher::{Outcome, Ran, Run, Switcher};

/// What the window process was started for. Its first window keeps this role
/// until the process exits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Main,
    Switcher,
    /// The idle popup on its own (SPEC.md 4.3).
    Idle,
}

impl Role {
    pub fn parse(arg: &str) -> Option<Self> {
        match arg {
            "main" => Some(Role::Main),
            "switcher" => Some(Role::Switcher),
            "idle" => Some(Role::Idle),
            _ => None,
        }
    }

    fn command(self) -> Command {
        match self {
            Role::Main => Command::Main,
            Role::Switcher => Command::Switcher,
            Role::Idle => Command::Idle,
        }
    }
}

/// The windows' title: with "(demo)" in demo mode (SPEC.md 4.14).
pub fn title() -> &'static str {
    if paths::is_demo() {
        "Just Let Me Cook! (demo)"
    } else {
        "Just Let Me Cook!"
    }
}

/// glow (OpenGL) per SPEC.md 7.5. The `wgpu` cargo feature exists only to
/// compare the two backends in step 0.
#[cfg(not(feature = "wgpu"))]
const RENDERER: eframe::Renderer = eframe::Renderer::Glow;
#[cfg(feature = "wgpu")]
const RENDERER: eframe::Renderer = eframe::Renderer::Wgpu;

/// What the switcher on its own reads while the window starts.
type Loaded = (Result<Db, String>, Result<switcher::Data, String>);

pub fn run(role: Role) -> i32 {
    trace::mark("ui_start");
    let Some(server) = PipeServer::first_instance(Endpoint::Window) else {
        // A window process exists already, and there's at most one.
        let _ = platform::send(Endpoint::Window, role.command(), 1500);
        return 0;
    };

    // The switcher on its own reads its data on a thread while eframe and
    // OpenGL start (125–160 ms), so the hotkey latency doesn't grow
    // (Decision 4). The first frame waits for it if it isn't done.
    let loading = (role == Role::Switcher)
        .then(|| {
            std::thread::Builder::new()
                .name("load".into())
                .spawn(|| -> Loaded {
                    let db = open_db();
                    let data = db
                        .as_ref()
                        .map_err(Clone::clone)
                        .and_then(switcher::Data::read);
                    trace::mark("ui_switcher_data");
                    (db, data)
                })
                .ok()
        })
        .flatten();

    // The main window and the popup on its own open the database first: it
    // says where the window was, which theme to use, and whether there's a
    // question to answer. On its own, the popup is only worth a window if
    // there is one.
    let db = (role != Role::Switcher).then(open_db);
    let idle = match (role, &db) {
        (Role::Idle, Some(Ok(db))) => IdlePopup::load(db),
        _ => None,
    };
    if role == Role::Idle && idle.is_none() {
        return 0;
    }
    let ok_db = db.as_ref().and_then(|db| db.as_ref().ok());
    let placement = ok_db
        .filter(|_| role == Role::Main)
        .and_then(main_window::placement);
    let theme = ok_db.and_then(|db| db.settings().ok()).map(|s| s.theme);

    let (inbox_sender, inbox) = mpsc::channel();
    let closing = Closing::default();
    let relay = Relay::new(inbox_sender, closing.clone());
    let mut options = eframe::NativeOptions {
        renderer: RENDERER,
        viewport: match role {
            Role::Main => main_window::viewport(placement),
            Role::Switcher => switcher::viewport(),
            Role::Idle => idle_popup::viewport(),
        },
        centered: role != Role::Switcher && placement.is_none(),
        ..Default::default()
    };
    // Step 0 lever experiment: COOK_VSYNC=0 turns vsync off (glow only).
    if std::env::var_os("COOK_VSYNC").is_some_and(|v| v == "0") {
        options.glow_options.vsync = false;
    }
    let result = eframe::run_native(
        "Just Let Me Cook!",
        options,
        Box::new(move |cc| {
            // The window and the OpenGL context exist now.
            trace::mark("ui_gl_ready");
            let loaded = loading.map(|thread| {
                thread.join().unwrap_or_else(|_| {
                    (Err("Reading the data failed.".into()), Err(String::new()))
                })
            });
            if loaded.is_some() {
                trace::mark("ui_switcher_data_joined");
            }
            let theme = theme
                .or_else(|| {
                    let data = loaded.as_ref()?.1.as_ref().ok()?;
                    Some(data.snap.settings.theme)
                })
                .unwrap_or(Theme::Dark);
            if let Err(e) = style::install(&cc.egui_ctx, theme) {
                platform::error_box(&e);
                return Err(e.into());
            }
            let ctx = cc.egui_ctx.clone();
            platform::serve_window_requests(server, relay, move || ctx.request_repaint());

            let (main_db, own_db, data) = match (role, loaded) {
                (Role::Main, _) => (db, None, None),
                (Role::Idle, _) => (None, db, None),
                (Role::Switcher, Some((db, data))) => (None, Some(db), Some(data)),
                // The thread didn't start: read it here.
                (Role::Switcher, None) => {
                    let db = open_db();
                    let data = db
                        .as_ref()
                        .map_err(Clone::clone)
                        .and_then(switcher::Data::read);
                    (None, Some(db), Some(data))
                }
            };
            let main = main_db.map(MainWindow::open);
            let mut app = App::new(role, inbox, closing, main, own_db, idle);
            if let (Some(switcher), Some(data)) = (&mut app.switcher, data) {
                switcher.set_data(data);
            }
            if role == Role::Main {
                // A question waits: the popup shows over the main window,
                // and the main window was opened on purpose, so it may take
                // the keyboard.
                app.show_idle(&cc.egui_ctx, true);
            }
            #[cfg(any(debug_assertions, feature = "tour"))]
            {
                app.tour = tour::Tour::from_env(&cc.egui_ctx, app.tour_windows());
            }
            Ok(Box::new(app))
        }),
    );
    trace::mark("ui_exit");
    match result {
        Ok(()) => 0,
        Err(_) => {
            trace::mark("ui_failed");
            1
        }
    }
}

/// The database in the data folder (`paths::data_dir`), which the
/// background process created.
fn open_db() -> Result<Db, String> {
    let dir = paths::data_dir()
        .ok_or("Windows doesn't say where the AppData folder is (APPDATA isn't set).")?;
    let file = paths::db_file(&dir);
    #[allow(unused_mut)]
    let mut db = Db::open(&file)
        .map_err(|e| format!("Can't open the data file {}:\n{e}", file.display()))?;
    // The tour can freeze the clock, so its clicks land on known times.
    #[cfg(any(debug_assertions, feature = "tour"))]
    tour::freeze_clock(&mut db);
    Ok(db)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Startup {
    FirstFrame,
    WaitingForPresent,
    Done,
}

/// The connection of the switcher or the popup on its own, and the
/// "changed" messages it owes the background process.
struct Own {
    db: Result<Db, String>,
    notifier: Notifier,
}

/// What's left to do once the window on its own is hidden.
enum Leave {
    Close,
    Run(Run),
    Answer(IdleChoice),
}

struct App {
    root: Role,
    inbox: mpsc::Receiver<Request>,
    /// Set once the root window is closing; requests then get `Respawn`,
    /// from the pipe thread itself (`ipc::Relay`).
    closing: Closing,
    startup: Startup,
    main: Option<MainWindow>,
    own: Option<Own>,
    /// The switcher, either as the root window or as a second window over
    /// the main window (`Ctrl+K` or the hotkey while the main window is open).
    switcher: Option<Switcher>,
    /// The idle popup, either as the root window or as a second window over
    /// the main window.
    idle: Option<IdlePopup>,
    /// On its own, the window hides first, and the next frame writes,
    /// tells the background process and exits, so it doesn't linger on
    /// screen while the disk works (12–45 ms on this PC's HDD).
    leaving: Option<Leave>,
    /// The idle popup's icon over the main window, drawn once.
    popup_icon: Option<Arc<egui::IconData>>,
    #[cfg(any(debug_assertions, feature = "tour"))]
    tour: Option<tour::Tour>,
}

impl App {
    fn new(
        root: Role,
        inbox: mpsc::Receiver<Request>,
        closing: Closing,
        main: Option<MainWindow>,
        own_db: Option<Result<Db, String>>,
        idle: Option<IdlePopup>,
    ) -> Self {
        Self {
            root,
            inbox,
            closing,
            startup: Startup::FirstFrame,
            main,
            own: own_db.map(|db| Own {
                db,
                notifier: Notifier::default(),
            }),
            switcher: (root == Role::Switcher).then(new_switcher),
            idle,
            leaving: None,
            popup_icon: None,
            #[cfg(any(debug_assertions, feature = "tour"))]
            tour: None,
        }
    }

    // ---- data -------------------------------------------------------------------

    fn db(&self) -> Option<&Db> {
        match (&self.main, &self.own) {
            (Some(main), _) => main.db(),
            (None, Some(own)) => own.db.as_ref().ok(),
            (None, None) => None,
        }
    }

    fn now(&self) -> Timestamp {
        self.db().map_or_else(Timestamp::now, Db::now)
    }

    /// A write from the switcher or the popup: through the main window's
    /// connection (which flushes its typing first and re-reads after), or
    /// the window's own. `f` returns its result and whether it wrote; a
    /// write is followed by "changed" to the background process.
    fn write<T>(&mut self, f: impl FnOnce(&mut Db) -> (T, bool)) -> Option<T> {
        if let Some(main) = &mut self.main {
            let (result, wrote) = f(main.begin_write()?);
            if wrote {
                main.wrote();
            }
            return Some(result);
        }
        let own = self.own.as_mut()?;
        let (result, wrote) = f(own.db.as_mut().ok()?);
        if wrote {
            own.notifier.changed();
        }
        Some(result)
    }

    fn save_note(&mut self, note: Option<(EntryId, String)>) {
        let Some((id, text)) = note else { return };
        self.write(|db| ((), db.set_note(id, &text).is_ok()));
    }

    /// Re-reads what the switcher and the popup show.
    fn reload_overlays(&mut self) {
        let data = self.db().map(switcher::Data::read);
        if let (Some(switcher), Some(data)) = (&mut self.switcher, data) {
            let unsaved = switcher.set_data(data);
            self.save_note(unsaved);
        }
        let idle = self.idle.take();
        self.idle = match (idle, self.db()) {
            (Some(popup), Some(db)) => popup.reload(db),
            (popup, _) => popup,
        };
    }

    /// Runs a switcher row. The note typed so far goes to the entry it was
    /// typed on, first.
    fn run_switcher(&mut self, run: &Run) -> Ran {
        let note = self.switcher.as_mut().and_then(Switcher::flush_note);
        self.save_note(note);
        let ran = self
            .write(|db| {
                let ran = switcher::apply(db, run);
                let wrote = ran.wrote;
                (ran, wrote)
            })
            .unwrap_or_else(|| Ran {
                wrote: false,
                message: Some("Can't open the data.".into()),
            });
        trace::mark("ui_switcher_ran");
        self.reload_overlays();
        ran
    }

    fn answer_idle(&mut self, choice: IdleChoice) -> Result<(), String> {
        let Some(question) = self.idle.as_ref().map(|p| p.question.clone()) else {
            return Ok(());
        };
        let result = self
            .write(|db| {
                let result = idle_popup::answer(db, &question, choice).map_err(|e| e.to_string());
                (result, true)
            })
            .unwrap_or_else(|| Err("Can't open the data.".into()));
        trace::mark("ui_idle_answered");
        self.reload_overlays();
        result
    }

    // ---- requests from the background process -----------------------------------

    /// Opens the switcher as a second window over the main window, or
    /// brings it back if it's open.
    fn open_switcher(&mut self, ctx: &egui::Context) {
        if let Some(switcher) = &mut self.switcher {
            switcher.reset();
            ctx.send_viewport_cmd_to(switcher_id(), ViewportCommand::Focus);
            return;
        }
        trace::mark("ui_switcher_requested");
        let mut switcher = new_switcher();
        if let Some(data) = self.db().map(switcher::Data::read) {
            switcher.set_data(data);
        }
        self.switcher = Some(switcher);
        ctx.request_repaint();
    }

    /// Shows the idle popup over the main window, if a question waits;
    /// `focus` gives it the keyboard.
    fn show_idle(&mut self, ctx: &egui::Context, focus: bool) {
        let idle = self.idle.take();
        self.idle = match (idle, self.db()) {
            (Some(popup), Some(db)) => popup.reload(db),
            (None, Some(db)) => IdlePopup::load(db),
            (popup, None) => popup,
        };
        if let Some(popup) = &mut self.idle {
            popup.want_focus |= focus;
        }
        ctx.request_repaint();
    }

    fn handle(&mut self, command: Command, ctx: &egui::Context, frame: &eframe::Frame) -> Reply {
        if self.closing.get() {
            return Reply::Respawn;
        }
        match (self.root, command) {
            (_, Command::Quit) => {
                self.close(ctx);
                Reply::Done
            }
            // Only the background process toggles the timer.
            (_, Command::Toggle) => Reply::Done,
            (_, Command::Changed) => {
                // The other process wrote: re-read what's on screen.
                if let Some(main) = &mut self.main {
                    main.reload();
                    trace::mark("ui_reloaded");
                }
                self.reload_overlays();
                if self.root == Role::Idle && self.idle.is_none() {
                    // Answered or gone: nothing left to show.
                    self.close(ctx);
                }
                ctx.request_repaint();
                Reply::Done
            }
            (Role::Idle, Command::Idle) => {
                // Asked again: it shows already, and doesn't take the
                // keyboard by itself (Decision 5).
                self.reload_overlays();
                if self.idle.is_none() {
                    self.close(ctx);
                }
                Reply::Done
            }
            (Role::Idle, Command::Switcher) => {
                // The hotkey while the popup waits gives it the keyboard
                // (SPEC.md 4.3: it waits for its answer first).
                self.reload_overlays();
                if self.idle.is_none() {
                    // Answered meanwhile: the switcher, in a new process.
                    self.close(ctx);
                    return Reply::Respawn;
                }
                ctx.send_viewport_cmd(ViewportCommand::Focus);
                Reply::Done
            }
            // The main window starts with the popup over it.
            (Role::Idle, Command::Main) | (Role::Switcher, Command::Idle) => {
                self.close(ctx);
                Reply::Respawn
            }
            (Role::Main, Command::Idle) => {
                self.show_idle(ctx, false);
                Reply::Done
            }
            (Role::Switcher, Command::Switcher) => {
                self.reload_overlays();
                if let Some(switcher) = &mut self.switcher {
                    switcher.reset();
                }
                place_at_top_center(frame);
                ctx.send_viewport_cmd(ViewportCommand::Focus);
                Reply::Done
            }
            // The switcher's window doesn't turn into the main window: close
            // it, and the background process starts a window process for main.
            (Role::Switcher, Command::Main) => {
                self.close(ctx);
                Reply::Respawn
            }
            (Role::Main, Command::Main) => {
                ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                ctx.send_viewport_cmd(ViewportCommand::Focus);
                self.show_idle(ctx, true);
                Reply::Done
            }
            (Role::Main, Command::Switcher) => {
                // A waiting question comes first, and the hotkey gives the
                // popup the keyboard; otherwise the switcher.
                self.show_idle(ctx, true);
                if self.idle.is_none() {
                    self.open_switcher(ctx);
                }
                Reply::Done
            }
        }
    }

    fn close(&mut self, ctx: &egui::Context) {
        self.closing.set(true);
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }

    /// The switcher or the popup on its own closes: hidden now, the rest
    /// on the next frame ([`Self::finish_leaving`]).
    fn leave(&mut self, ctx: &egui::Context, leave: Leave) {
        self.closing.set(true);
        ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        self.leaving = Some(leave);
        ctx.request_repaint();
    }

    fn finish_leaving(&mut self, ctx: &egui::Context, leave: Leave) {
        let stays = match leave {
            Leave::Close => false,
            Leave::Run(run) => match self.run_switcher(&run).message {
                Some(message) => {
                    if let Some(switcher) = &mut self.switcher {
                        switcher.ran(Some(message));
                    }
                    true
                }
                None => false,
            },
            Leave::Answer(choice) => match self.answer_idle(choice) {
                Err(e) => {
                    if let Some(popup) = &mut self.idle {
                        popup.error = Some(e);
                    }
                    self.idle.is_some()
                }
                Ok(()) => false,
            },
        };
        if stays {
            // Refused: back on screen with the reason.
            self.closing.set(false);
            ctx.send_viewport_cmd(ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(ViewportCommand::Focus);
            return;
        }
        let note = self.switcher.as_mut().and_then(Switcher::flush_note);
        self.save_note(note);
        if let Some(own) = &mut self.own {
            own.notifier.finish();
        }
        self.close(ctx);
    }

    /// Startup trace points. eframe shows the window just before it swaps
    /// the first frame's buffers, so the second frame starts once the first
    /// one has been presented.
    fn trace_startup(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        match self.startup {
            Startup::FirstFrame => {
                trace::mark("ui_first_frame_start");
                if self.root == Role::Switcher {
                    // Still hidden: move it before anyone sees it.
                    place_at_top_center(frame);
                } else if let Some(window) = frame.winit_window() {
                    // The switcher has no title bar or taskbar button.
                    platform::set_window_icons(window);
                }
                self.startup = Startup::WaitingForPresent;
                ctx.request_repaint();
            }
            Startup::WaitingForPresent if ctx.cumulative_frame_nr() > 0 => {
                trace::mark("ui_first_frame_presented");
                trace_when_composed("ui_first_frame_composed");
                // The switcher takes the keyboard; the popup doesn't
                // (Decision 5).
                if self.root == Role::Switcher && ctx.input(|i| i.viewport().focused) != Some(true)
                {
                    ctx.send_viewport_cmd(ViewportCommand::Focus);
                }
                self.startup = Startup::Done;
            }
            _ => {}
        }
    }

    // ---- the switcher and the popup ----------------------------------------------

    /// What the switcher asked for, on its own or over the main window.
    fn after_switcher(&mut self, ctx: &egui::Context, outcome: Outcome, now: Timestamp) {
        let alone = self.root == Role::Switcher;
        match outcome {
            Outcome::Stay => {}
            Outcome::Close if alone => self.leave(ctx, Leave::Close),
            Outcome::Close => self.close_switcher(),
            Outcome::Run(run) => {
                // On its own it hides first, unless the run will throw a
                // short timer away: then it stays to say so.
                let stays = self
                    .switcher
                    .as_ref()
                    .and_then(Switcher::data)
                    .is_some_and(|d| switcher::may_discard(d, &run, now));
                if alone && !stays {
                    self.leave(ctx, Leave::Run(run));
                } else {
                    let ran = self.run_switcher(&run);
                    match ran.message {
                        Some(message) => {
                            if let Some(switcher) = &mut self.switcher {
                                switcher.ran(Some(message));
                            }
                        }
                        None if alone => self.leave(ctx, Leave::Close),
                        None => self.close_switcher(),
                    }
                }
            }
        }
        if self.leaving.is_some() {
            return;
        }
        let due = self
            .switcher
            .as_mut()
            .and_then(|s| s.note_due(Instant::now()));
        self.save_note(due);
        if let Some(switcher) = &self.switcher {
            switcher.next_repaint(Instant::now()).request(ctx);
        }
    }

    /// The switcher over the main window closes; its note is saved.
    fn close_switcher(&mut self) {
        let note = self.switcher.as_mut().and_then(Switcher::flush_note);
        self.save_note(note);
        self.switcher = None;
    }

    fn show_switcher_window(&mut self, ctx: &egui::Context) {
        let now = self.now();
        let Some(switcher) = &mut self.switcher else {
            return;
        };
        let position = *switcher
            .position
            .get_or_insert_with(|| top_center_in_points(ctx));
        let first = !switcher.shown;
        let mut builder = switcher::viewport().with_position(position);
        if ctx.embed_viewports() {
            // The tour's screenshots: inside the main window.
            builder = builder.with_position([270.0, 40.0]);
        }
        let outcome =
            ctx.show_viewport_immediate(switcher_id(), builder, |ui, _| switcher.show(ui, now));
        if first {
            // Immediate viewports are painted and swapped inside the call.
            switcher.shown = true;
            trace::mark("ui_switcher_presented");
            trace_when_composed("ui_switcher_composed");
        }
        self.after_switcher(ctx, outcome, now);
    }

    fn show_idle_window(&mut self, ctx: &egui::Context) {
        let Some(popup) = &mut self.idle else {
            return;
        };
        // Centered over the main window, where it was first shown.
        let position = *popup.position.get_or_insert_with(|| {
            let size = Vec2::from(idle_popup::SIZE);
            ctx.input(|i| i.viewport().outer_rect)
                .map_or(Pos2::new(300.0, 200.0), |r| r.center() - size / 2.0)
        });
        let icon = self.popup_icon.get_or_insert_with(|| {
            let size = platform::small_icon_size();
            Arc::new(egui::IconData {
                rgba: icon::rgba(size, icon::APP),
                width: size as u32,
                height: size as u32,
            })
        });
        let mut builder = idle_popup::viewport()
            .with_position(position)
            .with_icon(icon.clone());
        if ctx.embed_viewports() {
            builder = builder.with_position([300.0, 200.0]);
        }
        let outcome = ctx.show_viewport_immediate(idle_id(), builder, |ui, _| popup.show(ui));
        match outcome {
            idle_popup::Outcome::Stay => {}
            idle_popup::Outcome::Close => self.idle = None,
            idle_popup::Outcome::Answer(choice) => {
                if let Err(e) = self.answer_idle(choice)
                    && let Some(popup) = &mut self.idle
                {
                    popup.error = Some(e);
                }
            }
        }
    }

    #[cfg(any(debug_assertions, feature = "tour"))]
    fn tour_windows(&self) -> (ViewportId, ViewportId) {
        match self.root {
            Role::Main => (switcher_id(), idle_id()),
            Role::Switcher => (ViewportId::ROOT, idle_id()),
            Role::Idle => (switcher_id(), ViewportId::ROOT),
        }
    }

    #[cfg(any(debug_assertions, feature = "tour"))]
    fn tour_go(&mut self, ctx: &egui::Context, stop: tour::Stop) {
        use cook_core::jiff::ToSpan;
        match stop {
            tour::Stop::Clock(minutes) => {
                let db = match (&mut self.main, &mut self.own) {
                    (Some(main), _) => main.db_mut(),
                    (None, Some(own)) => own.db.as_mut().ok(),
                    (None, None) => None,
                };
                if let Some(db) = db {
                    let now = db.now();
                    db.set_clock(Some(now + minutes.minutes()));
                }
                if let Some(main) = &mut self.main {
                    main.reload();
                }
                self.reload_overlays();
            }
            tour::Stop::Embed(on) => ctx.set_embed_viewports(on),
            other => {
                if let Some(main) = &mut self.main {
                    main.tour_go(other);
                }
            }
        }
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        // With COOK_TRACE: where each frame's time goes (`ui_frame` to
        // `ui_frame_ui` is our UI code; the rest is egui's tessellation and
        // the GPU driver).
        trace::mark("ui_frame");
        while let Ok(request) = self.inbox.try_recv() {
            let reply = self.handle(request.command, ctx, frame);
            if !request.answer.give(reply) {
                answered_late(request.command, reply);
            }
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // Commands still waiting: this window won't show them.
        let inbox = &self.inbox;
        self.closing.close_then(|| {
            for request in inbox.try_iter() {
                if !request.answer.give(Reply::Respawn) {
                    answered_late(request.command, Reply::Respawn);
                }
            }
        });
        // The switcher's typing first: the main window's exit sends its
        // last "changed".
        let note = self.switcher.as_mut().and_then(Switcher::flush_note);
        self.save_note(note);
        if let Some(main) = &mut self.main {
            main.exit();
        }
        if let Some(own) = &mut self.own {
            own.notifier.finish();
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        #[cfg(any(debug_assertions, feature = "tour"))]
        if let Some(tour) = &self.tour {
            tour.begin_frame();
        }
        let first_frame = self.startup == Startup::FirstFrame;
        self.trace_startup(&ctx, frame);
        self.show(ui, &ctx);
        trace::mark("ui_frame_ui");
        #[cfg(any(debug_assertions, feature = "tour"))]
        if let Some(tour) = &mut self.tour {
            let main = self.main.as_ref();
            let next = tour.next(&ctx, &|spot| main.and_then(|m| m.tour_spot(spot)));
            if let tour::Next::Go(stop) = next {
                self.tour_go(&ctx, stop);
            }
        }
        // Who asked for this frame (developer builds, with COOK_TRACE).
        #[cfg(any(debug_assertions, feature = "tour"))]
        if std::env::var_os("COOK_TRACE").is_some() {
            for cause in ctx.repaint_causes() {
                let file = cause.file.rsplit(['/', '\\']).next().unwrap_or(cause.file);
                let reason = cause.reason.replace(' ', "_");
                trace::mark(&format!("cause_{file}:{}_{reason}", cause.line));
            }
        }
        if first_frame {
            // What's left of the first frame after this: tessellation, texture
            // upload, painting and the buffer swap.
            trace::mark("ui_first_ui_end");
        }
    }
}

impl App {
    fn show(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let close_requested = ctx.input(|i| i.viewport().close_requested());
        if close_requested {
            self.closing.set(true);
        }
        if self.root != Role::Main
            && let Some(leave) = self.leaving.take()
        {
            // Hidden since the last frame.
            self.finish_leaving(ctx, leave);
            return;
        }
        match self.root {
            Role::Switcher => {
                let now = self.now();
                let Some(switcher) = &mut self.switcher else {
                    return;
                };
                let outcome = switcher.show(ui, now);
                if close_requested {
                    // Closing anyway (Alt+F4): `on_exit` saves the note.
                    return;
                }
                self.after_switcher(ctx, outcome, now);
            }
            Role::Main => {
                if let Some(main) = &mut self.main {
                    main.show(ui);
                    main.track_placement(ctx);
                    if std::mem::take(&mut main.wants_switcher) {
                        self.open_switcher(ctx);
                    }
                }
                self.show_switcher_window(ctx);
                self.show_idle_window(ctx);
            }
            Role::Idle => {
                let Some(popup) = &mut self.idle else {
                    self.close(ctx);
                    return;
                };
                match popup.show(ui) {
                    idle_popup::Outcome::Stay => {}
                    // Closing anyway: the question waits.
                    idle_popup::Outcome::Close if close_requested => {}
                    idle_popup::Outcome::Close => self.leave(ctx, Leave::Close),
                    idle_popup::Outcome::Answer(choice) => self.leave(ctx, Leave::Answer(choice)),
                }
            }
        }
    }
}

/// The UI thread got to a command after the pipe thread had answered
/// `Busy` for it, so the background process thinks this window took it. If
/// it couldn't (it's closing, or it can't become that window), the command
/// goes back to the background process, which starts a window process for it
/// once this one has exited: the user's hotkey or click isn't lost.
fn answered_late(command: Command, reply: Reply) {
    trace::mark("ui_answered_late");
    if reply == Reply::Respawn && command.needs_window() {
        trace::mark("ui_handed_back");
        let _ = platform::send(Endpoint::Background, command, 1500);
    }
}

fn new_switcher() -> Switcher {
    #[allow(unused_mut)]
    let mut switcher = Switcher::new();
    #[cfg(any(debug_assertions, feature = "tour"))]
    if std::env::var_os("COOK_TOUR_NO_FOCUS_CLOSE").is_some() {
        switcher.close_on_focus_loss = false;
    }
    switcher
}

fn idle_id() -> ViewportId {
    ViewportId::from_hash_of("idle")
}

fn switcher_id() -> ViewportId {
    ViewportId::from_hash_of("switcher")
}

/// Moves the root window to the top center of the monitor under the mouse
/// (SPEC.md 4.2), in physical pixels.
fn place_at_top_center(frame: &eframe::Frame) {
    let (Some(window), Some([left, top, right, bottom])) =
        (frame.winit_window(), platform::work_area_under_cursor())
    else {
        return;
    };
    let size = window.outer_size();
    let x = left + (right - left - size.width as i32) / 2;
    let y = top + (bottom - top) / 6;
    window.set_outer_position(winit::dpi::PhysicalPosition::new(x, y));
}

/// The same spot in points, for the switcher as a second window. Uses the
/// main window's scale, which is off on mixed-DPI setups.
fn top_center_in_points(ctx: &egui::Context) -> Pos2 {
    let ppp = ctx
        .input(|i| i.viewport().native_pixels_per_point)
        .unwrap_or(1.0);
    let Some([left, top, right, bottom]) = platform::work_area_under_cursor() else {
        return Pos2::new(200.0, 120.0);
    };
    let width = (right - left) as f32 / ppp;
    let x = left as f32 / ppp + (width - switcher::SIZE[0]) / 2.0;
    let y = (top + (bottom - top) / 6) as f32 / ppp;
    Pos2::new(x, y)
}

/// Marks `event` once the compositor has put the frame just presented on screen.
fn trace_when_composed(event: &'static str) {
    if std::env::var_os("COOK_TRACE").is_some() {
        std::thread::spawn(move || {
            platform::wait_for_compositor();
            trace::mark(event);
        });
    }
}
