//! Start with Windows (SPEC.md 4.1, 7.4): a value in
//! `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` that starts
//! `cook.exe --tray` at sign-in. This is what it should hold and when to
//! change it; `platform` reads and writes the registry.
//!
//! The background process owns the value (step 7, Decision 6): at its start
//! and whenever the setting changes, it makes the value match the setting,
//! with its own path, so a `cook.exe` that was moved is put right at its next
//! start. It only removes a value that points at its own exe, so a second
//! copy of Cook with the setting off leaves the first copy's alone.
#![cfg_attr(not(windows), allow(dead_code))]

use std::path::Path;

/// The value's name for the real instance. A `COOK_DATA_DIR` test instance
/// adds its pipe tag (`JustLetMeCook-dev-1a2b3c4d`), so tests never touch
/// the real one. Demo mode never touches the registry.
pub fn value_name(tag: &str) -> String {
    format!("JustLetMeCook{tag}")
}

/// `"F:\Apps\JustLetMeCook\cook.exe" --tray`.
pub fn command(exe: &Path) -> String {
    format!("\"{}\" --tray", exe.display())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fix {
    Write,
    Remove,
    Keep,
}

/// What to do with the value, which now holds `current`, for the setting
/// `wanted`; `ours` is [`command`] for this exe.
pub fn fix(wanted: bool, current: Option<&str>, ours: &str) -> Fix {
    match current {
        Some(now) if wanted && now.trim().eq_ignore_ascii_case(ours) => Fix::Keep,
        _ if wanted => Fix::Write,
        Some(now) if same_exe(now, ours) => Fix::Remove,
        _ => Fix::Keep,
    }
}

/// Whether two commands start the same program (paths ignore case on
/// Windows), whatever their arguments.
fn same_exe(a: &str, b: &str) -> bool {
    program(a).eq_ignore_ascii_case(program(b))
}

/// The program part of a command line: quoted, or up to the first space.
fn program(command: &str) -> &str {
    let command = command.trim();
    match command.strip_prefix('"') {
        Some(rest) => rest.split('"').next().unwrap_or(rest),
        None => command.split(' ').next().unwrap_or(command),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_value_and_its_command() {
        assert_eq!(value_name(""), "JustLetMeCook");
        assert_eq!(value_name("-dev-1a2b3c4d"), "JustLetMeCook-dev-1a2b3c4d");
        assert_eq!(
            command(Path::new(r"F:\Apps\Just Let Me Cook\cook.exe")),
            r#""F:\Apps\Just Let Me Cook\cook.exe" --tray"#
        );
    }

    #[test]
    fn the_value_follows_the_setting_and_only_ours_is_removed() {
        let ours = r#""F:\Apps\JustLetMeCook\cook.exe" --tray"#;
        let moved = r#""E:\Old\cook.exe" --tray"#;
        // On: written if missing, or pointing elsewhere (the exe moved).
        assert_eq!(fix(true, None, ours), Fix::Write);
        assert_eq!(fix(true, Some(moved), ours), Fix::Write);
        assert_eq!(fix(true, Some(ours), ours), Fix::Keep);
        assert_eq!(
            fix(
                true,
                Some(r#""f:\apps\justletmecook\COOK.EXE" --tray"#),
                ours
            ),
            Fix::Keep
        );
        // Ours but with other arguments: put right.
        assert_eq!(
            fix(true, Some(r#""F:\Apps\JustLetMeCook\cook.exe""#), ours),
            Fix::Write
        );
        // Off: removed only if it starts this exe.
        assert_eq!(fix(false, Some(ours), ours), Fix::Remove);
        assert_eq!(
            fix(false, Some(r"F:\Apps\JustLetMeCook\cook.exe --tray"), ours),
            Fix::Remove
        );
        assert_eq!(fix(false, Some(moved), ours), Fix::Keep);
        assert_eq!(fix(false, None, ours), Fix::Keep);
    }
}
