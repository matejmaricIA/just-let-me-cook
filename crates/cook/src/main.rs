//! Just Let Me Cook! — a time tracker that lives in the tray.
//!
//! One executable, two roles (SPEC.md 7.1):
//! - `cook`: the background process. Tray icon, global hotkey, idle and away
//!   detection, the heartbeat, backups, the single-instance lock and IPC.
//!   No GUI toolkit, no GPU; it sleeps until the OS has an event.
//! - `cook --ui main|switcher|idle`: the window process. The background
//!   process starts it on demand, and it exits when its last window closes.
//!
//! Both open the same `cook.db`, which is the single source of truth.
#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

mod autostart;
mod backup;
mod demo;
mod hotkey;
mod icon;
mod idle;
mod ipc;
mod palette;
mod paths;
mod timer;
mod tray;

// The icon resource's writer, used by `build.rs`; included here for its tests.
#[cfg(test)]
#[path = "../build/res.rs"]
#[allow(dead_code)]
mod res;

#[cfg(windows)]
mod background;
#[cfg(windows)]
mod platform;
#[cfg(windows)]
mod trace;
#[cfg(windows)]
mod ui;

use ipc::Command;

const USAGE: &str = "\
Just Let Me Cook! — a time tracker that lives in the tray.

Usage:
  cook          Start in the tray if needed, and open the main window
  cook switch   Open the quick switcher
  cook toggle   Stop the running timer, or resume the last one
  cook --tray   Start in the tray only, as when it starts with Windows
  cook --demo   Try it on made-up data, deleted when the demo quits";

/// What the command line asks for (SPEC.md 4.13).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    /// Run as the background process, or hand the request to the one that
    /// runs. `None` starts in the tray only (`--tray`, for starting with
    /// Windows).
    Background(Option<Command>),
    /// `--demo` (SPEC.md 4.14): the background process of the demo
    /// instance, which opens its main window.
    Demo,
    /// Run as the window process: `--ui <role>`.
    Window(&'static str),
    /// Print the usage; the exit code.
    Usage(i32),
}

fn parse(args: &[&str]) -> Action {
    match args {
        [] => Action::Background(Some(Command::Main)),
        ["switch"] => Action::Background(Some(Command::Switcher)),
        ["toggle"] => Action::Background(Some(Command::Toggle)),
        ["--tray"] => Action::Background(None),
        ["--demo"] => Action::Demo,
        ["--ui", "main"] => Action::Window("main"),
        ["--ui", "switcher"] => Action::Window("switcher"),
        ["--ui", "idle"] => Action::Window("idle"),
        ["help" | "-h" | "--help"] => Action::Usage(0),
        _ => Action::Usage(2),
    }
}

#[cfg(windows)]
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let code = match parse(&args) {
        Action::Background(first) => platform::run_background(first),
        Action::Demo => {
            let exe = std::env::current_exe().unwrap_or_else(|_| "cook.exe".into());
            paths::become_demo(&paths::demo_dir_for(&exe));
            platform::run_background(Some(Command::Main))
        }
        Action::Window(role) => ui::Role::parse(role).map_or(2, ui::run),
        Action::Usage(code) => {
            platform::print(USAGE);
            code
        }
    };
    std::process::exit(code);
}

#[cfg(not(windows))]
fn main() {
    let _ = (parse(&[]), USAGE);
    eprintln!("Just Let Me Cook! runs on Windows only for now (Ubuntu is step 8).");
    std::process::exit(1);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_app_icon_is_the_palettes_orange() {
        assert_eq!(icon::APP, palette::PALETTE[1]);
    }

    #[test]
    fn the_command_line_follows_the_spec() {
        assert_eq!(parse(&[]), Action::Background(Some(Command::Main)));
        assert_eq!(
            parse(&["switch"]),
            Action::Background(Some(Command::Switcher))
        );
        assert_eq!(
            parse(&["toggle"]),
            Action::Background(Some(Command::Toggle))
        );
        assert_eq!(parse(&["--tray"]), Action::Background(None));
        assert_eq!(parse(&["--demo"]), Action::Demo);
        assert_eq!(parse(&["--ui", "idle"]), Action::Window("idle"));
        assert_eq!(parse(&["--help"]), Action::Usage(0));
        for bad in [
            &["--ui", "nope"][..],
            &["switch", "now"],
            &["--demo", "switch"],
            &["Toggle"],
        ] {
            assert_eq!(parse(bad), Action::Usage(2), "{bad:?}");
        }
    }
}
