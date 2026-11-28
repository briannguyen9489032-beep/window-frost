//! Crystalline corner frost filigree and translucent frosted-glass vignette rasterizer.

use crate::blend_premul_bgra;
use wf_core::{BgraTarget, Rect, WinterTheme};

#[inline]
fn lerp_rgb(a: [f64; 3], b: [f64; 3], t: f64) -> [f64; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

fn validate_target(target: &BgraTarget<'_>) -> Option<(i32, i32)> {
    if target.screen.is_empty() {
        return None;
    }
    let width = target.screen.width();
    let height = target.screen.height();
    let w_usize = usize::try_from(width).ok()?;
    let h_usize = usize::try_from(height).ok()?;
    let row_bytes = w_usize.checked_mul(4)?;
    let required_bytes = h_usize.checked_mul(target.stride)?;
    if target.stride < row_bytes || target.bytes.len() < required_bytes {
        return None;
    }
    Some((width, height))
}

/// Computes the four screen-space corner frost bounding rectangles
/// `[top_left, top_right, bottom_left, bottom_right]` for `screen`.
///
/// Each corner is bounded to at most 22% of the screen width and height (and capped by
/// `240 * ui_scale * (0.5 + 0.5 * intensity)`), keeping at least ~80% of the central desktop
/// completely clear. Returns four empty rectangles when `screen` is empty, `intensity <= 0.005`,
/// or any scalar parameter is non-finite.
pub fn corner_frost_rects(screen: Rect, intensity: f32, ui_scale: f32) -> [Rect; 4] {
    if screen.is_empty() || !intensity.is_finite() || !ui_scale.is_finite() || intensity <= 0.005 {
        return [Rect::default(); 4];
    }

    let scale = f64::from(ui_scale).clamp(0.75, 2.5);
    let t = f64::from(intensity).clamp(0.0, 1.0);
    let cap = 240.0 * scale * (0.5 + 0.5 * t);

    let max_extent_x = ((f64::from(screen.width()) * 0.22).min(cap)).round() as i32;
    let max_extent_y = ((f64::from(screen.height()) * 0.22).min(cap)).round() as i32;

    if max_extent_x <= 0 || max_extent_y <= 0 {
        return [Rect::default(); 4];
    }

    let ex = i64::from(max_extent_x);
    let ey = i64::from(max_extent_y);
    let left = i64::from(screen.left);
    let top = i64::from(screen.top);
    let right = i64::from(screen.right);
    let bottom = i64::from(screen.bottom);

    let tl = Rect::new(
        screen.left,
        screen.top,
        (left + ex).min(right) as i32,
        (top + ey).min(bottom) as i32,
    );
    let tr = Rect::new(
        (right - ex).max(left) as i32,
        screen.top,
        screen.right,
        (top + ey).min(bottom) as i32,
    );
    let bl = Rect::new(
        screen.left,
        (bottom - ey).max(top) as i32,
        (left + ex).min(right) as i32,
        screen.bottom,
    );
    let br = Rect::new(
        (right - ex).max(left) as i32,
        (bottom - ey).max(top) as i32,
        screen.right,
        screen.bottom,
    );

    [tl, tr, bl, br]
}

#[inline]
fn corner_theme_rgb(
    theme: WinterTheme,
    dx: f64,
    dy: f64,
    theta: f64,
    r_norm: f64,
    vein_strength: f64,
    glint_hash: u64,
) -> ([f64; 3], [f64; 3]) {
    match theme {
        WinterTheme::ClassicFrost => ([214.0, 238.0, 255.0], [248.0, 253.0, 255.0]),
        WinterTheme::ArcticAurora => {
            let aurora = 0.5 + 0.5 * (theta * 2.5 + r_norm * 3.2).sin();
            let mist = lerp_rgb([148.0, 236.0, 224.0], [164.0, 246.0, 206.0], aurora);
            (mist, [220.0, 255.0, 246.0])
        }
        WinterTheme::MoonlitSilver => ([194.0, 212.0, 242.0], [242.0, 248.0, 255.0]),
        WinterTheme::CozyHearth => ([250.0, 228.0, 198.0], [255.0, 247.0, 232.0]),
        WinterTheme::HolidaySparkle => {
            let mist = [220.0, 238.0, 255.0];
            let wave = (dx * 0.37 + dy * 0.53).sin() * (dx * 0.29 - dy * 0.41).cos();
            let vein = if vein_strength > 0.22 && wave > 0.62 {
                if (glint_hash & 1) == 0 {
                    [255.0, 222.0, 146.0] // warm gold crystal glint
                } else {
                    [255.0, 194.0, 216.0] // soft rose crystal glint
                }
            } else {
                [250.0, 253.0, 255.0]
            };
            (mist, vein)
        }
    }
}

/// Renders delicate fern-crystal frost filigree and translucent frosted-glass glow strictly
/// inside the four corner rectangles returned by [`corner_frost_rects`].
pub fn draw_corner_frost(
    target: &mut BgraTarget<'_>,
    intensity: f32,
    ui_scale: f32,
    theme: WinterTheme,
) {
    if !intensity.is_finite() || !ui_scale.is_finite() || intensity <= 0.005 {
        return;
    }
    let Some((target_w, target_h)) = validate_target(target) else {
        return;
    };

    let rects = corner_frost_rects(target.screen, intensity, ui_scale);
    let scale = f64::from(ui_scale).clamp(0.75, 2.5);
    let t = f64::from(intensity).clamp(0.0, 1.0);
    let screen_left = i64::from(target.screen.left);
    let screen_top = i64::from(target.screen.top);
    let w_f = f64::from(target_w);
    let h_f = f64::from(target_h);

    const VEIN_COUNT: usize = 6;
    const ANGLE_SPAN: f64 = std::f64::consts::FRAC_PI_2 - 0.22;

    for (corner_idx, rect) in rects.iter().enumerate() {
        if rect.is_empty() {
            continue;
        }
        let ex = f64::from(rect.width());
        let ey = f64::from(rect.height());
        if ex <= 0.0 || ey <= 0.0 {
            continue;
        }

        let lx0 = (i64::from(rect.left) - screen_left).clamp(0, i64::from(target_w)) as i32;
        let lx1 = (i64::from(rect.right) - screen_left).clamp(0, i64::from(target_w)) as i32;
        let ly0 = (i64::from(rect.top) - screen_top).clamp(0, i64::from(target_h)) as i32;
        let ly1 = (i64::from(rect.bottom) - screen_top).clamp(0, i64::from(target_h)) as i32;
        if lx1 <= lx0 || ly1 <= ly0 {
            continue;
        }

        let corner_phase = (corner_idx as f64) * 0.13;

        for ly in ly0..ly1 {
            let local_py = f64::from(ly) + 0.5;
            let dy = match corner_idx {
                0 | 1 => local_py,
                _ => h_f - local_py,
            };
            let v = (dy / ey).clamp(0.0, 1.0);
            let row_offset = (ly as usize) * target.stride;

            for lx in lx0..lx1 {
                let local_px = f64::from(lx) + 0.5;
                let dx = match corner_idx {
                    0 | 2 => local_px,
                    _ => w_f - local_px,
                };
                let u = (dx / ex).clamp(0.0, 1.0);

                // Smooth radial falloff vanishes strictly before u == 1.0 or v == 1.0.
                let r_norm = (u * u + v * v).sqrt();
                if r_norm >= 1.0 {
                    continue;
                }
                let radial_fade = (1.0 - r_norm).clamp(0.0, 1.0);

                let mist_base = radial_fade.powf(2.0) * 0.34;
                let edge_rim = ((1.0 - u).powf(4.0) + (1.0 - v).powf(4.0)).min(1.0)
                    * radial_fade.powf(1.25)
                    * 0.16;
                let shimmer = 0.86
                    + 0.14
                        * (dx * 0.085 / scale + dy * 0.062 / scale).sin()
                        * (dx * 0.048 / scale - dy * 0.095 / scale).cos();
                let mist = (mist_base + edge_rim) * shimmer;

                let r_px = dx.hypot(dy);
                let theta = dy.atan2(dx);
                let mut filigree = 0.0_f64;

                for k in 0..VEIN_COUNT {
                    let base_angle = 0.11 + (k as f64) * (ANGLE_SPAN / ((VEIN_COUNT - 1) as f64));
                    let sway_angle = base_angle
                        + 0.045 * ((r_px / (28.0 * scale)) + corner_phase + (k as f64) * 1.1).sin();
                    let d_theta = (theta - sway_angle).abs();
                    if d_theta >= 0.42 {
                        continue;
                    }

                    let perp = r_px * d_theta.sin();
                    let along = r_px * d_theta.cos();

                    let stem_w = (1.25 - 0.45 * r_norm) * scale;
                    let stem = (1.0 - (perp / stem_w).clamp(0.0, 1.0)).powf(2.2);

                    let frond_period = (8.8 + ((k & 1) as f64) * 1.6) * scale;
                    let q = along - perp * 0.92;
                    let phase = (q / frond_period).rem_euclid(1.0);
                    let rib_dist = (phase - 0.5).abs() * frond_period;
                    let frond_reach = (15.5 * scale) * (1.0 - 0.55 * r_norm);
                    let frond_rib = (1.0 - (rib_dist / (1.10 * scale)).clamp(0.0, 1.0)).powf(2.4);
                    let frond_env = (1.0 - (perp / frond_reach).clamp(0.0, 1.0)).powf(1.2)
                        * (perp / (1.0 * scale)).clamp(0.0, 1.0);
                    let frond = frond_rib * frond_env * 0.85;

                    let vein_len_limit = if k.is_multiple_of(2) { 0.96 } else { 0.78 };
                    let vein_fade = ((vein_len_limit - r_norm) / vein_len_limit)
                        .clamp(0.0, 1.0)
                        .powf(1.15);

                    filigree = filigree.max(stem.max(frond) * vein_fade);
                }

                if r_norm < 0.55 {
                    let needle = (theta * 16.0 + corner_phase).cos().abs().powf(10.0)
                        * (1.0 - r_norm / 0.55).clamp(0.0, 1.0).powf(1.5)
                        * 0.42;
                    filigree = filigree.max(needle);
                }

                let vein_strength = filigree * radial_fade.powf(0.65);
                let alpha_f = (mist + vein_strength * 0.62).clamp(0.0, 0.92) * t;
                let src_a = (alpha_f * 255.0).round().clamp(0.0, 255.0) as u8;
                if src_a == 0 {
                    continue;
                }

                let glint_hash = (lx as u64).wrapping_mul(0x9E37_79B9) ^ (ly as u64);
                let (mist_rgb, vein_rgb) =
                    corner_theme_rgb(theme, dx, dy, theta, r_norm, vein_strength, glint_hash);
                let crystal_mix = (vein_strength / (mist + vein_strength + 1e-4)).clamp(0.0, 1.0);
                let rgb = lerp_rgb(mist_rgb, vein_rgb, crystal_mix);

                let r = rgb[0].round().clamp(0.0, 255.0) as u8;
                let g = rgb[1].round().clamp(0.0, 255.0) as u8;
                let b = rgb[2].round().clamp(0.0, 255.0) as u8;

                let offset = row_offset + (lx as usize) * 4;
                blend_premul_bgra(&mut target.bytes[offset..offset + 4], b, g, r, src_a);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{corner_frost_rects, draw_corner_frost};
    use wf_core::{BgraTarget, Rect, WinterTheme};

    fn assert_premul_invariant(bytes: &[u8]) {
        for px in bytes.as_chunks::<4>().0 {
            let [b, g, r, a] = [px[0], px[1], px[2], px[3]];
            assert!(
                b <= a && g <= a && r <= a,
                "premultiplied invariant violated: BGRA=({b}, {g}, {r}, {a})"
            );
        }
    }

    #[test]
    fn corner_frost_leaves_center_completely_clear_and_preserves_premul() {
        let screen = Rect::new(0, 0, 640, 360);
        let stride = 640 * 4;
        let mut bytes = vec![0u8; 360 * stride];

        let rects = corner_frost_rects(screen, 0.8, 1.0);
        let total_area: i64 = rects
            .iter()
            .map(|r| i64::from(r.width()) * i64::from(r.height()))
            .sum();
        let screen_area = i64::from(screen.width()) * i64::from(screen.height());
        assert!(
            total_area * 100 <= screen_area * 20,
            "corner frost area ({total_area}) must leave >= 80% of screen ({screen_area}) clear"
        );

        draw_corner_frost(
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut bytes,
            },
            0.8,
            1.0,
            WinterTheme::ClassicFrost,
        );

        assert_premul_invariant(&bytes);

        // Center pixel stays crystal clear (alpha == 0).
        let center_off = 180 * stride + 320 * 4;
        assert_eq!(bytes[center_off + 3], 0);

        // Pixels near each of the four corners are rendered.
        assert!(bytes[2 * stride + 2 * 4 + 3] > 0);
        assert!(bytes[2 * stride + 637 * 4 + 3] > 0);
        assert!(bytes[357 * stride + 2 * 4 + 3] > 0);
        assert!(bytes[357 * stride + 637 * 4 + 3] > 0);

        // Every pixel outside the four corner rects remains strictly transparent.
        for y in 0..360i32 {
            for x in 0..640i32 {
                if !rects.iter().any(|r| r.contains(x, y)) {
                    let a = bytes[(y as usize) * stride + (x as usize) * 4 + 3];
                    assert_eq!(
                        a, 0,
                        "unexpected non-zero alpha outside corners at ({x}, {y})"
                    );
                }
            }
        }
    }

    #[test]
    fn zero_and_invalid_intensity_perform_zero_writes() {
        let screen = Rect::new(0, 0, 64, 64);
        let stride = 64 * 4;
        let mut bytes = vec![0x42u8; 64 * stride];

        for &(intensity, scale) in &[
            (0.0_f32, 1.0_f32),
            (0.005_f32, 1.0_f32),
            (-0.5_f32, 1.0_f32),
            (f32::NAN, 1.0_f32),
            (0.5_f32, f32::INFINITY),
        ] {
            assert!(
                corner_frost_rects(screen, intensity, scale)
                    .iter()
                    .all(|r| r.is_empty())
            );
            draw_corner_frost(
                &mut BgraTarget {
                    screen,
                    stride,
                    bytes: &mut bytes,
                },
                intensity,
                scale,
                WinterTheme::ClassicFrost,
            );
        }

        assert!(bytes.iter().all(|&b| b == 0x42));
    }

    #[test]
    fn negative_origin_and_row_padding_remain_safe() {
        let screen = Rect::new(-1920, -1080, -1600, -900); // 320x180
        let w = screen.width() as usize;
        let h = screen.height() as usize;
        let stride = w * 4 + 16;
        let mut bytes = vec![0x5Au8; h * stride];
        for y in 0..h {
            bytes[y * stride..y * stride + w * 4].fill(0);
        }

        draw_corner_frost(
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut bytes,
            },
            0.65,
            1.5,
            WinterTheme::ArcticAurora,
        );

        for y in 0..h {
            let pad_start = y * stride + w * 4;
            assert!(bytes[pad_start..pad_start + 16].iter().all(|&b| b == 0x5A));
            assert_premul_invariant(&bytes[y * stride..pad_start]);
        }

        // Center remains clear; corners are populated.
        assert_eq!(bytes[90 * stride + 160 * 4 + 3], 0);
        assert!(bytes[3 * stride + 3 * 4 + 3] > 0);
        assert!(bytes[(h - 4) * stride + (w - 4) * 4 + 3] > 0);

        // Invalid undersized buffer fails closed.
        let mut tiny = [0xAAu8; 4];
        draw_corner_frost(
            &mut BgraTarget {
                screen: Rect::new(0, 0, 1, 2),
                stride: usize::MAX / 2 + 1,
                bytes: &mut tiny,
            },
            0.7,
            1.0,
            WinterTheme::ClassicFrost,
        );
        assert_eq!(tiny, [0xAA; 4]);
    }

    #[test]
    fn all_winter_themes_produce_distinct_corner_frost_tints() {
        let screen = Rect::new(0, 0, 200, 200);
        let stride = 200 * 4;
        let mut renders = Vec::with_capacity(WinterTheme::ALL.len());

        for theme in WinterTheme::ALL {
            let mut bytes = vec![0u8; 200 * stride];
            draw_corner_frost(
                &mut BgraTarget {
                    screen,
                    stride,
                    bytes: &mut bytes,
                },
                0.75,
                1.0,
                theme,
            );
            assert_premul_invariant(&bytes);
            assert!(bytes[4 * stride + 4 * 4 + 3] > 0);
            renders.push(bytes);
        }

        for i in 0..renders.len() {
            for j in (i + 1)..renders.len() {
                assert_ne!(
                    renders[i],
                    renders[j],
                    "themes {:?} and {:?} must produce distinct frost renders",
                    WinterTheme::ALL[i],
                    WinterTheme::ALL[j]
                );
            }
        }
    }
}
