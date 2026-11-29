//! Timed repaints (SPEC.md 7.1): a window repaints on input, and otherwise
//! only when its clock or a pending save needs it. Every window asks
//! through [`NextRepaint`], which corrects for egui starting a delayed
//! frame early (step 3's three-frames-a-second clock).

use std::time::Duration;

use cook_core::jiff::Timestamp;
use eframe::egui::{Context, ViewportId};

/// The earliest of the repaints a frame asks for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NextRepaint(Option<Duration>);

impl NextRepaint {
    pub fn at(&mut self, d: Duration) {
        self.0 = Some(self.0.map_or(d, |n| n.min(d)));
    }

    /// Just after the clock's next whole `unit_ms` (a second, a minute).
    pub fn clock(&mut self, unit_ms: i64) {
        let into = Timestamp::now().as_millisecond().rem_euclid(unit_ms);
        self.at(Duration::from_millis((unit_ms - into) as u64 + 5));
    }

    #[cfg(test)]
    pub fn get(self) -> Option<Duration> {
        self.0
    }

    /// Asks for it, for the root window: an immediate window (the switcher
    /// or the idle popup over the main window) is drawn in the root
    /// window's frame.
    pub fn request(self, ctx: &Context) {
        let Some(d) = self.0 else { return };
        // egui starts a delayed frame one predicted frame time (~17 ms)
        // early. Without this, the clock's frame came before the second
        // turned, still showed the old one, and asked again: three frames
        // a second instead of one.
        let early = Duration::try_from_secs_f32(ctx.input(|i| i.predicted_dt)).unwrap_or_default();
        ctx.request_repaint_after_for(d + early, ViewportId::ROOT);
    }
}
