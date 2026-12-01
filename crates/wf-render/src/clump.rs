//! Rotated and stretched falling cascade snow-clump rasterizer.

use crate::blend_premul_bgra;
use crate::sprites::{SPRITE_COUNT, sample_sprite_bilinear, shared_sprites};
use wf_core::{BgraTarget, CascadeClump};

const COLOR_CENTER: [f64; 3] = [255.0, 255.0, 255.0];
const COLOR_UPPER_ICE: [f64; 3] = [246.0, 250.0, 255.0];
const COLOR_UNDERSIDE_ICE: [f64; 3] = [170.0, 204.0, 238.0];
const COLOR_OUTER_SHADOW: [f64; 3] = [96.0, 134.0, 186.0];

#[inline]
fn clump_grid_hash(seed: u64, gx: i64, gy: i64) -> f64 {
    let mut z = seed
        ^ (gx as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (gy as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    ((z & 0xFFFF) as f64 / 65_535.0) * 2.0 - 1.0
}

#[inline]
fn clump_value_noise(seed: u64, x: f64, y: f64) -> f64 {
    let gx = x.floor() as i64;
    let gy = y.floor() as i64;
    let fx = x - (gx as f64);
    let fy = y - (gy as f64);
    let sx = fx * fx * (3.0 - 2.0 * fx);
    let sy = fy * fy * (3.0 - 2.0 * fy);
    let v00 = clump_grid_hash(seed, gx, gy);
    let v10 = clump_grid_hash(seed, gx + 1, gy);
    let v01 = clump_grid_hash(seed, gx, gy + 1);
    let v11 = clump_grid_hash(seed, gx + 1, gy + 1);
    let top = v00 + (v10 - v00) * sx;
    let bot = v01 + (v11 - v01) * sx;
    top + (bot - top) * sy
}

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
    let width = usize::try_from(target.screen.width()).ok()?;
    let height = usize::try_from(target.screen.height()).ok()?;
    let row_bytes = width.checked_mul(4)?;
    let required_bytes = height.checked_mul(target.stride)?;
    if target.stride < row_bytes || target.bytes.len() < required_bytes {
        return None;
    }
    Some((target.screen.width(), target.screen.height()))
}

/// Renders a soft rotated and elongated falling snow clump clipped to `target.screen`.
///
/// Guards all non-finite or degenerate inputs, samples the indexed procedural sprite
/// inside the oriented ellipse, and shades from a bright white core to a cool icy underside.
pub fn draw_cascade_clump(clump: &CascadeClump, target: &mut BgraTarget<'_>) {
    if !clump.x.is_finite()
        || !clump.y.is_finite()
        || !clump.radius.is_finite()
        || !clump.angle_rad.is_finite()
        || !clump.stretch.is_finite()
        || clump.alpha == 0
        || clump.radius <= 0.0
        || clump.stretch <= 0.0
    {
        return;
    }
    let Some((target_w, target_h)) = validate_target(target) else {
        return;
    };

    let local_cx = f64::from(clump.x) - f64::from(target.screen.left);
    let local_cy = f64::from(clump.y) - f64::from(target.screen.top);
    let r = f64::from(clump.radius).max(0.5);
    let stretch = f64::from(clump.stretch).clamp(0.1, 8.0);
    let rx = r * stretch;
    let ry = r;

    let angle = f64::from(clump.angle_rad);
    let cos_a = angle.cos();
    let sin_a = angle.sin();

    // Conservative rotated AABB half-extents.
    let half_w = (rx * cos_a).abs() + (ry * sin_a).abs();
    let half_h = (rx * sin_a).abs() + (ry * cos_a).abs();

    let cx0 = (local_cx - half_w).floor().clamp(0.0, f64::from(target_w)) as i32;
    let cy0 = (local_cy - half_h).floor().clamp(0.0, f64::from(target_h)) as i32;
    let cx1 = (local_cx + half_w).ceil().clamp(0.0, f64::from(target_w)) as i32;
    let cy1 = (local_cy + half_h).ceil().clamp(0.0, f64::from(target_h)) as i32;
    if cx1 <= cx0 || cy1 <= cy0 {
        return;
    }

    let sprites = shared_sprites();
    let sprite = &sprites[(clump.sprite as usize) % SPRITE_COUNT];
    let inv_rx = 1.0 / rx;
    let inv_ry = 1.0 / ry;
    let inv_half_h = 1.0 / half_h.max(1.0);
    let clump_alpha = f64::from(clump.alpha);

    for ly in cy0..cy1 {
        let dy = (f64::from(ly) + 0.5) - local_cy;
        let underside = (dy * inv_half_h * 0.5 + 0.5).clamp(0.0, 1.0);
        let row_offset = (ly as usize) * target.stride;

        for lx in cx0..cx1 {
            let dx = (f64::from(lx) + 0.5) - local_cx;
            let lx_rot = dx * cos_a + dy * sin_a;
            let ly_rot = -dx * sin_a + dy * cos_a;

            let nx = lx_rot * inv_rx;
            let ny = ly_rot * inv_ry;
            let d2 = nx * nx + ny * ny;
            if d2 >= 1.0 {
                continue;
            }

            let u = 0.5 + 0.5 * nx;
            let v = 0.5 + 0.5 * ny;
            if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
                continue;
            }

            let theta = ny.atan2(nx);
            let lobe_phase = f64::from(clump.sprite) * 1.35 + f64::from(clump.angle_rad) * 0.5;
            let lobe_wave =
                0.70 * (3.0 * theta + lobe_phase).cos() + 0.30 * (5.0 * theta - lobe_phase).sin();
            let lobe_mask = (0.80 + 0.20 * lobe_wave).clamp(0.55, 1.0);

            let radial_lobe = 1.0 - (1.0 - lobe_mask) * d2.sqrt().clamp(0.0, 1.0);
            let sprite_a = sample_sprite_bilinear(sprite, u as f32, v as f32);
            let sprite_f = f64::from(sprite_a) / 255.0;
            let radial_puff = (1.0 - d2).powf(1.25);
            let edge_feather = (1.0 - d2 * d2).clamp(0.0, 1.0).powf(1.15);
            let mask_f =
                ((sprite_f * 0.58 + radial_puff * 0.62).min(1.0) * edge_feather * radial_lobe)
                    .clamp(0.0, 1.0);

            let d = d2.sqrt().clamp(0.0, 1.0);
            let rim_band = (1.0 - ((d - 0.80).abs() / 0.20).clamp(0.0, 1.0))
                * (0.12 + 0.48 * underside)
                * radial_lobe;
            let combined_f = mask_f.max(rim_band).clamp(0.0, 1.0);

            let src_a = (combined_f * clump_alpha).round().clamp(0.0, 255.0) as u8;
            if src_a == 0 {
                continue;
            }

            let fluff = clump_value_noise(
                0xC10B ^ u64::from(clump.sprite),
                nx * 4.5 + 8.0,
                ny * 4.5 + 8.0,
            );
            let rim_t = (d * d * (3.0 - 2.0 * d)) * (0.76 + 0.24 * underside);
            let rim_rgb = lerp_rgb(COLOR_UPPER_ICE, COLOR_UNDERSIDE_ICE, underside);
            let outer_t = ((d - 0.56) / 0.36).clamp(0.0, 1.0) * (0.08 + 0.92 * underside);
            let edge_rgb = lerp_rgb(rim_rgb, COLOR_OUTER_SHADOW, outer_t);
            let mut rgb = lerp_rgb(COLOR_CENTER, edge_rgb, rim_t);
            let fluff_amp = 9.0 * (1.0 - d * 0.6);
            rgb[0] += fluff * fluff_amp;
            rgb[1] += fluff * fluff_amp * 0.72;
            rgb[2] += fluff * fluff_amp * 0.35;

            let r_u8 = rgb[0].round().clamp(0.0, 255.0) as u8;
            let g_u8 = rgb[1].round().clamp(0.0, 255.0) as u8;
            let b_u8 = rgb[2].round().clamp(0.0, 255.0) as u8;

            let offset = row_offset + (lx as usize) * 4;
            blend_premul_bgra(
                &mut target.bytes[offset..offset + 4],
                b_u8,
                g_u8,
                r_u8,
                src_a,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::draw_cascade_clump;
    use wf_core::{BgraTarget, CascadeClump, Rect};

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
    fn stretched_and_rotated_clump_orients_and_preserves_premul_invariant() {
        let screen = Rect::new(0, 0, 64, 64);
        let stride = 64 * 4;
        let mut horizontal = vec![0u8; 64 * stride];
        let mut vertical = vec![0u8; 64 * stride];

        let clump_h = CascadeClump {
            x: 32.0,
            y: 32.0,
            radius: 6.0,
            angle_rad: 0.0,
            stretch: 2.5,
            alpha: 240,
            sprite: 6,
        };
        let clump_v = CascadeClump {
            angle_rad: std::f32::consts::FRAC_PI_2,
            ..clump_h
        };

        draw_cascade_clump(
            &clump_h,
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut horizontal,
            },
        );
        draw_cascade_clump(
            &clump_v,
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut vertical,
            },
        );

        assert_premul_invariant(&horizontal);
        assert_premul_invariant(&vertical);

        // Horizontal stretch reaches x=44, y=32 while staying clear at x=32, y=44.
        assert!(horizontal[32 * stride + 44 * 4 + 3] > 0);
        assert_eq!(horizontal[44 * stride + 32 * 4 + 3], 0);

        // 90-degree rotated stretch reaches x=32, y=44 while staying clear at x=44, y=32.
        assert!(vertical[44 * stride + 32 * 4 + 3] > 0);
        assert_eq!(vertical[32 * stride + 44 * 4 + 3], 0);
    }

    #[test]
    fn clump_has_bright_center_and_cool_icy_underside() {
        let screen = Rect::new(0, 0, 64, 64);
        let stride = 64 * 4;
        let mut bytes = vec![0u8; 64 * stride];

        let clump = CascadeClump {
            x: 32.0,
            y: 32.0,
            radius: 10.0,
            angle_rad: 0.25,
            stretch: 1.4,
            alpha: 255,
            sprite: 0,
        };
        draw_cascade_clump(
            &clump,
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut bytes,
            },
        );

        assert_premul_invariant(&bytes);
        let center = &bytes[32 * stride + 32 * 4..32 * stride + 32 * 4 + 4];
        let underside = &bytes[40 * stride + 32 * 4..40 * stride + 32 * 4 + 4];
        assert!(center[3] > 200);
        assert!(underside[3] > 0);
        // Cool icy underside shifts toward blue (B > G > R).
        assert!(
            underside[0] > underside[1] && underside[1] > underside[2],
            "expected cool underside BGRA={:?}",
            underside
        );
    }

    #[test]
    fn non_finite_extreme_and_padded_targets_are_safe() {
        let screen = Rect::new(-200, -200, -168, -168); // 32x32
        let stride = 32 * 4 + 12;
        let mut bytes = vec![0x66u8; 32 * stride];
        for y in 0..32 {
            let start = y * stride;
            bytes[start..start + 32 * 4].fill(0);
        }

        let cases = [
            CascadeClump {
                x: f32::NAN,
                y: -184.0,
                radius: 6.0,
                angle_rad: 0.0,
                stretch: 1.5,
                alpha: 255,
                sprite: 0,
            },
            CascadeClump {
                x: -184.0,
                y: f32::INFINITY,
                radius: 6.0,
                angle_rad: 0.0,
                stretch: 1.5,
                alpha: 255,
                sprite: 1,
            },
            CascadeClump {
                x: -184.0,
                y: -184.0,
                radius: 6.0,
                angle_rad: f32::NEG_INFINITY,
                stretch: 1.5,
                alpha: 255,
                sprite: 2,
            },
            CascadeClump {
                x: -184.0,
                y: -184.0,
                radius: 6.0,
                angle_rad: 0.0,
                stretch: f32::NAN,
                alpha: 255,
                sprite: 3,
            },
            CascadeClump {
                x: -184.0,
                y: -184.0,
                radius: -3.0,
                angle_rad: 0.0,
                stretch: 1.5,
                alpha: 255,
                sprite: 4,
            },
            CascadeClump {
                x: -184.0,
                y: -184.0,
                radius: 6.0,
                angle_rad: 0.0,
                stretch: 0.0,
                alpha: 255,
                sprite: 5,
            },
            // Off-screen clump
            CascadeClump {
                x: 500.0,
                y: 500.0,
                radius: 8.0,
                angle_rad: 0.4,
                stretch: 2.0,
                alpha: 255,
                sprite: 7,
            },
        ];

        for clump in &cases {
            draw_cascade_clump(
                clump,
                &mut BgraTarget {
                    screen,
                    stride,
                    bytes: &mut bytes,
                },
            );
        }

        for y in 0..32 {
            let pad_start = y * stride + 32 * 4;
            assert!(bytes[pad_start..pad_start + 12].iter().all(|&b| b == 0x66));
            assert!(bytes[y * stride..pad_start].iter().all(|&b| b == 0));
        }

        // Clipped partial overlap at negative-origin monitor edge renders safely without touching padding.
        let edge_clump = CascadeClump {
            x: -201.0,
            y: -184.0,
            radius: 5.0,
            angle_rad: 0.3,
            stretch: 1.8,
            alpha: 220,
            sprite: 7,
        };
        draw_cascade_clump(
            &edge_clump,
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut bytes,
            },
        );
        for y in 0..32 {
            let pad_start = y * stride + 32 * 4;
            assert!(bytes[pad_start..pad_start + 12].iter().all(|&b| b == 0x66));
            assert_premul_invariant(&bytes[y * stride..pad_start]);
        }
        assert!(bytes[16 * stride + 3] > 0);
    }

    #[test]
    fn cascade_clump_remains_legible_when_composited_over_pure_white() {
        let screen = Rect::new(0, 0, 64, 64);
        let stride = 64 * 4;
        let mut bytes = vec![0u8; 64 * stride];

        let clump = CascadeClump {
            x: 32.0,
            y: 32.0,
            radius: 10.0,
            angle_rad: 0.25,
            stretch: 1.5,
            alpha: 220,
            sprite: 6,
        };
        draw_cascade_clump(
            &clump,
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut bytes,
            },
        );
        assert_premul_invariant(&bytes);

        let center = &bytes[32 * stride + 32 * 4..32 * stride + 32 * 4 + 4];
        assert!(center[3] > 200);
        // Center remains near-white (premultiplied R >= A - 10).
        assert!(
            center[2] >= center[3].saturating_sub(10),
            "expected near-white clump center, got BGRA={:?}",
            center
        );

        let min_r_over_white = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[3] > 0)
            .map(|px| {
                let r_pre = u16::from(px[2]);
                let bg = (255u16 * u16::from(255u8.saturating_sub(px[3])) + 127) / 255;
                r_pre.saturating_add(bg).min(255) as u8
            })
            .min()
            .unwrap_or(255);
        assert!(
            min_r_over_white <= 218,
            "expected readable perimeter contrast over #FFFFFF for CascadeClump, got min_r={min_r_over_white}"
        );
    }
}
