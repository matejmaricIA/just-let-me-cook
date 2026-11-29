//! Fonts, theme, spacing and the project palette.

use std::{path::PathBuf, sync::Arc};

use cook_core::Theme;
use eframe::egui::{
    Color32, Context, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Stroke,
    Style, TextStyle, ThemePreference, Visuals, vec2,
};

use crate::platform;

/// The 12 fixed project colors (SPEC.md 3), from `crate::palette`.
pub const PALETTE: [Color32; 12] = {
    let mut out = [Color32::BLACK; 12];
    let mut i = 0;
    while i < out.len() {
        let [r, g, b] = crate::palette::PALETTE[i];
        out[i] = Color32::from_rgb(r, g, b);
        i += 1;
    }
    out
};

pub fn project_color(index: u8) -> Color32 {
    PALETTE[usize::from(index) % PALETTE.len()]
}

/// The widest texture egui may assume, so its font atlas is 2048 px wide
/// instead of the GPU's limit (16384 px on an Intel UHD 620). The first
/// frame then uploads a far smaller atlas: about 5 MB less RAM and a few ms
/// faster to the first frame (docs/step0-results.md).
pub const MAX_TEXTURE_SIDE: usize = 2048;

/// Applies [`MAX_TEXTURE_SIDE`] to every window's input. eframe's
/// `raw_input_hook` only sees the root window's, and egui rebuilds its whole
/// font atlas whenever a pass reports a different limit: with the switcher
/// or the idle popup open over the main window, the two would alternate and
/// rebuild it every frame, which garbles the text and wastes memory.
struct TextureCap;

impl eframe::egui::Plugin for TextureCap {
    fn debug_name(&self) -> &'static str {
        "texture cap"
    }

    fn input_hook(&mut self, _ctx: &Context, input: &mut eframe::egui::RawInput) {
        input.max_texture_side = Some(MAX_TEXTURE_SIDE);
    }
}

/// The semibold face, for headings and names.
pub fn strong() -> FontFamily {
    FontFamily::Name("strong".into())
}

pub fn install(ctx: &Context, theme: Theme) -> Result<(), String> {
    ctx.add_plugin(TextureCap);
    ctx.set_fonts(fonts()?);
    set_theme(ctx, theme);
    ctx.style_mut_of(eframe::egui::Theme::Dark, |s| tune(s, true));
    ctx.style_mut_of(eframe::egui::Theme::Light, |s| tune(s, false));
    Ok(())
}

/// Dark, light or the system's: at start, and live when the setting
/// changes (step 7, Decision 5). Every window of the process follows.
pub fn set_theme(ctx: &Context, theme: Theme) {
    ctx.set_theme(match theme {
        Theme::Dark => ThemePreference::Dark,
        Theme::Light => ThemePreference::Light,
        Theme::System => ThemePreference::System,
    });
}

/// The OS's own UI font, Segoe UI, in its regular and semibold faces: no
/// font is embedded in `cook.exe` (SPEC.md 7.5 asks for one embedded font;
/// see docs/step3-results.md). The files are memory-mapped, so they cost
/// no private memory either.
fn fonts() -> Result<FontDefinitions, String> {
    let dir = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into()))
        .join("Fonts");
    let map = |names: &[&str]| names.iter().find_map(|n| platform::map_file(&dir.join(n)));
    let regular = map(&["segoeui.ttf", "tahoma.ttf", "arial.ttf"])
        .ok_or_else(|| format!("No UI font (Segoe UI) in {}.", dir.display()))?;
    let semibold =
        map(&["seguisb.ttf", "segoeuib.ttf", "tahomabd.ttf", "arialbd.ttf"]).unwrap_or(regular);

    let mut fonts = FontDefinitions::empty();
    fonts
        .font_data
        .insert("ui".to_owned(), Arc::new(FontData::from_static(regular)));
    fonts.font_data.insert(
        "ui-strong".to_owned(),
        Arc::new(FontData::from_static(semibold)),
    );
    for family in [FontFamily::Proportional, FontFamily::Monospace] {
        fonts.families.insert(family, vec!["ui".to_owned()]);
    }
    fonts
        .families
        .insert(strong(), vec!["ui-strong".to_owned(), "ui".to_owned()]);
    Ok(fonts)
}

/// Colors that egui's visuals don't name.
pub struct Tokens {
    pub sidebar: Color32,
    pub text: Color32,
    pub weak: Color32,
    /// Lines and the timeline's empty track.
    pub faint: Color32,
    pub accent: Color32,
    /// Text on an accent-colored button.
    pub on_accent: Color32,
    /// "idle since", over-estimate.
    pub warn: Color32,
    pub danger: Color32,
}

pub fn tokens(dark: bool) -> Tokens {
    if dark {
        Tokens {
            sidebar: Color32::from_rgb(0x17, 0x17, 0x19),
            text: Color32::from_rgb(0xe6, 0xe6, 0xe8),
            weak: Color32::from_rgb(0x8f, 0x8f, 0x96),
            faint: Color32::from_rgb(0x2c, 0x2c, 0x31),
            accent: Color32::from_rgb(0x7f, 0xa6, 0xf2),
            on_accent: Color32::from_rgb(0x15, 0x15, 0x17),
            warn: Color32::from_rgb(0xe8, 0xb3, 0x4a),
            danger: Color32::from_rgb(0xec, 0x6a, 0x66),
        }
    } else {
        Tokens {
            sidebar: Color32::from_rgb(0xee, 0xee, 0xf1),
            text: Color32::from_rgb(0x1d, 0x1d, 0x20),
            weak: Color32::from_rgb(0x6c, 0x6c, 0x73),
            faint: Color32::from_rgb(0xdc, 0xdc, 0xe2),
            accent: Color32::from_rgb(0x2f, 0x62, 0xcf),
            on_accent: Color32::WHITE,
            warn: Color32::from_rgb(0xa8, 0x6a, 0x00),
            danger: Color32::from_rgb(0xc0, 0x36, 0x32),
        }
    }
}

fn tune(style: &mut Style, dark: bool) {
    let t = tokens(dark);
    let mut v = if dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };
    v.panel_fill = if dark {
        Color32::from_rgb(0x1e, 0x1e, 0x21)
    } else {
        Color32::from_rgb(0xfa, 0xfa, 0xfb)
    };
    v.window_fill = if dark {
        Color32::from_rgb(0x25, 0x25, 0x29)
    } else {
        Color32::WHITE
    };
    v.extreme_bg_color = if dark {
        Color32::from_rgb(0x15, 0x15, 0x17)
    } else {
        Color32::WHITE
    };
    // Each glyph at one horizontal position, not four (egui's sub-pixel
    // bins): the font atlas, kept twice (in RAM and on the GPU), then fills
    // a quarter as fast. A screen with many numbers in many places (Stats)
    // otherwise doubled it now and then, +16 MB at a time (step 6).
    v.text_options.subpixel_binning = false;
    v.faint_bg_color = t.faint;
    v.weak_text_color = Some(t.weak);
    v.hyperlink_color = t.accent;
    v.warn_fg_color = t.warn;
    v.error_fg_color = t.danger;
    v.selection.bg_fill = t.accent.gamma_multiply(if dark { 0.35 } else { 0.25 });
    v.selection.stroke = Stroke::new(1.0, t.text);
    v.window_stroke = Stroke::new(1.0, t.faint);
    v.window_corner_radius = CornerRadius::same(8);
    v.menu_corner_radius = CornerRadius::same(6);
    let w = &mut v.widgets;
    w.noninteractive.fg_stroke.color = t.text;
    w.noninteractive.bg_stroke = Stroke::new(1.0, t.faint);
    w.inactive.fg_stroke.color = t.text;
    w.hovered.fg_stroke.color = t.text;
    w.active.fg_stroke.color = t.text;
    // Text fields and buttons get a faint edge, so they show on the light
    // theme's near-white panel.
    w.inactive.bg_stroke = Stroke::new(1.0, t.faint);
    w.hovered.bg_stroke = Stroke::new(1.0, t.faint);
    for state in [
        &mut w.noninteractive,
        &mut w.inactive,
        &mut w.hovered,
        &mut w.active,
        &mut w.open,
    ] {
        state.corner_radius = CornerRadius::same(5);
    }
    // Repaint only on input (SPEC.md 7.1): a blinking cursor would wake the
    // process twice a second.
    v.text_cursor.blink = false;
    style.visuals = v;

    style.text_styles = [
        (TextStyle::Small, FontId::proportional(12.0)),
        (TextStyle::Body, FontId::proportional(14.0)),
        (TextStyle::Button, FontId::proportional(14.0)),
        (TextStyle::Monospace, FontId::monospace(14.0)),
        (TextStyle::Heading, FontId::new(21.0, strong())),
    ]
    .into();
    let s = &mut style.spacing;
    s.item_spacing = vec2(8.0, 6.0);
    s.button_padding = vec2(8.0, 3.0);
    s.interact_size.y = 24.0;
    s.menu_margin = Margin::same(6);
    s.window_margin = Margin::same(14);
}
