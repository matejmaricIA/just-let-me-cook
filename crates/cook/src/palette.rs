//! The 12 fixed project colors (SPEC.md 3), shared by the tray icon and the
//! window process.
//!
//! Twelve hue families, each at a mid-to-light tone: dark text stays
//! readable on every one of them (the week calendar's blocks), and each dot
//! reads on both the dark and the light theme. None is grey, so a project
//! color never looks like the tray's "no timer" icon. The order is the
//! rotation new projects get (SPEC.md 3), so neighbours in it differ most.
#![cfg_attr(not(windows), allow(dead_code))]

pub const PALETTE: [[u8; 3]; 12] = [
    [0x6a, 0x95, 0xec], // blue
    [0xf0, 0x92, 0x3a], // orange
    [0x5c, 0xb8, 0x5f], // green
    [0xe8, 0x60, 0x5c], // red
    [0x9d, 0x82, 0xe8], // violet
    [0xe8, 0xc5, 0x47], // yellow
    [0x45, 0xb5, 0xa0], // teal
    [0xf0, 0x8c, 0xb0], // pink
    [0xb4, 0x86, 0x5f], // brown
    [0x4a, 0xb8, 0xdc], // cyan
    [0xa8, 0xcc, 0x52], // lime
    [0xcf, 0x6f, 0xd0], // magenta
];

/// The tray icon while no timer runs (SPEC.md 4.1). Mid grey reads on both
/// light and dark taskbars.
pub const NO_TIMER: [u8; 3] = [0x9a, 0x9a, 0x9a];

/// A project's color by its palette index (`core` keeps indexes below 12).
pub fn color(index: u8) -> [u8; 3] {
    PALETTE[usize::from(index) % PALETTE.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WCAG relative luminance.
    fn luminance([r, g, b]: [u8; 3]) -> f64 {
        let lin = |c: u8| {
            let c = f64::from(c) / 255.0;
            if c <= 0.03928 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
    }

    fn contrast(a: [u8; 3], b: [u8; 3]) -> f64 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn dark_text_reads_on_every_color_and_no_color_is_grey() {
        for c in PALETTE {
            // The week calendar writes near-black text on the blocks.
            assert!(contrast(c, [0x18, 0x18, 0x18]) >= 4.5, "{c:02x?}");
            // The dots stay visible on the dark theme's panels.
            assert!(contrast(c, [0x1b, 0x1b, 0x1b]) >= 4.5, "{c:02x?}");
            let spread = c.iter().max().unwrap() - c.iter().min().unwrap();
            assert!(spread >= 0x50, "{c:02x?} is too grey");
        }
    }
}
