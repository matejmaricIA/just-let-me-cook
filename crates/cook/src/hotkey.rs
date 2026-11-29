//! The quick switcher's global hotkey as data (SPEC.md 4.2, 4.9): read from
//! its text (`Ctrl+Alt+Space`), written back the same way, checked against
//! the rule for what can be one, and turned into a Windows virtual-key code.
//! The background process registers it (`platform`); the Settings screen
//! records a new one (`ui::settings`).
#![cfg_attr(not(windows), allow(dead_code))]

use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hotkey {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
    pub key: Key,
}

/// The keys a hotkey can end in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// `A`–`Z`, as the uppercase ASCII letter.
    Letter(u8),
    /// `0`–`9`.
    Digit(u8),
    /// `F1`–`F24`.
    F(u8),
    Space,
}

/// Why a combination can't be the hotkey (step 7, Decision 3).
pub const NEEDS_MODIFIERS: &str = "Hold two or more of Ctrl, Alt, Shift and Win with a \
    letter, a digit or Space (an F key works alone), so the hotkey doesn't get in the way of \
    typing.";
pub const UNKNOWN_KEY: &str = "Use a letter, a digit, Space or an F key.";

impl Hotkey {
    /// Reads `Ctrl+Alt+Space`, `ctrl + shift + f9`, `Win+K`: any of Ctrl
    /// (or Control), Alt, Shift and Win (or Super), and one key. `None` if
    /// it isn't a hotkey at all; [`Hotkey::check`] says if it may be one.
    pub fn parse(text: &str) -> Option<Hotkey> {
        let mut hotkey = Hotkey {
            ctrl: false,
            alt: false,
            shift: false,
            win: false,
            key: Key::Space,
        };
        let mut key = None;
        for part in text.split('+') {
            let part = part.trim().to_ascii_lowercase();
            match part.as_str() {
                "ctrl" | "control" => hotkey.ctrl = true,
                "alt" => hotkey.alt = true,
                "shift" => hotkey.shift = true,
                "win" | "super" => hotkey.win = true,
                other => {
                    if key.is_some() {
                        return None;
                    }
                    key = Some(Key::parse(other)?);
                }
            }
        }
        hotkey.key = key?;
        Some(hotkey)
    }

    fn modifiers(&self) -> usize {
        [self.ctrl, self.alt, self.shift, self.win]
            .into_iter()
            .filter(|&m| m)
            .count()
    }

    /// Whether this may be the hotkey: a letter, a digit or Space needs two
    /// or more modifiers, so it can't swallow normal typing (`Shift+K`) or a
    /// common shortcut (`Ctrl+K`); an F key may be used alone.
    pub fn check(&self) -> Result<(), &'static str> {
        match self.key {
            Key::F(_) => Ok(()),
            _ if self.modifiers() >= 2 => Ok(()),
            _ => Err(NEEDS_MODIFIERS),
        }
    }
}

impl Key {
    /// A key by its name, in any case: `K`, `7`, `F9`, `Space` (egui's
    /// names for these keys).
    pub fn from_name(name: &str) -> Option<Key> {
        Key::parse(&name.to_ascii_lowercase())
    }

    /// `text` in lowercase.
    fn parse(text: &str) -> Option<Key> {
        let bytes = text.as_bytes();
        match text {
            "space" => Some(Key::Space),
            _ if bytes.len() == 1 && bytes[0].is_ascii_alphabetic() => {
                Some(Key::Letter(bytes[0].to_ascii_uppercase()))
            }
            _ if bytes.len() == 1 && bytes[0].is_ascii_digit() => Some(Key::Digit(bytes[0] - b'0')),
            _ if bytes.len() > 1 && bytes[0] == b'f' => {
                let n: u8 = text[1..].parse().ok()?;
                (1..=24).contains(&n).then_some(Key::F(n))
            }
            _ => None,
        }
    }

    /// The Windows virtual-key code (`VK_SPACE`, `'A'`, `'0'`, `VK_F1`…).
    pub fn vk(self) -> u32 {
        match self {
            Key::Letter(c) => u32::from(c),
            Key::Digit(d) => u32::from(b'0' + d),
            Key::F(n) => 0x70 + u32::from(n) - 1,
            Key::Space => 0x20,
        }
    }
}

impl fmt::Display for Hotkey {
    /// `Ctrl+Alt+Shift+Win+K`: modifiers in this order, then the key.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (on, name) in [
            (self.ctrl, "Ctrl"),
            (self.alt, "Alt"),
            (self.shift, "Shift"),
            (self.win, "Win"),
        ] {
            if on {
                write!(f, "{name}+")?;
            }
        }
        match self.key {
            Key::Letter(c) => write!(f, "{}", char::from(c)),
            Key::Digit(d) => write!(f, "{d}"),
            Key::F(n) => write!(f, "F{n}"),
            Key::Space => write!(f, "Space"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotkeys_read_and_write_back() {
        for (text, shown) in [
            ("Ctrl+Alt+Space", "Ctrl+Alt+Space"),
            ("ctrl + alt + shift + f9", "Ctrl+Alt+Shift+F9"),
            ("Shift+Control+k", "Ctrl+Shift+K"),
            ("super+alt+1", "Alt+Win+1"),
            ("F12", "F12"),
        ] {
            let hotkey = Hotkey::parse(text).unwrap_or_else(|| panic!("{text}"));
            assert_eq!(hotkey.to_string(), shown);
            assert_eq!(Hotkey::parse(shown), Some(hotkey));
        }
        for bad in [
            "",
            "Ctrl+Alt",
            "Ctrl+A+B",
            "Ctrl+F25",
            "Ctrl+F0",
            "Ctrl+Hyper+Space",
            "Ctrl+é",
            "Ctrl+Alt+Up",
        ] {
            assert_eq!(Hotkey::parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn virtual_key_codes() {
        let vk = |text: &str| Hotkey::parse(text).unwrap().key.vk();
        assert_eq!(vk("Ctrl+Alt+Space"), 0x20);
        assert_eq!(vk("Ctrl+Alt+k"), u32::from(b'K'));
        assert_eq!(vk("Ctrl+Alt+7"), u32::from(b'7'));
        assert_eq!(vk("F1"), 0x70);
        assert_eq!(vk("Shift+F9"), 0x78);
        assert_eq!(vk("F24"), 0x87);
    }

    #[test]
    fn letters_need_two_modifiers_and_f_keys_none() {
        for ok in [
            "Ctrl+Alt+K",
            "Ctrl+Shift+Space",
            "Alt+Win+1",
            "F9",
            "Shift+F9",
            "Ctrl+Alt+Shift+F9",
        ] {
            assert_eq!(Hotkey::parse(ok).unwrap().check(), Ok(()), "{ok}");
        }
        for no in ["Ctrl+K", "Shift+K", "Alt+Space", "Win+K", "K", "5"] {
            assert_eq!(
                Hotkey::parse(no).unwrap().check(),
                Err(NEEDS_MODIFIERS),
                "{no}"
            );
        }
    }
}
