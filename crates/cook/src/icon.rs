//! The frying pan (SPEC.md 4.1): a round pan seen from above, with a darker
//! rim, a light sheen on its inside, and its handle to the top right, thicker
//! at the grip and with a hanging hole at larger sizes.
//!
//! One drawing for everything: the tray draws it at runtime in the running
//! project's color (grey when nothing runs), and `build.rs` draws it in
//! [`APP`] for the exe's icon resource and `assets/` (it includes this file
//! with `#[path]`, so it uses nothing but `std`). Pixels only, no OS calls.
#![cfg_attr(not(windows), allow(dead_code))]

/// The exe's and the windows' color: the palette's orange (step 7,
/// Decision 11). A test checks it's still `palette::PALETTE[1]`.
pub const APP: [u8; 3] = [0xf0, 0x92, 0x3a];

/// The pan in `color`, `size` × `size` pixels as `0xAARRGGBB` (straight
/// alpha, not premultiplied), top row first. Anti-aliased with 4 × 4
/// samples per pixel.
pub fn pixels(size: usize, color: [u8; 3]) -> Vec<u32> {
    const SUB: usize = 4;
    let shape = Shape::new(size as f32);
    let rim = color.map(|c| (f32::from(c) * 0.55) as u8);
    let sheen = color.map(|c| (f32::from(c) + (255.0 - f32::from(c)) * 0.38) as u8);

    let mut out = Vec::with_capacity(size * size);
    for y in 0..size {
        for x in 0..size {
            let mut sum = [0u32; 4]; // r, g, b and how many samples are covered
            for sy in 0..SUB {
                for sx in 0..SUB {
                    let px = x as f32 + (sx as f32 + 0.5) / SUB as f32;
                    let py = y as f32 + (sy as f32 + 0.5) / SUB as f32;
                    let paint = match shape.part(px, py) {
                        Part::Inside => Some(color),
                        Part::Sheen => Some(sheen),
                        Part::Rim => Some(rim),
                        Part::Clear => None,
                    };
                    if let Some([r, g, b]) = paint {
                        sum[0] += u32::from(r);
                        sum[1] += u32::from(g);
                        sum[2] += u32::from(b);
                        sum[3] += 1;
                    }
                }
            }
            let covered = sum[3];
            out.push(if covered == 0 {
                0
            } else {
                let alpha = covered * 255 / (SUB * SUB) as u32;
                let [r, g, b] = [sum[0], sum[1], sum[2]].map(|c| c / covered);
                (alpha << 24) | (r << 16) | (g << 8) | b
            });
        }
    }
    out
}

/// The same pixels as RGBA bytes, for a window icon.
pub fn rgba(size: usize, color: [u8; 3]) -> Vec<u8> {
    pixels(size, color)
        .into_iter()
        .flat_map(|p| {
            let [a, r, g, b] = p.to_be_bytes();
            [r, g, b, a]
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Inside,
    Sheen,
    Rim,
    Clear,
}

/// The pan's geometry at one size, in pixels.
struct Shape {
    /// The pan's middle and outer radius.
    cx: f32,
    cy: f32,
    r: f32,
    /// The inside's radius (the rim is the band outside it).
    inner: f32,
    /// The sheen is the part of the inside left over by this circle, moved
    /// down and right: a crescent along the top left.
    sheen: (f32, f32, f32),
    /// The handle: a neck from the rim, then a thicker grip to the corner,
    /// each a segment with a half width (round ends).
    neck: ((f32, f32), (f32, f32), f32),
    grip: ((f32, f32), (f32, f32), f32),
    /// The hole near the grip's end, from 32 px up.
    hole: Option<(f32, f32, f32)>,
}

impl Shape {
    fn new(n: f32) -> Self {
        let (cx, cy, r) = (0.40 * n, 0.60 * n, 0.385 * n);
        let inner = r - (0.10 * n).max(1.3);
        let shift = (0.06 * n).max(0.8);
        // Up and to the right, at 45 degrees (y grows downwards).
        let (ux, uy) = (
            std::f32::consts::FRAC_1_SQRT_2,
            -std::f32::consts::FRAC_1_SQRT_2,
        );
        let along = |d: f32| (cx + ux * d * n, cy + uy * d * n);
        let neck_end = along(0.49);
        let grip_end = along(0.74);
        Shape {
            cx,
            cy,
            r,
            inner,
            sheen: (cx + shift, cy + shift, inner - 0.01 * n),
            neck: (along(0.36), neck_end, (0.055 * n).max(0.8)),
            grip: (neck_end, grip_end, (0.085 * n).max(1.1)),
            hole: (n >= 32.0).then(|| {
                let (hx, hy) = along(0.70);
                (hx, hy, 0.03 * n)
            }),
        }
    }

    fn part(&self, x: f32, y: f32) -> Part {
        let from_middle = (x - self.cx).hypot(y - self.cy);
        if from_middle <= self.inner {
            let (sx, sy, sr) = self.sheen;
            return if (x - sx).hypot(y - sy) > sr {
                Part::Sheen
            } else {
                Part::Inside
            };
        }
        if from_middle <= self.r {
            return Part::Rim;
        }
        if let Some((hx, hy, hr)) = self.hole
            && (x - hx).hypot(y - hy) <= hr
        {
            return Part::Clear;
        }
        let on = |(a, b, half): ((f32, f32), (f32, f32), f32)| distance((x, y), a, b) <= half;
        if on(self.neck) || on(self.grip) {
            Part::Rim
        } else {
            Part::Clear
        }
    }
}

/// Distance from `p` to the segment `a`–`b`.
fn distance(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2).clamp(0.0, 1.0);
    (p.0 - (a.0 + t * dx)).hypot(p.1 - (a.1 + t * dy))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pan_has_its_color_inside_a_handle_and_clear_corners() {
        for size in [16, 20, 24, 32, 48, 64, 256] {
            let px = pixels(size, [0x4e, 0x79, 0xa7]);
            assert_eq!(px.len(), size * size);
            let at = |fx: f32, fy: f32| {
                let (x, y) = ((fx * size as f32) as usize, (fy * size as f32) as usize);
                px[y * size + x]
            };
            // The middle is the color itself, fully opaque.
            assert_eq!(at(0.42, 0.62), 0xff4e_79a7, "size {size}");
            // The rim is darker and opaque.
            let rim = at(0.40, 0.92);
            assert_eq!(rim >> 24, 0xff, "size {size}: {rim:08x}");
            assert!(rim & 0xff < 0xa7, "size {size}: {rim:08x}");
            // The handle reaches the top right; the other corners are clear.
            assert!(at(0.82, 0.18) >> 24 > 0x80, "size {size}");
            assert_eq!(at(0.0, 0.0), 0, "size {size}");
            assert_eq!(px[size * size - 1], 0, "size {size}");
        }
    }

    #[test]
    fn large_sizes_have_a_hole_in_the_handle_and_a_sheen() {
        let size = 64;
        let px = pixels(size, [0x4e, 0x79, 0xa7]);
        let (cx, cy) = (0.40 * 64.0, 0.60 * 64.0);
        let d = 0.70 * 64.0 * std::f32::consts::FRAC_1_SQRT_2;
        let (hx, hy) = ((cx + d) as usize, (cy - d) as usize);
        assert!(px[hy * size + hx] >> 24 < 0x80, "the hole is see-through");
        // The sheen, at the inside's top left, is lighter than the color.
        let sheen = px[26 * size + 13];
        assert!((sheen >> 16) & 0xff > 0x4e, "{sheen:08x}");
    }

    #[test]
    fn rgba_bytes_are_in_order() {
        let px = pixels(16, APP);
        let bytes = rgba(16, APP);
        let i = 9 * 16 + 6;
        let [a, r, g, b] = px[i].to_be_bytes();
        assert_eq!(&bytes[i * 4..i * 4 + 4], &[r, g, b, a]);
    }
}
