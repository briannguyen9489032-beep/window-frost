//! Organic frosted-window mist and curved crystalline ice-rime corner rasterizer with tile caching.

use wf_core::{BgraTarget, Rect, WinterTheme};

/// Maximum number of `(dimensions, ui_scale, theme)` corner-frost tile sets kept in LRU cache.
pub const MAX_FROST_CACHE_ENTRIES: usize = 8;

type FrostCacheKey = (i32, i32, u32, WinterTheme);

#[derive(Debug, Clone)]
struct FrostCacheEntry {
    key: FrostCacheKey,
    rects: [Rect; 4],
    tiles: [Vec<u8>; 4],
}

/// Bounded 8-entry LRU cache of pre-rendered straight-BGRA corner frost base tiles keyed by
/// target dimensions, UI scale, and winter theme (decoupled from frost intensity).
#[derive(Debug, Clone, Default)]
pub struct CornerFrostCache {
    entries: Vec<FrostCacheEntry>,
}

impl CornerFrostCache {
    /// Returns the number of cached entries currently held.
    pub fn cache_len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` if the cache currently contains an entry for `(target_w, target_h, ui_scale, theme)`.
    pub fn cache_contains_key(
        &self,
        target_w: i32,
        target_h: i32,
        ui_scale: f32,
        theme: WinterTheme,
    ) -> bool {
        let clamped_scale = ui_scale.clamp(0.75, 2.5);
        let key: FrostCacheKey = (target_w, target_h, clamped_scale.to_bits(), theme);
        self.entries.iter().any(|entry| entry.key == key)
    }
}

#[derive(Clone, Copy)]
struct CornerBaseParams {
    corner_idx: usize,
    ex: f64,
    ey: f64,
    scale: f64,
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
/// Each corner is fixed per `(screen, ui_scale)` whenever `intensity > 0.005`, bounded to at
/// most 22% of the screen width and height (and capped by `220 * ui_scale`), keeping at least
/// ~80% of the central desktop completely clear. Returns four empty rectangles when `screen` is
/// empty, `intensity <= 0.005`, or any scalar parameter is non-finite.
pub fn corner_frost_rects(screen: Rect, intensity: f32, ui_scale: f32) -> [Rect; 4] {
    if screen.is_empty() || !intensity.is_finite() || !ui_scale.is_finite() || intensity <= 0.005 {
        return [Rect::default(); 4];
    }

    let scale = f64::from(ui_scale).clamp(0.75, 2.5);
    let cap = 220.0 * scale;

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
            let rime = if rime_strength > 0.16 && wave > 0.46 {
                if (glint_hash & 1) == 0 {
                    [255.0, 214.0, 118.0] // warm gold crystal glint
                } else {
                    [255.0, 178.0, 208.0] // warm rose crystal glint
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

/// Samples a single straight `[B, G, R, base_a]` pixel at full base density (`intensity = 1.0`)
/// for organic frosted-window mist and delicate curved branching ice-fern tufts.
#[inline]
fn sample_corner_pixel_base(params: &CornerBaseParams, dx: f64, dy: f64) -> [u8; 4] {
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
    let corner_mist = radial_fade.powf(1.75) * 0.48;
    let edge_hug = ((1.0 - u).powf(3.2) * (1.0 - v).powf(1.3)
        + (1.0 - v).powf(3.2) * (1.0 - u).powf(1.3))
    .min(1.0)
        * radial_fade.powf(1.05)
        * 0.24;
    let mist = corner_mist + edge_hug;

    // Delicate curved branching ice-fern tufts in strictly warped 2D space (zero radial spokes).
    let sx = dx / scale;
    let sy = dy / scale;
    let wx = sx * 0.032 + sy * 0.021 + 1.65 * (sy * 0.026 + corner_phase).sin();
    let wy = sy * 0.034 - sx * 0.020 + 1.65 * (sx * 0.025 - corner_phase).cos();
    let bx = wx * 1.85 + 0.65 * (wy * 2.1 + corner_phase * 1.3).sin();
    let by = wy * 1.85 - 0.65 * (wx * 2.2 - corner_phase * 0.9).cos();

    let stem_a = (1.0 - (wx * 1.65 + (wy * 1.35).sin() * 0.85).sin().abs()).powf(4.5);
    let stem_b = (1.0
        - (wy * 1.75 - (wx * 1.25).cos() * 0.85 + corner_phase)
            .sin()
            .abs())
    .powf(4.5);
    let main_frond = stem_a.max(stem_b);

    let branch_a = (1.0 - (bx * 2.7 + by * 1.9).sin().abs()).powf(5.5);
    let branch_b = (1.0 - (bx * 2.1 - by * 2.8 + 0.7).cos().abs()).powf(5.5);
    let side_fronds = branch_a.max(branch_b) * (0.35 + 0.65 * main_frond);

    let rime_cloud = (0.5 + 0.5 * (wx + (wy * 0.9).sin()).sin())
        * (0.5 + 0.5 * (wy * 1.15 - (wx * 0.85).cos()).cos());
    let fern_tuft =
        (main_frond * 0.62 + side_fronds * 0.48 + rime_cloud.powf(1.25) * 0.42).min(1.0);

    let rime_envelope = (1.0 - (r_norm / 0.92).clamp(0.0, 1.0)).powf(1.25);
    let soft_rime = fern_tuft * rime_envelope;

    let inner_glow = radial_fade.powf(2.2) * 0.36;
    let rime_strength = (soft_rime * 1.05 + inner_glow) * radial_fade.powf(0.38);
    let alpha_f = (mist + rime_strength * 0.62).clamp(0.0, 0.94);
    let base_a = (alpha_f * 255.0).round().clamp(0.0, 255.0) as u8;
    if base_a == 0 {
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

    [b, g, r, base_a]
}

#[inline]
fn intensity_to_u16(intensity: f32) -> u16 {
    (intensity.clamp(0.0, 1.0) * 255.0).round() as u16
}

#[inline]
fn composite_straight_pixel(dst: &mut [u8], straight: [u8; 4], intensity_u16: u16) {
    let base_a = straight[3];
    if base_a == 0 {
        return;
    }
    let src_a = ((u16::from(base_a) * intensity_u16 + 127) / 255) as u8;
    if src_a == 0 {
        return;
    }
    let a_u16 = u16::from(src_a);
    let pb = ((u16::from(straight[0]) * a_u16 + 127) / 255) as u8;
    let pg = ((u16::from(straight[1]) * a_u16 + 127) / 255) as u8;
    let pr = ((u16::from(straight[2]) * a_u16 + 127) / 255) as u8;
    blend_premul_src_over(dst, pb, pg, pr, src_a);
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
    let intensity_u16 = intensity_to_u16(intensity);

    for (corner_idx, rect) in rects.iter().enumerate() {
        if rect.is_empty() {
            continue;
        }
        let tile_w = rect.width();
        let tile_h = rect.height();
        if tile_w <= 0 || tile_h <= 0 {
            continue;
        }

        let params = CornerBaseParams {
            corner_idx,
            ex: f64::from(tile_w),
            ey: f64::from(tile_h),
            scale,
            theme,
        };
        let lx0 = rect.left as usize;
        let ly0 = rect.top as usize;

        for ty in 0..tile_h {
            let row_offset = (ly0 + ty as usize) * target.stride + lx0 * 4;
            for tx in 0..tile_w {
                let (dx, dy) = corner_dx_dy(corner_idx, tx, ty, tile_w, tile_h);
                let straight = sample_corner_pixel_base(&params, dx, dy);
                let offset = row_offset + (tx as usize) * 4;
                composite_straight_pixel(
                    &mut target.bytes[offset..offset + 4],
                    straight,
                    intensity_u16,
                );
            }
        }
    }
}

/// Renders organic corner frost using [`CornerFrostCache`] so repeated frames with unchanged
/// dimensions, UI scale, and theme composite cached straight-BGRA base tiles scaled by
/// `intensity` with pure integer math. Produces bit-for-bit identical output to
/// [`draw_corner_frost`].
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

    let clamped_scale = ui_scale.clamp(0.75, 2.5);
    let key: FrostCacheKey = (target_w, target_h, clamped_scale.to_bits(), theme);
    let entry_idx = if let Some(pos) = cache.entries.iter().position(|e| e.key == key) {
        if pos + 1 < cache.entries.len() {
            cache.entries[pos..].rotate_left(1);
        }
        cache.entries.len() - 1
    } else {
        let local_screen = Rect::new(0, 0, target_w, target_h);
        let rects = corner_frost_rects(local_screen, 1.0, ui_scale);
        let scale = f64::from(ui_scale).clamp(0.75, 2.5);
        let mut tiles: [Vec<u8>; 4] = Default::default();

        for (corner_idx, rect) in rects.iter().enumerate() {
            if rect.is_empty() {
                continue;
            }
            let tile_w = rect.width();
            let tile_h = rect.height();
            if tile_w <= 0 || tile_h <= 0 {
                continue;
            }

            let params = CornerBaseParams {
                corner_idx,
                ex: f64::from(tile_w),
                ey: f64::from(tile_h),
                scale,
                theme,
            };
            let tile = &mut tiles[corner_idx];
            tile.resize((tile_w as usize) * (tile_h as usize) * 4, 0);

            for ty in 0..tile_h {
                let tile_row = (ty as usize) * (tile_w as usize) * 4;
                for tx in 0..tile_w {
                    let (dx, dy) = corner_dx_dy(corner_idx, tx, ty, tile_w, tile_h);
                    let px = sample_corner_pixel_base(&params, dx, dy);
                    let off = tile_row + (tx as usize) * 4;
                    tile[off..off + 4].copy_from_slice(&px);
                }
            }
        }

        if cache.entries.len() >= MAX_FROST_CACHE_ENTRIES {
            cache.entries.remove(0);
        }
        cache.entries.push(FrostCacheEntry { key, rects, tiles });
        cache.entries.len() - 1
    };

    let intensity_u16 = intensity_to_u16(intensity);
    let entry = &cache.entries[entry_idx];

    for (corner_idx, rect) in entry.rects.iter().enumerate() {
        if rect.is_empty() {
            continue;
        }
        let tile_w = rect.width() as usize;
        let tile_h = rect.height() as usize;
        let tile = &entry.tiles[corner_idx];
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
                let straight = [
                    tile[tile_off],
                    tile[tile_off + 1],
                    tile[tile_off + 2],
                    tile[tile_off + 3],
                ];
                let dst_off = row_offset + tx * 4;
                composite_straight_pixel(
                    &mut target.bytes[dst_off..dst_off + 4],
                    straight,
                    intensity_u16,
                );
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
        assert_eq!(cache.cache_len(), 0);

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
        assert_eq!(cache.cache_len(), 1);
        assert!(cache.cache_contains_key(320, 200, 1.0, WinterTheme::ClassicFrost));

        // 2) Cache hit (same dimensions, intensity, ui_scale, theme)
        assert_cached_eq_stateless(
            &mut cache,
            screen_a,
            12,
            0.75,
            1.0,
            WinterTheme::ClassicFrost,
        );
        assert_eq!(cache.cache_len(), 1);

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
        assert_eq!(cache.cache_len(), 1);

        // 4) Intensity-only change reuses the same cached geometry/base tile entry
        assert_cached_eq_stateless(
            &mut cache,
            neg_screen_same_size,
            24,
            0.25,
            1.0,
            WinterTheme::ClassicFrost,
        );
        assert_eq!(cache.cache_len(), 1);

        // 5) Cache key changes: theme, ui_scale, dimensions
        assert_cached_eq_stateless(
            &mut cache,
            neg_screen_same_size,
            24,
            0.75,
            1.0,
            WinterTheme::HolidaySparkle,
        );
        assert_eq!(cache.cache_len(), 2);
        assert!(cache.cache_contains_key(320, 200, 1.0, WinterTheme::HolidaySparkle));

        assert_cached_eq_stateless(
            &mut cache,
            neg_screen_same_size,
            24,
            0.50,
            1.25,
            WinterTheme::HolidaySparkle,
        );
        assert_eq!(cache.cache_len(), 3);
        assert!(cache.cache_contains_key(320, 200, 1.25, WinterTheme::HolidaySparkle));

        let resized_screen = Rect::new(-800, -600, -544, -420); // 256x180
        assert_cached_eq_stateless(
            &mut cache,
            resized_screen,
            8,
            0.50,
            1.25,
            WinterTheme::ArcticAurora,
        );
        assert_eq!(cache.cache_len(), 4);
        assert!(cache.cache_contains_key(256, 180, 1.25, WinterTheme::ArcticAurora));
    }

    #[test]
    fn varying_intensity_reuses_single_cache_entry_and_matches_stateless() {
        let mut cache = CornerFrostCache::default();
        let screen = Rect::new(0, 0, 640, 360);
        let stride = 640 * 4;
        let expected_rects = corner_frost_rects(screen, 0.35, 1.0);
        assert_eq!(corner_frost_rects(screen, 0.1, 1.0), expected_rects);
        assert_eq!(corner_frost_rects(screen, 0.8, 1.0), expected_rects);

        let mut stateless = vec![0u8; 360 * stride];
        let mut cached = vec![0u8; 360 * stride];

        for intensity in [0.1_f32, 0.35_f32, 0.8_f32] {
            stateless.fill(0);
            cached.fill(0);

            draw_corner_frost(
                &mut BgraTarget {
                    screen,
                    stride,
                    bytes: &mut stateless,
                },
                intensity,
                1.0,
                WinterTheme::ClassicFrost,
            );
            draw_corner_frost_cached(
                &mut BgraTarget {
                    screen,
                    stride,
                    bytes: &mut cached,
                },
                intensity,
                1.0,
                WinterTheme::ClassicFrost,
                &mut cache,
            );

            assert_eq!(cached, stateless);
            assert_premul_invariant(&cached);
            assert_eq!(cache.cache_len(), 1);
            assert!(cache.cache_contains_key(640, 360, 1.0, WinterTheme::ClassicFrost));
        }
    }

    #[test]
    fn multi_monitor_4k_and_1080p_alternating_renders_preserve_both_cache_entries() {
        let mut cache = CornerFrostCache::default();
        let screen_4k = Rect::new(0, 0, 3840, 2160);
        let stride_4k = 3840 * 4;
        let mut buf_4k_cached = vec![0u8; 2160 * stride_4k];
        let mut buf_4k_stateless = vec![0u8; 2160 * stride_4k];

        let screen_1080p = Rect::new(3840, 0, 5760, 1080); // 1920x1080
        let stride_1080p = 1920 * 4;
        let mut buf_1080p_cached = vec![0u8; 1080 * stride_1080p];
        let mut buf_1080p_stateless = vec![0u8; 1080 * stride_1080p];

        for round in 0..4 {
            let intensity = if round % 2 == 0 { 0.30 } else { 0.55 };

            buf_4k_cached.fill(0);
            buf_4k_stateless.fill(0);
            draw_corner_frost(
                &mut BgraTarget {
                    screen: screen_4k,
                    stride: stride_4k,
                    bytes: &mut buf_4k_stateless,
                },
                intensity,
                1.5,
                WinterTheme::ClassicFrost,
            );
            draw_corner_frost_cached(
                &mut BgraTarget {
                    screen: screen_4k,
                    stride: stride_4k,
                    bytes: &mut buf_4k_cached,
                },
                intensity,
                1.5,
                WinterTheme::ClassicFrost,
                &mut cache,
            );
            assert_eq!(buf_4k_cached, buf_4k_stateless);

            buf_1080p_cached.fill(0);
            buf_1080p_stateless.fill(0);
            draw_corner_frost(
                &mut BgraTarget {
                    screen: screen_1080p,
                    stride: stride_1080p,
                    bytes: &mut buf_1080p_stateless,
                },
                intensity,
                1.0,
                WinterTheme::ClassicFrost,
            );
            draw_corner_frost_cached(
                &mut BgraTarget {
                    screen: screen_1080p,
                    stride: stride_1080p,
                    bytes: &mut buf_1080p_cached,
                },
                intensity,
                1.0,
                WinterTheme::ClassicFrost,
                &mut cache,
            );
            assert_eq!(buf_1080p_cached, buf_1080p_stateless);

            assert_eq!(cache.cache_len(), 2);
            assert!(cache.cache_contains_key(3840, 2160, 1.5, WinterTheme::ClassicFrost));
            assert!(cache.cache_contains_key(1920, 1080, 1.0, WinterTheme::ClassicFrost));
        }
    }

    #[test]
    fn corner_frost_cache_evicts_lru_beyond_eight_entries() {
        use super::MAX_FROST_CACHE_ENTRIES;

        let mut cache = CornerFrostCache::default();
        let mut buf = vec![0u8; 64 * 64 * 4];
        let mut render_size = |cache: &mut CornerFrostCache, w: i32| {
            let screen = Rect::new(0, 0, w, 64);
            let stride = (w as usize) * 4;
            buf.resize(64 * stride, 0);
            buf.fill(0);
            draw_corner_frost_cached(
                &mut BgraTarget {
                    screen,
                    stride,
                    bytes: &mut buf,
                },
                0.30,
                1.0,
                WinterTheme::ClassicFrost,
                cache,
            );
        };

        for i in 0..MAX_FROST_CACHE_ENTRIES {
            render_size(&mut cache, 100 + i as i32);
        }
        assert_eq!(cache.cache_len(), MAX_FROST_CACHE_ENTRIES);

        // Promote entry 0 (width 100) to MRU so entry 1 (width 101) becomes LRU.
        render_size(&mut cache, 100);
        assert_eq!(cache.cache_len(), MAX_FROST_CACHE_ENTRIES);

        // Inserting a 9th distinct entry must evict width 101 while keeping width 100.
        render_size(&mut cache, 200);
        assert_eq!(cache.cache_len(), MAX_FROST_CACHE_ENTRIES);
        assert!(cache.cache_contains_key(100, 64, 1.0, WinterTheme::ClassicFrost));
        assert!(!cache.cache_contains_key(101, 64, 1.0, WinterTheme::ClassicFrost));
        assert!(cache.cache_contains_key(200, 64, 1.0, WinterTheme::ClassicFrost));
    }

    #[test]
    fn default_intensity_renders_visible_fern_rime_and_holiday_glints() {
        let screen = Rect::new(0, 0, 400, 300);
        let stride = 400 * 4;
        let mut classic = vec![0u8; 300 * stride];
        let mut holiday = vec![0u8; 300 * stride];

        draw_corner_frost(
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut classic,
            },
            0.30,
            1.0,
            WinterTheme::ClassicFrost,
        );
        draw_corner_frost(
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut holiday,
            },
            0.30,
            1.0,
            WinterTheme::HolidaySparkle,
        );

        assert_premul_invariant(&classic);
        assert_premul_invariant(&holiday);

        let max_alpha = classic
            .as_chunks::<4>()
            .0
            .iter()
            .map(|px| px[3])
            .max()
            .unwrap_or(0);
        assert!(
            max_alpha >= 48,
            "expected clearly visible corner frost at default 0.30 intensity, got max_alpha={max_alpha}"
        );

        // HolidaySparkle includes warm gold/rose glints (R > B) unlike cool ClassicFrost (B >= R).
        let has_warm_glint = holiday
            .as_chunks::<4>()
            .0
            .iter()
            .any(|px| px[3] > 0 && px[2] > px[0]);
        assert!(
            has_warm_glint,
            "expected warm gold/rose glints on HolidaySparkle corner rime tufts"
        );
    }

    #[test]
    fn sub_min_ui_scales_reuse_clamped_cache_entry() {
        let mut cache = CornerFrostCache::default();
        let screen = Rect::new(0, 0, 200, 160);
        let stride = 200 * 4;
        let mut buf_a = vec![0u8; 160 * stride];
        let mut buf_b = vec![0u8; 160 * stride];

        draw_corner_frost_cached(
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut buf_a,
            },
            0.40,
            0.50,
            WinterTheme::ClassicFrost,
            &mut cache,
        );
        draw_corner_frost_cached(
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut buf_b,
            },
            0.40,
            0.75,
            WinterTheme::ClassicFrost,
            &mut cache,
        );

        assert_eq!(cache.cache_len(), 1);
        assert_eq!(buf_a, buf_b);
    }
}
