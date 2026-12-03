//! Procedural crystalline icicle and falling ice-shard rasterizers.

use wf_core::{BgraTarget, FallingShard, Icicle, WinterTheme};

use crate::blend_premul_bgra;

/// Validates `target` dimensions, stride, and backing slice length.
#[inline]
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

#[inline]
fn icicle_facet_colors(theme: WinterTheme, shadow_t: f64, tip_glint: f64) -> ([f64; 3], [f64; 3]) {
    match theme {
        WinterTheme::ClassicFrost => (
            [
                224.0 - 58.0 * shadow_t,
                242.0 - 38.0 * shadow_t,
                255.0 - 16.0 * shadow_t,
            ],
            [255.0, 255.0, 255.0],
        ),
        WinterTheme::ArcticAurora => (
            [
                166.0 - 66.0 * shadow_t,
                242.0 - 38.0 * shadow_t,
                240.0 - 24.0 * shadow_t,
            ],
            [234.0, 255.0, 250.0],
        ),
        WinterTheme::MoonlitSilver => (
            [
                204.0 - 68.0 * shadow_t,
                220.0 - 52.0 * shadow_t,
                248.0 - 22.0 * shadow_t,
            ],
            [250.0, 252.0, 255.0],
        ),
        WinterTheme::CozyHearth => (
            [
                246.0 - 42.0 * shadow_t,
                228.0 - 56.0 * shadow_t,
                206.0 - 68.0 * shadow_t,
            ],
            [255.0, 248.0, 232.0],
        ),
        WinterTheme::HolidaySparkle => {
            let warm = (tip_glint * 1.1).clamp(0.0, 1.0);
            let spec = [255.0, 246.0 - 8.0 * warm, 236.0 - 42.0 * warm];
            (
                [
                    206.0 - 70.0 * shadow_t,
                    236.0 - 44.0 * shadow_t,
                    255.0 - 14.0 * shadow_t,
                ],
                spec,
            )
        }
    }
}

/// Rasterizes a stationary faceted crystalline icicle hanging below `icicle.root_y`
/// using [`WinterTheme::ClassicFrost`].
///
/// The icicle tapers from `icicle.root_width` at `icicle.root_y` down to a ~1 px tip at
/// `icicle.root_y + icicle.length`, with a cool cyan-white translucent body, a bright
/// left-facet specular ridge, and an animated tip droplet glint driven by `glint_phase_rad`.
pub fn draw_icicle(icicle: &Icicle, target: &mut BgraTarget<'_>) {
    draw_icicle_with_theme(icicle, WinterTheme::ClassicFrost, target);
}

/// Rasterizes a stationary faceted crystalline icicle hanging below `icicle.root_y`
/// with prism shading matched to `theme`.
pub fn draw_icicle_with_theme(icicle: &Icicle, theme: WinterTheme, target: &mut BgraTarget<'_>) {
    let Some((target_w, target_h)) = validate_target(target) else {
        return;
    };
    if icicle.alpha == 0
        || !icicle.x.is_finite()
        || !icicle.length.is_finite()
        || !icicle.root_width.is_finite()
        || !icicle.glint_phase_rad.is_finite()
        || icicle.length <= 0.0
        || icicle.root_width <= 0.0
    {
        return;
    }

    let screen_left = f64::from(target.screen.left);
    let screen_top = f64::from(target.screen.top);
    let local_cx = f64::from(icicle.x) - screen_left;
    let local_top = f64::from(icicle.root_y) - screen_top;
    let len = f64::from(icicle.length);
    let local_bottom = local_top + len;

    let root_half = (f64::from(icicle.root_width) * 0.5).max(0.5);
    let tip_half = 0.5_f64.min(root_half);
    let max_half = root_half * 1.08 + 1.5;

    if local_bottom <= 0.0
        || local_top >= f64::from(target_h)
        || local_cx + max_half <= 0.0
        || local_cx - max_half >= f64::from(target_w)
    {
        return;
    }

    let x0 = (local_cx - max_half)
        .floor()
        .clamp(0.0, f64::from(target_w)) as i32;
    let x1 = (local_cx + max_half).ceil().clamp(0.0, f64::from(target_w)) as i32;
    let y0 = local_top.floor().clamp(0.0, f64::from(target_h)) as i32;
    let y1 = local_bottom.ceil().clamp(0.0, f64::from(target_h)) as i32;
    if x1 <= x0 || y1 <= y0 {
        return;
    }

    let glint_wave = 0.5 + 0.5 * f64::from(icicle.glint_phase_rad).sin();
    let glint_pulse = glint_wave.powf(2.4);
    let ring_phase = ((icicle.owner.0 ^ u64::from(icicle.root_width.to_bits())) & 0xFF) as f64
        * (std::f64::consts::TAU / 256.0);
    let tip_y = local_bottom - (1.0_f64).min(len * 0.25);
    let tip_radius = 1.45_f64;
    let alpha_scale = f64::from(icicle.alpha) / 255.0;

    for ly in y0..y1 {
        let py = f64::from(ly) + 0.5;
        let top_cov = (py - local_top + 0.5).clamp(0.0, 1.0);
        let bot_cov = (local_bottom - py + 0.5).clamp(0.0, 1.0);
        let v_cov = top_cov * bot_cov;
        if v_cov <= 0.0 {
            continue;
        }

        let t = ((py - local_top) / len).clamp(0.0, 1.0);
        // Subtle frozen root meniscus collar + two-harmonic organic drip-ring modulation.
        let root_collar = if t < 0.15 {
            1.0 + 0.075 * (1.0 - t / 0.15).powi(2)
        } else {
            1.0
        };
        let drip_mod = 1.0
            + (0.048 * (t * std::f64::consts::PI * 5.0 + ring_phase).sin()
                + 0.025 * (t * std::f64::consts::PI * 9.0 - ring_phase * 1.3).cos())
                * (1.0 - t)
                * (t / 0.22).min(1.0);
        let width_mod = (drip_mod * root_collar).clamp(0.93, 1.08);
        let hw = (tip_half + (root_half - tip_half) * (1.0 - t).powf(0.86)) * width_mod;
        let root_frost = if t < 0.14 {
            (1.0 - t / 0.14).powi(2) * 0.45
        } else {
            0.0
        };
        let row_offset = (ly as usize) * target.stride;
        let dy_tip = py - tip_y;
        let in_tip_band = dy_tip.abs() < tip_radius;
        let tip_half = if in_tip_band {
            (tip_radius * tip_radius - dy_tip * dy_tip).max(0.0).sqrt()
        } else {
            0.0
        };
        let row_half = (hw + 0.5).max(tip_half);
        let row_x0 = (local_cx - row_half)
            .floor()
            .clamp(f64::from(x0), f64::from(x1)) as i32;
        let row_x1 = (local_cx + row_half)
            .ceil()
            .clamp(f64::from(x0), f64::from(x1)) as i32;
        let base_glass_opacity = 0.34 + 0.16 * (1.0 - t);
        let ring_wave = 0.5 + 0.5 * (t * std::f64::consts::PI * 7.0 + ring_phase).sin();
        let freeze_ring = ring_wave * ring_wave * ring_wave * 0.18 * (1.0 - t);

        for lx in row_x0..row_x1 {
            let px = f64::from(lx) + 0.5;
            let dx = px - local_cx;
            let edge_cov = (hw - dx.abs() + 0.5).clamp(0.0, 1.0);
            let body_cov = edge_cov * v_cov;

            // Tip droplet glint (stays bounded by vertical icicle clip).
            let tip_glint = if in_tip_band && dx.abs() < tip_radius {
                let d_tip = (dx * dx + dy_tip * dy_tip).sqrt();
                (1.0 - d_tip / tip_radius).clamp(0.0, 1.0).powf(1.8)
                    * (0.18 + 0.82 * glint_pulse)
                    * v_cov
            } else {
                0.0
            };

            if body_cov <= 0.0 && tip_glint <= 0.0 {
                continue;
            }

            let u = (dx / hw.max(0.5)).clamp(-1.0, 1.0);

            // Multi-facet prism shading: crisp specular left ridge, themed translucent body, shadow right.
            let left_ridge = (-((u + 0.34) / 0.20).powi(2)).exp();
            let left_rim = (-((u + 0.84) / 0.14).powi(2)).exp() * 0.55;
            let right_refract = (-((u - 0.78) / 0.16).powi(2)).exp() * 0.40;
            let edge_refract = (-((u - 0.68) / 0.20).powi(2)).exp() * 0.14;
            let shadow_t = ((u + 0.15) / 1.15).clamp(0.0, 1.0);

            let ([base_r, base_g, base_b], [spec_r, spec_g, spec_b]) =
                icicle_facet_colors(theme, shadow_t, tip_glint);

            let spec =
                (left_ridge * 0.90 + left_rim + right_refract + tip_glint * 1.15 + root_frost)
                    .clamp(0.0, 1.0);
            let r = (base_r + (spec_r - base_r) * spec)
                .clamp(0.0, 255.0)
                .round() as u8;
            let g = (base_g + (spec_g - base_g) * spec)
                .clamp(0.0, 255.0)
                .round() as u8;
            let b = (base_b + (spec_b - base_b) * spec)
                .clamp(0.0, 255.0)
                .round() as u8;

            // Crystal-clear optical glass interior + bright freeze rings + crisp Fresnel specular edges.
            let body_opacity = (base_glass_opacity
                + left_ridge * 0.62
                + (left_rim + right_refract + edge_refract) * 0.56
                + shadow_t * 0.08
                + root_frost * 0.45
                + freeze_ring)
                .clamp(0.0, 0.98);
            let combined_cov =
                (body_cov * body_opacity).max(tip_glint * (0.45 + 0.55 * glint_pulse));
            let src_a = (combined_cov * alpha_scale * 255.0)
                .clamp(0.0, 255.0)
                .round() as u8;
            if src_a == 0 {
                continue;
            }

            let offset = row_offset + (lx as usize) * 4;
            blend_premul_bgra(&mut target.bytes[offset..offset + 4], b, g, r, src_a);
        }
    }
}

/// Rasterizes a rotating, fading broken ice shard sliver.
pub fn draw_falling_shard(shard: &FallingShard, target: &mut BgraTarget<'_>) {
    let Some((target_w, target_h)) = validate_target(target) else {
        return;
    };
    if shard.alpha == 0
        || !shard.x.is_finite()
        || !shard.y.is_finite()
        || !shard.length.is_finite()
        || !shard.width.is_finite()
        || !shard.angle_rad.is_finite()
        || shard.length <= 0.0
        || shard.width <= 0.0
    {
        return;
    }

    let screen_left = f64::from(target.screen.left);
    let screen_top = f64::from(target.screen.top);
    let local_cx = f64::from(shard.x) - screen_left;
    let local_cy = f64::from(shard.y) - screen_top;

    let half_len = (f64::from(shard.length) * 0.5).max(0.5);
    let half_wid = (f64::from(shard.width) * 0.5).max(0.5);
    let bound_r = (half_len * half_len + half_wid * half_wid).sqrt() + 1.5;

    if local_cx + bound_r <= 0.0
        || local_cx - bound_r >= f64::from(target_w)
        || local_cy + bound_r <= 0.0
        || local_cy - bound_r >= f64::from(target_h)
    {
        return;
    }

    let x0 = (local_cx - bound_r).floor().clamp(0.0, f64::from(target_w)) as i32;
    let x1 = (local_cx + bound_r).ceil().clamp(0.0, f64::from(target_w)) as i32;
    let y0 = (local_cy - bound_r).floor().clamp(0.0, f64::from(target_h)) as i32;
    let y1 = (local_cy + bound_r).ceil().clamp(0.0, f64::from(target_h)) as i32;
    if x1 <= x0 || y1 <= y0 {
        return;
    }

    let (sin_a, cos_a) = f64::from(shard.angle_rad).sin_cos();
    let alpha_scale = f64::from(shard.alpha) / 255.0;

    for ly in y0..y1 {
        let dy = (f64::from(ly) + 0.5) - local_cy;
        let row_offset = (ly as usize) * target.stride;

        for lx in x0..x1 {
            let dx = (f64::from(lx) + 0.5) - local_cx;

            // Rotate into shard-local coordinates where `angle_rad = 0` aligns length vertically.
            let v_perp = dx * cos_a + dy * sin_a;
            let u_along = -dx * sin_a + dy * cos_a;

            let along_cov = (half_len - u_along.abs() + 0.5).clamp(0.0, 1.0);
            if along_cov <= 0.0 {
                continue;
            }

            let t = (u_along / half_len).clamp(-1.0, 1.0);
            // Asymmetric faceted sliver: beveled snapped top (-1..-0.35), sharp tapered tip (-0.35..1).
            let profile = if t < -0.35 {
                0.35 + 0.65 * ((t + 1.0) / 0.65)
            } else {
                1.0 - 0.85 * ((t + 0.35) / 1.35)
            };
            let local_hw = (half_wid * profile).max(0.25);
            let perp_cov = (local_hw - v_perp.abs() + 0.5).clamp(0.0, 1.0);
            let cov = along_cov * perp_cov;
            if cov <= 0.0 {
                continue;
            }

            let u = (v_perp / local_hw).clamp(-1.0, 1.0);
            let ridge = (-((u + 0.30) / 0.25).powi(2)).exp();
            let shadow_t = ((u + 0.2) / 1.2).clamp(0.0, 1.0);

            let r = (200.0 - 52.0 * shadow_t + 55.0 * ridge)
                .clamp(0.0, 255.0)
                .round() as u8;
            let g = (238.0 - 26.0 * shadow_t + 17.0 * ridge)
                .clamp(0.0, 255.0)
                .round() as u8;
            let b = 255u8;

            let facet_opacity = 0.72 + 0.22 * ridge;
            let src_a = (cov * facet_opacity * alpha_scale * 255.0)
                .clamp(0.0, 255.0)
                .round() as u8;
            if src_a == 0 {
                continue;
            }

            let offset = row_offset + (lx as usize) * 4;
            blend_premul_bgra(&mut target.bytes[offset..offset + 4], b, g, r, src_a);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{draw_falling_shard, draw_icicle};
    use wf_core::{BgraTarget, FallingShard, Icicle, Rect, WindowId};

    fn assert_premul_invariant(bytes: &[u8]) {
        for px in bytes.as_chunks::<4>().0 {
            let [b, g, r, a] = [px[0], px[1], px[2], px[3]];
            assert!(
                b <= a && g <= a && r <= a,
                "premultiplied invariant violated: BGRA=({b}, {g}, {r}, {a})"
            );
        }
    }

    fn count_nonzero_in_row(bytes: &[u8], stride: usize, y: usize, width: usize) -> usize {
        let row = &bytes[y * stride..y * stride + width * 4];
        row.as_chunks::<4>().0.iter().filter(|px| px[3] > 0).count()
    }

    #[test]
    fn icicle_premul_invariant_and_taper_geometry() {
        let screen = Rect::new(0, 0, 64, 64);
        let stride = 64 * 4;
        let mut bytes = vec![0u8; 64 * stride];

        let icicle = Icicle {
            owner: WindowId(1),
            x: 32.5,
            root_y: 8,
            length: 36.0,
            root_width: 12.0,
            alpha: 230,
            glint_phase_rad: 1.5,
        };
        draw_icicle(
            &icicle,
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut bytes,
            },
        );

        assert_premul_invariant(&bytes);

        // Above root_y must remain transparent.
        assert_eq!(count_nonzero_in_row(&bytes, stride, 7, 64), 0);
        // Below root_y + length must remain transparent.
        assert_eq!(count_nonzero_in_row(&bytes, stride, 45, 64), 0);

        // Top of icicle is noticeably wider than near the tip.
        let top_span = count_nonzero_in_row(&bytes, stride, 9, 64);
        let mid_span = count_nonzero_in_row(&bytes, stride, 24, 64);
        let tip_span = count_nonzero_in_row(&bytes, stride, 43, 64);
        assert!(top_span >= 8, "expected wide top span, got {top_span}");
        assert!(
            mid_span < top_span,
            "expected taper: mid={mid_span}, top={top_span}"
        );
        assert!(
            (1..=3).contains(&tip_span),
            "expected narrow tip span, got {tip_span}"
        );

        // Left-facet specular highlight should be brighter (higher R/G) than right shadow facet.
        let sample_y = 14 * stride;
        let left_px = &bytes[sample_y + 30 * 4..sample_y + 30 * 4 + 4];
        let right_px = &bytes[sample_y + 34 * 4..sample_y + 34 * 4 + 4];
        assert!(
            left_px[2] > right_px[2] && left_px[3] > 0 && right_px[3] > 0,
            "expected left specular facet brighter than right facet: left={left_px:?}, right={right_px:?}"
        );
    }

    #[test]
    fn icicle_glint_phase_modulates_tip_brightness() {
        let screen = Rect::new(0, 0, 48, 48);
        let stride = 48 * 4;
        let mut dark_phase = vec![0u8; 48 * stride];
        let mut bright_phase = vec![0u8; 48 * stride];

        let base = Icicle {
            owner: WindowId(7),
            x: 24.5,
            root_y: 6,
            length: 28.0,
            root_width: 8.0,
            alpha: 240,
            glint_phase_rad: -std::f32::consts::FRAC_PI_2,
        };
        draw_icicle(
            &base,
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut dark_phase,
            },
        );

        let peak = Icicle {
            glint_phase_rad: std::f32::consts::FRAC_PI_2,
            ..base
        };
        draw_icicle(
            &peak,
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut bright_phase,
            },
        );

        assert_premul_invariant(&dark_phase);
        assert_premul_invariant(&bright_phase);

        // Tip region (y=31..34, x=23..26) should be strictly brighter/more opaque at peak phase.
        let tip_sum = |buf: &[u8]| -> u32 {
            let mut total = 0u32;
            for y in 31..34 {
                for x in 23..26 {
                    let off = y * stride + x * 4;
                    total += u32::from(buf[off])
                        + u32::from(buf[off + 1])
                        + u32::from(buf[off + 2])
                        + u32::from(buf[off + 3]);
                }
            }
            total
        };
        assert!(tip_sum(&bright_phase) > tip_sum(&dark_phase));
    }

    #[test]
    fn falling_shard_rotation_alpha_and_premul_invariant() {
        let screen = Rect::new(-100, -100, -36, -36); // 64x64 negative-origin monitor
        let stride = 64 * 4;
        let mut vertical = vec![0u8; 64 * stride];
        let mut horizontal = vec![0u8; 64 * stride];
        let mut faded = vec![0u8; 64 * stride];

        let shard_v = FallingShard {
            x: -68.0,
            y: -68.0,
            length: 18.0,
            width: 5.0,
            angle_rad: 0.0,
            alpha: 220,
        };
        draw_falling_shard(
            &shard_v,
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut vertical,
            },
        );

        let shard_h = FallingShard {
            angle_rad: std::f32::consts::FRAC_PI_2,
            ..shard_v
        };
        draw_falling_shard(
            &shard_h,
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut horizontal,
            },
        );

        let shard_faded = FallingShard {
            alpha: 60,
            ..shard_v
        };
        draw_falling_shard(
            &shard_faded,
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut faded,
            },
        );

        assert_premul_invariant(&vertical);
        assert_premul_invariant(&horizontal);
        assert_premul_invariant(&faded);
        assert_ne!(vertical, horizontal);

        let alpha_sum = |buf: &[u8]| -> u64 {
            buf.as_chunks::<4>()
                .0
                .iter()
                .map(|px| u64::from(px[3]))
                .sum()
        };
        assert!(alpha_sum(&vertical) > alpha_sum(&faded));
        assert!(alpha_sum(&faded) > 0);
    }

    #[test]
    fn non_finite_zero_offscreen_and_padding_safety() {
        let screen = Rect::new(0, 0, 32, 32);
        let stride = 32 * 4 + 12;
        let mut bytes = vec![0x5Au8; 32 * stride];
        // Clear active pixels to zero while leaving 12-byte row padding as 0x5A.
        for y in 0..32 {
            bytes[y * stride..y * stride + 32 * 4].fill(0);
        }

        let invalid_icicles = [
            Icicle {
                owner: WindowId(1),
                x: f32::NAN,
                root_y: 4,
                length: 10.0,
                root_width: 4.0,
                alpha: 255,
                glint_phase_rad: 0.0,
            },
            Icicle {
                owner: WindowId(2),
                x: 16.0,
                root_y: 4,
                length: f32::INFINITY,
                root_width: 4.0,
                alpha: 255,
                glint_phase_rad: 0.0,
            },
            Icicle {
                owner: WindowId(3),
                x: 16.0,
                root_y: 4,
                length: -5.0,
                root_width: 4.0,
                alpha: 255,
                glint_phase_rad: 0.0,
            },
            Icicle {
                owner: WindowId(4),
                x: 16.0,
                root_y: 4,
                length: 10.0,
                root_width: 0.0,
                alpha: 255,
                glint_phase_rad: 0.0,
            },
            Icicle {
                owner: WindowId(5),
                x: -50.0,
                root_y: 4,
                length: 10.0,
                root_width: 4.0,
                alpha: 255,
                glint_phase_rad: 0.0,
            },
        ];
        for icicle in &invalid_icicles {
            draw_icicle(
                icicle,
                &mut BgraTarget {
                    screen,
                    stride,
                    bytes: &mut bytes,
                },
            );
        }

        let invalid_shards = [
            FallingShard {
                x: 16.0,
                y: 16.0,
                length: 10.0,
                width: 4.0,
                angle_rad: f32::NAN,
                alpha: 200,
            },
            FallingShard {
                x: 16.0,
                y: 16.0,
                length: 10.0,
                width: -2.0,
                angle_rad: 0.0,
                alpha: 200,
            },
            FallingShard {
                x: 16.0,
                y: 16.0,
                length: 10.0,
                width: 4.0,
                angle_rad: 0.0,
                alpha: 0,
            },
            FallingShard {
                x: 200.0,
                y: 16.0,
                length: 10.0,
                width: 4.0,
                angle_rad: 0.0,
                alpha: 255,
            },
        ];
        for shard in &invalid_shards {
            draw_falling_shard(
                shard,
                &mut BgraTarget {
                    screen,
                    stride,
                    bytes: &mut bytes,
                },
            );
        }

        // All invalid/offscreen calls left active pixels untouched (0).
        for y in 0..32 {
            let row_end = y * stride + 32 * 4;
            assert!(bytes[y * stride..row_end].iter().all(|&b| b == 0));
            assert!(bytes[row_end..row_end + 12].iter().all(|&b| b == 0x5A));
        }

        // Now clip valid primitives across top/right edges and check padding remains intact.
        let clipped_icicle = Icicle {
            owner: WindowId(9),
            x: 30.0,
            root_y: -4,
            length: 20.0,
            root_width: 10.0,
            alpha: 255,
            glint_phase_rad: 0.5,
        };
        draw_icicle(
            &clipped_icicle,
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut bytes,
            },
        );
        let clipped_shard = FallingShard {
            x: 2.0,
            y: 30.0,
            length: 16.0,
            width: 5.0,
            angle_rad: 0.6,
            alpha: 220,
        };
        draw_falling_shard(
            &clipped_shard,
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut bytes,
            },
        );

        for y in 0..32 {
            let row_end = y * stride + 32 * 4;
            assert!(bytes[row_end..row_end + 12].iter().all(|&b| b == 0x5A));
            assert_premul_invariant(&bytes[y * stride..row_end]);
        }

        // Invalid stride / undersized target buffer fails closed without panic.
        let mut tiny = [0xAAu8; 4];
        draw_icicle(
            &clipped_icicle,
            &mut BgraTarget {
                screen: Rect::new(0, 0, 1, 2),
                stride: usize::MAX / 2 + 1,
                bytes: &mut tiny,
            },
        );
        draw_falling_shard(
            &clipped_shard,
            &mut BgraTarget {
                screen: Rect::new(0, 0, 1, 2),
                stride: usize::MAX / 2 + 1,
                bytes: &mut tiny,
            },
        );
        assert_eq!(tiny, [0xAA; 4]);
    }

    #[test]
    fn all_winter_themes_shade_icicles_distinctly_and_preserve_premul() {
        use super::draw_icicle_with_theme;
        use wf_core::WinterTheme;

        let screen = Rect::new(0, 0, 32, 48);
        let stride = 32 * 4;
        let icicle = Icicle {
            owner: WindowId(11),
            x: 16.5,
            root_y: 4,
            length: 32.0,
            root_width: 10.0,
            alpha: 235,
            glint_phase_rad: 1.4,
        };

        let mut renders = Vec::with_capacity(WinterTheme::ALL.len());
        for theme in WinterTheme::ALL {
            let mut bytes = vec![0u8; 48 * stride];
            draw_icicle_with_theme(
                &icicle,
                theme,
                &mut BgraTarget {
                    screen,
                    stride,
                    bytes: &mut bytes,
                },
            );
            assert_premul_invariant(&bytes);
            assert!(bytes[12 * stride + 16 * 4 + 3] > 0);
            renders.push(bytes);
        }

        for i in 0..renders.len() {
            for j in (i + 1)..renders.len() {
                assert_ne!(
                    renders[i],
                    renders[j],
                    "icicle themes {:?} and {:?} must be visually distinct",
                    WinterTheme::ALL[i],
                    WinterTheme::ALL[j]
                );
            }
        }
    }

    #[test]
    fn classic_frost_icicle_remains_legible_when_composited_over_pure_white() {
        let screen = Rect::new(0, 0, 32, 48);
        let stride = 32 * 4;
        let mut bytes = vec![0u8; 48 * stride];
        let icicle = Icicle {
            owner: WindowId(77),
            x: 16.0,
            root_y: 4,
            length: 32.0,
            root_width: 8.0,
            alpha: 230,
            glint_phase_rad: 1.2,
        };
        draw_icicle(
            &icicle,
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut bytes,
            },
        );
        assert_premul_invariant(&bytes);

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
            min_r_over_white <= 216,
            "expected cool-blue icicle edge definition over pure #FFFFFF, got min_r={min_r_over_white}"
        );

        let max_r_over_dark = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[3] > 0)
            .map(|px| {
                let r_pre = u16::from(px[2]);
                let bg = (24u16 * u16::from(255u8.saturating_sub(px[3])) + 127) / 255;
                r_pre.saturating_add(bg).min(255) as u8
            })
            .max()
            .unwrap_or(0);
        assert!(
            max_r_over_dark >= 180,
            "expected bright specular left ridge over dark #181C24, got max_r={max_r_over_dark}"
        );
    }
}
