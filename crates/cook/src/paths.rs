//! Where the data lives (SPEC.md 2 and 7.3): `cook.db` and `backups/` in
//! one folder. That's a `cook-data` folder next to `cook.exe` if there is
//! one (portable), and otherwise `%APPDATA%\JustLetMeCook\` on Windows.
//! Demo mode (SPEC.md 4.14) has a folder of its own, `cook-demo`.
#![cfg_attr(not(windows), allow(dead_code))]

use std::path::{Path, PathBuf};

/// Replaces the data folder, for testing by hand next to a real instance.
/// The instance it starts also gets pipe names of its own folder (see
/// [`instance_tag`]), so it never talks to the real one or another test one.
const DATA_DIR_VAR: &str = "COOK_DATA_DIR";

/// A folder with this name next to the executable makes Cook portable: all
/// its data goes there. Cook never creates it, so a copy of `cook.exe`
/// without one uses the usual folder. The name is specific so that an
/// unrelated `data` folder next to a downloaded `cook.exe` is left alone.
pub const PORTABLE_DIR: &str = "cook-data";

/// Set by `cook --demo` for itself and the window processes it starts
/// (they inherit it): the demo's data folder. Internal, not for users.
const DEMO_DIR_VAR: &str = "COOK_DEMO_DIR";

/// The demo's folder name, next to `cook.exe` (step 7, Decision 7).
pub const DEMO_DIR: &str = "cook-demo";

/// The data folder, or `None` if the OS doesn't say where it goes.
pub fn data_dir() -> Option<PathBuf> {
    demo_dir()
        .or_else(custom_dir)
        .or_else(|| portable_dir(&std::env::current_exe().ok()?))
        .or_else(default_dir)
}

fn demo_dir() -> Option<PathBuf> {
    std::env::var_os(DEMO_DIR_VAR)
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
}

/// Whether this is the demo instance (`cook --demo`), or one of its window
/// processes.
pub fn is_demo() -> bool {
    demo_dir().is_some()
}

/// Where `cook --demo` keeps its data: `cook-demo` next to the exe (on F:
/// for a portable Cook there), or in the temp folder if that one can't be
/// made, for a `cook.exe` in a folder without write access.
pub fn demo_dir_for(exe: &Path) -> PathBuf {
    match exe.parent().map(|p| p.join(DEMO_DIR)) {
        Some(dir) if dir.is_dir() || std::fs::create_dir(&dir).is_ok() => dir,
        _ => std::env::temp_dir().join(DEMO_DIR),
    }
}

/// Makes this process, and the window processes it starts, the demo
/// instance on `dir`. Call before any other thread starts.
pub fn become_demo(dir: &Path) {
    // SAFETY: called first thing in `main`, while this is the only thread.
    unsafe { std::env::set_var(DEMO_DIR_VAR, dir) }
}

fn custom_dir() -> Option<PathBuf> {
    std::env::var_os(DATA_DIR_VAR)
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
}

/// The portable data folder next to `exe`, if it exists.
fn portable_dir(exe: &Path) -> Option<PathBuf> {
    let dir = exe.parent()?.join(PORTABLE_DIR);
    dir.is_dir().then_some(dir)
}

#[cfg(windows)]
fn default_dir() -> Option<PathBuf> {
    let appdata = std::env::var_os("APPDATA").filter(|d| !d.is_empty())?;
    Some(PathBuf::from(appdata).join("JustLetMeCook"))
}

/// `~/.local/share/just-let-me-cook/` (step 8).
#[cfg(not(windows))]
fn default_dir() -> Option<PathBuf> {
    let base = match std::env::var_os("XDG_DATA_HOME").filter(|d| !d.is_empty()) {
        Some(dir) => PathBuf::from(dir),
        None => PathBuf::from(std::env::var_os("HOME")?).join(".local/share"),
    };
    Some(base.join("just-let-me-cook"))
}

pub fn db_file(dir: &Path) -> PathBuf {
    dir.join("cook.db")
}

pub fn backups(dir: &Path) -> PathBuf {
    dir.join("backups")
}

/// Goes into the IPC names and the start-with-Windows value: empty for the
/// real data folder (portable or not), `-demo` for demo mode, and
/// `-dev-<8 hex digits>` for a `COOK_DATA_DIR` instance, from its folder:
/// test instances on different folders never talk to each other, to the
/// demo, or to one someone is trying Cook with.
pub fn instance_tag() -> String {
    if is_demo() {
        return "-demo".to_owned();
    }
    custom_dir().map_or_else(String::new, |dir| format!("-dev-{:08x}", folder_hash(&dir)))
}

/// FNV-1a of a folder's path, lowercased, with `\` separators and no
/// trailing one, so one folder written two ways gets one name.
/// `examples/dbtool.rs` has a copy, for telling its instance "changed".
pub fn folder_hash(dir: &Path) -> u32 {
    let text = dir.to_string_lossy().to_lowercase().replace('/', "\\");
    text.trim_end_matches('\\')
        .bytes()
        .fold(0x811c_9dc5u32, |h, b| {
            (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_test_data_folder_gets_its_own_pipe_names() {
        let a = folder_hash(Path::new(r"F:\Scratch\Cook-Data"));
        assert_eq!(a, folder_hash(Path::new("f:/scratch/cook-data/")));
        assert_ne!(a, folder_hash(Path::new(r"F:\Scratch\cook-data2")));
        // dbtool's copy must give the same value.
        assert_eq!(folder_hash(Path::new(r"F:\x")), 0xeb26_1125);
    }

    #[test]
    fn a_cook_data_folder_next_to_the_exe_makes_it_portable() {
        let dir = std::env::temp_dir().join(format!("cook-portable-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("cook.exe");
        // No folder (or only an unrelated one): the usual data folder.
        std::fs::create_dir_all(dir.join("data")).unwrap();
        assert_eq!(portable_dir(&exe), None);
        // A file of that name doesn't count either.
        std::fs::write(dir.join(PORTABLE_DIR), b"").unwrap();
        assert_eq!(portable_dir(&exe), None);
        std::fs::remove_file(dir.join(PORTABLE_DIR)).unwrap();
        std::fs::create_dir_all(dir.join(PORTABLE_DIR)).unwrap();
        assert_eq!(portable_dir(&exe), Some(dir.join(PORTABLE_DIR)));
        // The demo's folder goes next to the exe too.
        assert_eq!(demo_dir_for(&exe), dir.join(DEMO_DIR));
        assert!(dir.join(DEMO_DIR).is_dir());
        // Where it can't be made, the temp folder.
        let nowhere = dir.join("no such folder").join("cook.exe");
        assert_eq!(demo_dir_for(&nowhere), std::env::temp_dir().join(DEMO_DIR));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
