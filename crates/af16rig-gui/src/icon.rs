//! Procedural 128x128 RGBA window/taskbar icon for AudioFuse 16Rig Control Center.
//!
//! Renders a high-contrast studio hardware motif that stays legible at small taskbar sizes:
//! rounded dark rack chassis, illuminated rotary monitor knob with LED ring, and stereo VU bars.

use egui::IconData;

const SIZE: u32 = 128;

fn blend(dst: &mut [u8], r: u8, g: u8, b: u8, a: f32) {
    let a = a.clamp(0.0, 1.0);
    if a <= 0.0 {
        return;
    }
    let da = dst[3] as f32 / 255.0;
    let out_a = a + da * (1.0 - a);
    if out_a <= 0.0 {
        return;
    }
    let blend_c = |sc: u8, dc: u8| -> u8 {
        let v = (sc as f32 * a + dc as f32 * da * (1.0 - a)) / out_a;
        v.round().clamp(0.0, 255.0) as u8
    };
    dst[0] = blend_c(r, dst[0]);
    dst[1] = blend_c(g, dst[1]);
    dst[2] = blend_c(b, dst[2]);
    dst[3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
}

/// Signed distance to an axis-aligned rounded box centered at `(cx, cy)` with half-extents `(hx, hy)`.
fn sd_rounded_box(px: f32, py: f32, cx: f32, cy: f32, hx: f32, hy: f32, r: f32) -> f32 {
    let qx = (px - cx).abs() - (hx - r);
    let qy = (py - cy).abs() - (hy - r);
    let out_d = (qx.max(0.0).hypot(qy.max(0.0))) - r;
    let in_d = qx.max(qy).min(0.0);
    out_d + in_d
}

/// Signed distance from point `(px, py)` to line segment `(ax, ay) -> (bx, by)`.
fn sd_segment(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let pax = px - ax;
    let pay = py - ay;
    let bax = bx - ax;
    let bay = by - ay;
    let h = ((pax * bax + pay * bay) / (bax * bax + bay * bay)).clamp(0.0, 1.0);
    (pax - bax * h).hypot(pay - bay * h)
}

pub fn app_icon() -> IconData {
    let mut rgba = vec![0u8; (SIZE * SIZE * 4) as usize];

    // Geometry constants
    let knob_cx = 47.0_f32;
    let knob_cy = 68.0_f32;
    let knob_r = 25.0_f32;
    let ring_r = 33.0_f32;
    let ring_half_w = 3.2_f32;

    // Angle convention: 0 = right, +CCW in math; in screen coords y grows down.
    // Sweep from 135 deg (bottom-left) clockwise to 45 deg (bottom-right), active to -45 deg (top-right).
    let pointer_ang = -0.65_f32; // ~2 o'clock (upper right)

    for y in 0..SIZE {
        for x in 0..SIZE {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            let idx = ((y * SIZE + x) * 4) as usize;
            let pix = &mut rgba[idx..idx + 4];

            // 1. Rounded dark rack chassis background
            let box_d = sd_rounded_box(px, py, 64.0, 64.0, 58.0, 58.0, 22.0);
            if box_d < 1.0 {
                let cov = (0.5 - box_d).clamp(0.0, 1.0);
                // Subtle vertical studio panel gradient
                let grad = (py / 128.0) * 14.0;
                let base_r = (30.0 - grad * 0.6).clamp(16.0, 36.0) as u8;
                let base_g = (34.0 - grad * 0.6).clamp(19.0, 40.0) as u8;
                let base_b = (42.0 - grad * 0.5).clamp(24.0, 48.0) as u8;
                blend(pix, base_r, base_g, base_b, cov);

                // Crisp metallic rim
                let rim = (1.8 - (box_d + 1.4).abs()).clamp(0.0, 1.0);
                if rim > 0.0 {
                    blend(pix, 82, 96, 118, rim * cov * 0.85);
                }
            }

            // 2. Top-bar accent strip (Arturia studio blue)
            let top_d = sd_rounded_box(px, py, 64.0, 21.0, 46.0, 4.0, 2.5);
            if top_d < 1.0 {
                let cov = (0.5 - top_d).clamp(0.0, 1.0);
                blend(pix, 56, 152, 236, cov);
            }

            // 3. Rotary monitor knob LED ring (track + active glowing cyan/blue arc)
            let dx = px - knob_cx;
            let dy = py - knob_cy;
            let dist = dx.hypot(dy);
            let ring_d = (dist - ring_r).abs() - ring_half_w;
            if ring_d < 1.0 {
                // Screen angle: atan2(dy, dx) in [-PI, PI], with bottom = +PI/2
                let ang = dy.atan2(dx);
                // Exclude bottom gap around +PI/2 (from 0.85 rad to 2.29 rad)
                let in_gap = ang > 0.88 && ang < 2.26;
                if !in_gap {
                    let cov = (0.5 - ring_d).clamp(0.0, 1.0);
                    // Active arc from bottom-left (2.26 rad) clockwise up to pointer_ang (-0.65 rad)
                    let active = ang >= 2.26 || ang <= pointer_ang;
                    if active {
                        blend(pix, 56, 189, 248, cov);
                    } else {
                        blend(pix, 55, 65, 81, cov);
                    }
                }
            }

            // 4. Rotary knob metallic body + pointer notch
            let knob_d = dist - knob_r;
            if knob_d < 1.0 {
                let cov = (0.5 - knob_d).clamp(0.0, 1.0);
                // Soft top-left highlight for 3D hardware feel
                let hl = ((1.0 - ((dx + 7.0).hypot(dy + 7.0) / 36.0)).clamp(0.0, 1.0)) * 28.0;
                let kr = (44.0 + hl).min(90.0) as u8;
                let kg = (49.0 + hl).min(96.0) as u8;
                let kb = (58.0 + hl).min(108.0) as u8;
                blend(pix, kr, kg, kb, cov);

                // Inner bevel ring
                let bev = (1.3 - (dist - (knob_r - 1.5)).abs()).clamp(0.0, 1.0);
                if bev > 0.0 {
                    blend(pix, 120, 134, 156, bev * cov * 0.7);
                }

                // Bright pointer line from center toward 2 o'clock
                let ax = knob_cx + pointer_ang.cos() * 6.0;
                let ay = knob_cy + pointer_ang.sin() * 6.0;
                let bx = knob_cx + pointer_ang.cos() * (knob_r - 4.0);
                let by = knob_cy + pointer_ang.sin() * (knob_r - 4.0);
                let seg_d = sd_segment(px, py, ax, ay, bx, by) - 2.3;
                if seg_d < 1.0 {
                    let scov = (0.5 - seg_d).clamp(0.0, 1.0);
                    blend(pix, 245, 248, 255, scov * cov);
                }
            }

            // 5. Right-side Stereo LED VU Meter (2 columns x 7 segments)
            for col in 0..2 {
                let mcx = if col == 0 { 94.0 } else { 107.0 };
                let lit_count = if col == 0 { 6 } else { 5 };
                for seg in 0..7 {
                    // Bottom-to-top segments
                    let mcy = 100.0 - seg as f32 * 10.5;
                    let sd = sd_rounded_box(px, py, mcx, mcy, 4.5, 3.2, 1.4);
                    if sd < 1.0 {
                        let cov = (0.5 - sd).clamp(0.0, 1.0);
                        let (r, g, b) = if seg >= lit_count {
                            (44, 51, 63) // unlit LED
                        } else if seg == 6 {
                            (239, 68, 68) // peak red
                        } else if seg >= 4 {
                            (245, 158, 11) // warm amber
                        } else {
                            (34, 197, 94) // studio green
                        };
                        blend(pix, r, g, b, cov);
                    }
                }
            }
        }
    }

    IconData {
        rgba,
        width: SIZE,
        height: SIZE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_has_valid_rgba_dimensions() {
        let icon = app_icon();
        assert_eq!(icon.width, 128);
        assert_eq!(icon.height, 128);
        assert_eq!(icon.rgba.len(), (128 * 128 * 4) as usize);
        // Center pixel should be opaque (inside the chassis)
        let center = ((64 * 128 + 64) * 4) as usize;
        assert_eq!(icon.rgba[center + 3], 255);
    }
}
