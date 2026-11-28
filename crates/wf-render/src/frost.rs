//! Organic frosted-window mist and curved crystalline ice-rime corner rasterizer with tile caching.

use wf_core::{BgraTarget, Rect, WinterTheme};

type FrostCacheKey = (i32, i32, u32, u32, WinterTheme);

/// Cached pre-rendered premultiplied BGRA corner frost tiles keyed by target dimensions,
/// frost intensity, UI scale, and winter theme.
#[derive(Debug, Clone, Default)]
pub struct CornerFrostCache {
    key: Option<FrostCacheKey>,
    rects: [Rect; 4],
    tiles: [Vec<u8>; 4],
}

#[derive(Clone, Copy)]
struct CornerSampleParams {
    corner_idx: usize,
    ex: f64,
    ey: f64,
    scale: f64,
    intensity: f64,
    theme: WinterTheme,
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
    rime_strength: f64,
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
            let rime = if rime_strength > 0.22 && wave > 0.62 {
                if (glint_hash & 1) == 0 {
                    [255.0, 222.0, 146.0] // warm gold crystal glint
                } else {
                    [255.0, 194.0, 216.0] // soft rose crystal glint
                }
            } else {
                [250.0, 253.0, 255.0]
            };
            (mist, rime)
        }
    }
}

#[inline]
fn corner_dx_dy(corner_idx: usize, tx: i32, ty: i32, tile_w: i32, tile_h: i32) -> (f64, f64) {
    let dx = match corner_idx {
        0 | 2 => f64::from(tx) + 0.5,
        _ => f64::from(tile_w - tx) - 0.5,
    };
    let dy = match corner_idx {
        0 | 1 => f64::from(ty) + 0.5,
        _ => f64::from(tile_h - ty) - 0.5,
    };
    (dx, dy)
}

/// Samples a single premultiplied `[B, G, R, A]` pixel for organic frosted-window mist
/// and soft curved crystalline ice-rime patches clinging gently to a screen corner.
#[inline]
fn sample_corner_pixel_premul(params: &CornerSampleParams, dx: f64, dy: f64) -> [u8; 4] {
    let u = (dx / params.ex).clamp(0.0, 1.0);
    let v = (dy / params.ey).clamp(0.0, 1.0);

    // Smooth radial falloff vanishes strictly before reaching the inner rect boundary.
    let r_norm = (u * u + v * v).sqrt();
    if r_norm >= 1.0 {
        return [0, 0, 0, 0];
    }

    let radial_fade = (1.0 - r_norm).clamp(0.0, 1.0);
    let scale = params.scale;
    let corner_phase = (params.corner_idx as f64) * 0.63;

    // Smooth layered frosted-glass mist fading gracefully inward and hugging both edges.
    let corner_mist = radial_fade.powf(2.1) * 0.34;
    let edge_hug = ((1.0 - u).powf(3.8) * (1.0 - v).powf(1.4)
        + (1.0 - v).powf(3.8) * (1.0 - u).powf(1.4))
    .min(1.0)
        * radial_fade.powf(1.2)
        * 0.16;
    let mist = corner_mist + edge_hug;

    // Organic curved rime patches and feathery frost tufts in warped 2D space (zero radial spokes).
    let sx = dx / scale;
    let sy = dy / scale;
    let wx = sx * 0.036 + sy * 0.024 + 1.4 * (sy * 0.029 + corner_phase).sin();
    let wy = sy * 0.038 - sx * 0.022 + 1.4 * (sx * 0.027 - corner_phase).cos();
    let rime_cloud = (0.5 + 0.5 * (wx + (wy * 0.9).sin()).sin())
        * (0.5 + 0.5 * (wy * 1.15 - (wx * 0.85).cos()).cos());
    let fine_tuft = (0.5 + 0.5 * (wx * 2.3 - wy * 1.9 + corner_phase).sin()).powf(1.8);
    let rime_envelope = (1.0 - (r_norm / 0.84).clamp(0.0, 1.0)).powf(1.55);
    let soft_rime = (rime_cloud.powf(1.35) * 0.55 + rime_cloud * fine_tuft * 0.45) * rime_envelope;

    let inner_glow = radial_fade.powf(2.6) * 0.28;
    let rime_strength = (soft_rime * 0.82 + inner_glow) * radial_fade.powf(0.45);
    let alpha_f = (mist + rime_strength * 0.46).clamp(0.0, 0.85) * params.intensity;
    let src_a = (alpha_f * 255.0).round().clamp(0.0, 255.0) as u8;
    if src_a == 0 {
        return [0, 0, 0, 0];
    }

    let theta = dy.atan2(dx);
    let glint_hash = (dx.floor() as u64).wrapping_mul(0x9E37_79B9) ^ (dy.floor() as u64);
    let (mist_rgb, rime_rgb) = corner_theme_rgb(
        params.theme,
        dx,
        dy,
        theta,
        r_norm,
        rime_strength,
        glint_hash,
    );
    let crystal_mix = (rime_strength / (mist + rime_strength + 1e-4)).clamp(0.0, 1.0);
    let rgb = lerp_rgb(mist_rgb, rime_rgb, crystal_mix);

    let r = rgb[0].round().clamp(0.0, 255.0) as u8;
    let g = rgb[1].round().clamp(0.0, 255.0) as u8;
    let b = rgb[2].round().clamp(0.0, 255.0) as u8;

    let a_u16 = u16::from(src_a);
    let pb = ((u16::from(b) * a_u16 + 127) / 255) as u8;
    let pg = ((u16::from(g) * a_u16 + 127) / 255) as u8;
    let pr = ((u16::from(r) * a_u16 + 127) / 255) as u8;
    [pb, pg, pr, src_a]
}

/// Composites a pre-premultiplied `[pb, pg, pr, src_a]` pixel over `dst` using integer
/// premultiplied source-over blending, preserving `channel <= out_a`.
#[inline]
fn blend_premul_src_over(dst: &mut [u8], pb: u8, pg: u8, pr: u8, src_a: u8) {
    let inv_a = 255 - u16::from(src_a);
    let out_a = (u16::from(src_a) + (u16::from(dst[3]) * inv_a + 127) / 255).min(255) as u8;
    let out_b = (u16::from(pb) + (u16::from(dst[0]) * inv_a + 127) / 255).min(255) as u8;
    let out_g = (u16::from(pg) + (u16::from(dst[1]) * inv_a + 127) / 255).min(255) as u8;
    let out_r = (u16::from(pr) + (u16::from(dst[2]) * inv_a + 127) / 255).min(255) as u8;

    dst[0] = out_b.min(out_a);
    dst[1] = out_g.min(out_a);
    dst[2] = out_r.min(out_a);
    dst[3] = out_a;
}

/// Renders organic frosted-window mist and curved crystalline ice-rime patches strictly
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

    let local_screen = Rect::new(0, 0, target_w, target_h);
    let rects = corner_frost_rects(local_screen, intensity, ui_scale);
    let scale = f64::from(ui_scale).clamp(0.75, 2.5);
    let intensity_f = f64::from(intensity).clamp(0.0, 1.0);

    for (corner_idx, rect) in rects.iter().enumerate() {
        if rect.is_empty() {
            continue;
        }
        let tile_w = rect.width();
        let tile_h = rect.height();
        if tile_w <= 0 || tile_h <= 0 {
            continue;
        }

        let params = CornerSampleParams {
            corner_idx,
            ex: f64::from(tile_w),
            ey: f64::from(tile_h),
            scale,
            intensity: intensity_f,
            theme,
        };
        let lx0 = rect.left as usize;
        let ly0 = rect.top as usize;

        for ty in 0..tile_h {
            let row_offset = (ly0 + ty as usize) * target.stride + lx0 * 4;
            for tx in 0..tile_w {
                let (dx, dy) = corner_dx_dy(corner_idx, tx, ty, tile_w, tile_h);
                let [pb, pg, pr, src_a] = sample_corner_pixel_premul(&params, dx, dy);
                if src_a == 0 {
                    continue;
                }
                let offset = row_offset + (tx as usize) * 4;
                blend_premul_src_over(&mut target.bytes[offset..offset + 4], pb, pg, pr, src_a);
            }
        }
    }
}

/// Renders organic corner frost using [`CornerFrostCache`] so repeated frames with unchanged
/// dimensions, intensity, UI scale, and theme composite cached premultiplied BGRA tiles with
/// pure integer source-over math. Produces bit-for-bit identical output to [`draw_corner_frost`].
pub fn draw_corner_frost_cached(
    target: &mut BgraTarget<'_>,
    intensity: f32,
    ui_scale: f32,
    theme: WinterTheme,
    cache: &mut CornerFrostCache,
) {
    if !intensity.is_finite() || !ui_scale.is_finite() || intensity <= 0.005 {
        return;
    }
    let Some((target_w, target_h)) = validate_target(target) else {
        return;
    };

    let key: FrostCacheKey = (
        target_w,
        target_h,
        intensity.to_bits(),
        ui_scale.to_bits(),
        theme,
    );

    if cache.key != Some(key) {
        let local_screen = Rect::new(0, 0, target_w, target_h);
        cache.rects = corner_frost_rects(local_screen, intensity, ui_scale);
        let scale = f64::from(ui_scale).clamp(0.75, 2.5);
        let intensity_f = f64::from(intensity).clamp(0.0, 1.0);

        for (corner_idx, rect) in cache.rects.iter().enumerate() {
            if rect.is_empty() {
                cache.tiles[corner_idx].clear();
                continue;
            }
            let tile_w = rect.width();
            let tile_h = rect.height();
            if tile_w <= 0 || tile_h <= 0 {
                cache.tiles[corner_idx].clear();
                continue;
            }

            let params = CornerSampleParams {
                corner_idx,
                ex: f64::from(tile_w),
                ey: f64::from(tile_h),
                scale,
                intensity: intensity_f,
                theme,
            };
            let tile = &mut cache.tiles[corner_idx];
            tile.clear();
            tile.resize((tile_w as usize) * (tile_h as usize) * 4, 0);

            for ty in 0..tile_h {
                let tile_row = (ty as usize) * (tile_w as usize) * 4;
                for tx in 0..tile_w {
                    let (dx, dy) = corner_dx_dy(corner_idx, tx, ty, tile_w, tile_h);
                    let px = sample_corner_pixel_premul(&params, dx, dy);
                    let off = tile_row + (tx as usize) * 4;
                    tile[off..off + 4].copy_from_slice(&px);
                }
            }
        }

        cache.key = Some(key);
    }

    for (corner_idx, rect) in cache.rects.iter().enumerate() {
        if rect.is_empty() {
            continue;
        }
        let tile_w = rect.width() as usize;
        let tile_h = rect.height() as usize;
        let tile = &cache.tiles[corner_idx];
        if tile.len() < tile_w * tile_h * 4 {
            continue;
        }
        let lx0 = rect.left as usize;
        let ly0 = rect.top as usize;

        for ty in 0..tile_h {
            let row_offset = (ly0 + ty) * target.stride + lx0 * 4;
            let tile_row = ty * tile_w * 4;
            for tx in 0..tile_w {
                let tile_off = tile_row + tx * 4;
                let src_a = tile[tile_off + 3];
                if src_a == 0 {
                    continue;
                }
                let pb = tile[tile_off];
                let pg = tile[tile_off + 1];
                let pr = tile[tile_off + 2];
                let dst_off = row_offset + tx * 4;
                blend_premul_src_over(&mut target.bytes[dst_off..dst_off + 4], pb, pg, pr, src_a);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CornerFrostCache, corner_frost_rects, draw_corner_frost, draw_corner_frost_cached,
    };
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

    #[test]
    fn corner_frost_cache_matches_stateless_bit_for_bit_on_miss_and_hit() {
        let mut cache = CornerFrostCache::default();
        assert!(cache.key.is_none());

        let make_preseeded_buffer = |w: usize, h: usize, stride: usize| -> Vec<u8> {
            let mut buf = vec![0x5Au8; h * stride];
            for y in 0..h {
                for x in 0..w {
                    let off = y * stride + x * 4;
                    let a = 96u8;
                    buf[off] = ((x * 3 + y) % usize::from(a + 1)) as u8;
                    buf[off + 1] = ((x + y * 5) % usize::from(a + 1)) as u8;
                    buf[off + 2] = ((x * 7 + y * 2) % usize::from(a + 1)) as u8;
                    buf[off + 3] = a;
                }
            }
            buf
        };

        let assert_cached_eq_stateless =
            |cache: &mut CornerFrostCache,
             screen: Rect,
             stride_pad: usize,
             intensity: f32,
             ui_scale: f32,
             theme: WinterTheme| {
                let w = screen.width() as usize;
                let h = screen.height() as usize;
                let stride = w * 4 + stride_pad;
                let seed = make_preseeded_buffer(w, h, stride);

                let mut stateless_buf = seed.clone();
                draw_corner_frost(
                    &mut BgraTarget {
                        screen,
                        stride,
                        bytes: &mut stateless_buf,
                    },
                    intensity,
                    ui_scale,
                    theme,
                );

                let mut cached_buf = seed;
                draw_corner_frost_cached(
                    &mut BgraTarget {
                        screen,
                        stride,
                        bytes: &mut cached_buf,
                    },
                    intensity,
                    ui_scale,
                    theme,
                    cache,
                );

                assert_eq!(cached_buf, stateless_buf);
                for y in 0..h {
                    let pad_start = y * stride + w * 4;
                    assert!(
                        cached_buf[pad_start..pad_start + stride_pad]
                            .iter()
                            .all(|&b| b == 0x5A)
                    );
                    assert_premul_invariant(&cached_buf[y * stride..pad_start]);
                }
            };

        let screen_a = Rect::new(0, 0, 320, 200);
        // 1) Cache miss
        assert_cached_eq_stateless(
            &mut cache,
            screen_a,
            12,
            0.75,
            1.0,
            WinterTheme::ClassicFrost,
        );
        let first_key = cache.key;
        assert_eq!(
            first_key,
            Some((
                320,
                200,
                0.75f32.to_bits(),
                1.0f32.to_bits(),
                WinterTheme::ClassicFrost
            ))
        );

        // 2) Cache hit (same dimensions, intensity, ui_scale, theme)
        assert_cached_eq_stateless(
            &mut cache,
            screen_a,
            12,
            0.75,
            1.0,
            WinterTheme::ClassicFrost,
        );
        assert_eq!(cache.key, first_key);

        // 3) Cache hit with negative-origin screen of identical width/height and different row padding
        let neg_screen_same_size = Rect::new(-1920, -1080, -1600, -880); // 320x200
        assert_cached_eq_stateless(
            &mut cache,
            neg_screen_same_size,
            24,
            0.75,
            1.0,
            WinterTheme::ClassicFrost,
        );
        assert_eq!(cache.key, first_key);

        // 4) Cache key changes: theme, intensity, ui_scale, dimensions
        assert_cached_eq_stateless(
            &mut cache,
            neg_screen_same_size,
            24,
            0.75,
            1.0,
            WinterTheme::HolidaySparkle,
        );
        assert_ne!(cache.key, first_key);

        let sparkle_key = cache.key;
        assert_cached_eq_stateless(
            &mut cache,
            neg_screen_same_size,
            24,
            0.50,
            1.25,
            WinterTheme::HolidaySparkle,
        );
        assert_ne!(cache.key, sparkle_key);

        let resized_screen = Rect::new(-800, -600, -544, -420); // 256x180
        assert_cached_eq_stateless(
            &mut cache,
            resized_screen,
            8,
            0.50,
            1.25,
            WinterTheme::ArcticAurora,
        );
        assert_eq!(
            cache.key,
            Some((
                256,
                180,
                0.50f32.to_bits(),
                1.25f32.to_bits(),
                WinterTheme::ArcticAurora
            ))
        );
    }
}
