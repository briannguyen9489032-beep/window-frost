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
    premul_intensity_u16: Option<u16>,
    premul_tiles: [Vec<u8>; 4],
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

#[inline]
fn quintic_fade(t: f64) -> f64 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

#[inline]
fn hash_2d(ix: i32, iy: i32, seed: u32) -> f64 {
    let mut h = (ix as u32).wrapping_mul(0x9E37_79B1)
        ^ (iy as u32).wrapping_mul(0x85EB_CA77)
        ^ seed.wrapping_mul(0xC2B2_AE3D);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^= h >> 15;
    f64::from(h & 0x00FF_FFFF) / f64::from(0x00FF_FFFFu32)
}

#[inline]
fn value_noise_2d(x: f64, y: f64, seed: u32) -> f64 {
    let ix = x.floor() as i32;
    let iy = y.floor() as i32;
    let fx = x - f64::from(ix);
    let fy = y - f64::from(iy);
    let ux = quintic_fade(fx);
    let uy = quintic_fade(fy);

    let a = hash_2d(ix, iy, seed);
    let b = hash_2d(ix + 1, iy, seed);
    let c = hash_2d(ix, iy + 1, seed);
    let d = hash_2d(ix + 1, iy + 1, seed);

    let ab = a + (b - a) * ux;
    let cd = c + (d - c) * ux;
    ab + (cd - ab) * uy
}

#[inline]
fn fbm_4(mut x: f64, mut y: f64, mut seed: u32) -> f64 {
    const WEIGHTS: [f64; 4] = [0.50, 0.25, 0.15, 0.10];
    let mut sum = 0.0;
    for w in WEIGHTS {
        sum += w * value_noise_2d(x, y, seed);
        // Rotate by ~36.87 deg (0.8, 0.6) and scale to prevent axis-aligned grid artifacts.
        let nx = (0.8 * x - 0.6 * y) * 2.04 + 13.7;
        let ny = (0.6 * x + 0.8 * y) * 2.04 - 9.3;
        x = nx;
        y = ny;
        seed = seed.wrapping_add(0x9E37_79B9);
    }
    sum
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
        WinterTheme::ClassicFrost => ([146.0, 180.0, 218.0], [250.0, 254.0, 255.0]),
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
    let seed = (params.corner_idx as u32).wrapping_mul(0x9E37_79B9) ^ 0xA5A5_1357;

    // Smooth non-periodic fBm condensation and domain-warped organic rime tufts (zero concentric rings).
    let sx = dx / scale;
    let sy = dy / scale;
    let warp_x = fbm_4(sx * 0.024, sy * 0.024, seed) - 0.5;
    let warp_y = fbm_4(sx * 0.024 + 17.3, sy * 0.024 - 11.7, seed ^ 0x4F1B_BCDC) - 0.5;
    let wx = sx * 0.030 + warp_x * 1.45;
    let wy = sy * 0.030 + warp_y * 1.45;

    let cloud = fbm_4(wx, wy, seed ^ 0x1337);
    let ridge_raw =
        1.0 - (fbm_4(wx * 2.15 + 5.1, wy * 2.15 - 3.4, seed ^ 0x7F4A) * 2.0 - 1.0).abs();
    let rime_veins = ridge_raw.powf(2.4) * (0.35 + 0.65 * cloud);
    let grain = value_noise_2d(sx * 0.26, sy * 0.26, seed ^ 0xC0DE);

    let corner_mist = radial_fade.powf(1.85) * (0.36 + 0.34 * cloud);
    let edge_hug = ((1.0 - u).powf(3.3) * (1.0 - v).powf(1.35)
        + (1.0 - v).powf(3.3) * (1.0 - u).powf(1.35))
    .min(1.0)
        * radial_fade.powf(1.10)
        * (0.18 + 0.24 * cloud);
    let mist = corner_mist + edge_hug;

    let rime_envelope = (1.0 - (r_norm / 0.94).clamp(0.0, 1.0)).powf(1.30);
    let frost_tuft = (rime_veins * 0.68 + cloud.powf(1.35) * 0.36 + grain * 0.14).min(1.0);
    let inner_glow = radial_fade.powf(2.4) * 0.34;
    let rime_strength = (frost_tuft * rime_envelope * 0.95 + inner_glow) * radial_fade.powf(0.42);
    let alpha_f = (mist + rime_strength * 0.62).clamp(0.0, 0.92);
    let base_a = (alpha_f * 255.0).round().clamp(0.0, 255.0) as u8;
    if base_a == 0 {
        return [0, 0, 0, 0];
    }

    let theta = dy.atan2(dx);
    let glint_hash = (dx.floor() as u64).wrapping_mul(0x9E37_79B9) ^ (dy.floor() as u64);
    let (mut mist_rgb, rime_rgb) = corner_theme_rgb(
        params.theme,
        dx,
        dy,
        theta,
        r_norm,
        rime_strength,
        glint_hash,
    );
    // Subtle refraction skirt flanking crystalline rime veins keeps corner frost defined on light desktops.
    let vein_skirt = (ridge_raw * (1.0 - ridge_raw) * 4.0)
        .clamp(0.0, 1.0)
        .powf(1.25)
        * (1.0 - rime_veins).clamp(0.0, 1.0)
        * rime_envelope;
    let skirt_rgb = match params.theme {
        WinterTheme::CozyHearth => [186.0, 166.0, 148.0],
        _ => [112.0, 150.0, 198.0],
    };
    mist_rgb = lerp_rgb(mist_rgb, skirt_rgb, (vein_skirt * 0.55).clamp(0.0, 0.55));
    let crystal_mix = (rime_strength / (mist + rime_strength + 1e-4)).clamp(0.0, 1.0);
    let rgb = lerp_rgb(mist_rgb, rime_rgb, crystal_mix);

    let r = rgb[0].round().clamp(0.0, 255.0) as u8;
    let g = rgb[1].round().clamp(0.0, 255.0) as u8;
    let b = rgb[2].round().clamp(0.0, 255.0) as u8;

    [b, g, r, base_a]
}

#[inline(always)]
pub(crate) fn div255_round(x: u16) -> u8 {
    let t = u32::from(x) + 128;
    ((t + (t >> 8)) >> 8) as u8
}

#[inline]
pub(crate) fn intensity_to_u16(intensity: f32) -> u16 {
    (intensity.clamp(0.0, 1.0) * 255.0).round() as u16
}

#[inline]
fn composite_straight_pixel(dst: &mut [u8], straight: [u8; 4], intensity_u16: u16) {
    let base_a = straight[3];
    if base_a == 0 {
        return;
    }
    let src_a = div255_round(u16::from(base_a) * intensity_u16);
    if src_a == 0 {
        return;
    }
    let a_u16 = u16::from(src_a);
    let pb = div255_round(u16::from(straight[0]) * a_u16);
    let pg = div255_round(u16::from(straight[1]) * a_u16);
    let pr = div255_round(u16::from(straight[2]) * a_u16);
    blend_premul_src_over(dst, pb, pg, pr, src_a);
}

/// Composites a pre-premultiplied `[pb, pg, pr, src_a]` pixel over `dst` using integer
/// premultiplied source-over blending, preserving `channel <= out_a`.
#[inline]
fn blend_premul_src_over(dst: &mut [u8], pb: u8, pg: u8, pr: u8, src_a: u8) {
    let inv_a = 255 - u16::from(src_a);
    let out_a =
        (u16::from(src_a) + u16::from(div255_round(u16::from(dst[3]) * inv_a))).min(255) as u8;
    let out_b = (u16::from(pb) + u16::from(div255_round(u16::from(dst[0]) * inv_a))).min(255) as u8;
    let out_g = (u16::from(pg) + u16::from(div255_round(u16::from(dst[1]) * inv_a))).min(255) as u8;
    let out_r = (u16::from(pr) + u16::from(div255_round(u16::from(dst[2]) * inv_a))).min(255) as u8;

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

fn ensure_entry_and_premul(
    cache: &mut CornerFrostCache,
    target_w: i32,
    target_h: i32,
    ui_scale: f32,
    theme: WinterTheme,
    intensity_u16: u16,
) -> &FrostCacheEntry {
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
        let tiles = bake_corner_tiles(rects, scale, theme);

        if cache.entries.len() >= MAX_FROST_CACHE_ENTRIES {
            cache.entries.remove(0);
        }
        cache.entries.push(FrostCacheEntry {
            key,
            rects,
            tiles,
            premul_intensity_u16: None,
            premul_tiles: Default::default(),
        });
        cache.entries.len() - 1
    };

    let entry = &mut cache.entries[entry_idx];
    if entry.premul_intensity_u16 != Some(intensity_u16) {
        for (src, dst) in entry.tiles.iter().zip(entry.premul_tiles.iter_mut()) {
            dst.resize(src.len(), 0);
            for (s_px, d_px) in src
                .as_chunks::<4>()
                .0
                .iter()
                .zip(dst.as_chunks_mut::<4>().0.iter_mut())
            {
                let base_a = s_px[3];
                if base_a == 0 {
                    *d_px = [0, 0, 0, 0];
                    continue;
                }
                let src_a = div255_round(u16::from(base_a) * intensity_u16);
                if src_a == 0 {
                    *d_px = [0, 0, 0, 0];
                    continue;
                }
                let a_u16 = u16::from(src_a);
                *d_px = [
                    div255_round(u16::from(s_px[0]) * a_u16),
                    div255_round(u16::from(s_px[1]) * a_u16),
                    div255_round(u16::from(s_px[2]) * a_u16),
                    src_a,
                ];
            }
        }
        entry.premul_intensity_u16 = Some(intensity_u16);
    }

    &cache.entries[entry_idx]
}

fn bake_corner_tile(rect: Rect, corner_idx: usize, scale: f64, theme: WinterTheme) -> Vec<u8> {
    if rect.is_empty() {
        return Vec::new();
    }
    let tile_w = rect.width();
    let tile_h = rect.height();
    let params = CornerBaseParams {
        corner_idx,
        ex: f64::from(tile_w),
        ey: f64::from(tile_h),
        scale,
        theme,
    };
    let row_size = tile_w as usize * 4;
    let mut tile = vec![0; row_size * tile_h as usize];
    for (ty, row) in tile.chunks_exact_mut(row_size).enumerate() {
        for (tx, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let (dx, dy) = corner_dx_dy(corner_idx, tx as i32, ty as i32, tile_w, tile_h);
            *pixel = sample_corner_pixel_base(&params, dx, dy);
        }
    }
    tile
}

fn bake_corner_tiles(rects: [Rect; 4], scale: f64, theme: WinterTheme) -> [Vec<u8>; 4] {
    use std::thread;

    let bake = |idx: usize| bake_corner_tile(rects[idx], idx, scale, theme);
    // All four tiles have the same size. Small tiles and cache hits avoid worker creation.
    let tile_area = rects[0].width() * rects[0].height();
    let parallelism = thread::available_parallelism().map_or(1, |count| count.get());
    if tile_area < 256 * 256 || parallelism == 1 {
        return std::array::from_fn(bake);
    }

    thread::scope(|scope| {
        let mut tiles: [Vec<u8>; 4] = Default::default();
        let mut workers = [const { None }; 4];
        for (idx, worker) in workers
            .iter_mut()
            .take((parallelism - 1).min(3))
            .enumerate()
        {
            *worker = thread::Builder::new()
                .spawn_scoped(scope, move || bake(idx))
                .ok();
        }
        for (idx, (tile, worker)) in tiles.iter_mut().zip(&workers).enumerate() {
            if worker.is_none() {
                *tile = bake(idx);
            }
        }
        for (idx, (tile, worker)) in tiles.iter_mut().zip(workers).enumerate() {
            if let Some(worker) = worker {
                *tile = worker.join().unwrap_or_else(|_| bake(idx));
            }
        }
        tiles
    })
}

/// Renders organic corner frost using [`CornerFrostCache`] so repeated frames with unchanged
/// dimensions, UI scale, and theme composite cached premultiplied-BGRA tiles scaled by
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

    let intensity_u16 = intensity_to_u16(intensity);
    let entry = ensure_entry_and_premul(cache, target_w, target_h, ui_scale, theme, intensity_u16);

    for (corner_idx, rect) in entry.rects.iter().enumerate() {
        if rect.is_empty() {
            continue;
        }
        let tile_w = rect.width() as usize;
        let tile_h = rect.height() as usize;
        let tile = &entry.premul_tiles[corner_idx];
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
                let dst_off = row_offset + tx * 4;
                blend_premul_src_over(
                    &mut target.bytes[dst_off..dst_off + 4],
                    tile[tile_off],
                    tile[tile_off + 1],
                    tile[tile_off + 2],
                    src_a,
                );
            }
        }
    }
}

/// Fast-copies cached premultiplied corner frost tiles into an already-zeroed `target`.
pub(crate) fn copy_corner_frost_cached_onto_zeroed(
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

    let intensity_u16 = intensity_to_u16(intensity);
    let entry = ensure_entry_and_premul(cache, target_w, target_h, ui_scale, theme, intensity_u16);

    for (corner_idx, rect) in entry.rects.iter().enumerate() {
        if rect.is_empty() {
            continue;
        }
        let tile_w = rect.width() as usize;
        let tile_h = rect.height() as usize;
        let tile = &entry.premul_tiles[corner_idx];
        if tile.len() < tile_w * tile_h * 4 {
            continue;
        }
        let row_bytes = tile_w * 4;
        let lx0 = rect.left as usize;
        let ly0 = rect.top as usize;

        for ty in 0..tile_h {
            let dst_off = (ly0 + ty) * target.stride + lx0 * 4;
            let src_off = ty * row_bytes;
            target.bytes[dst_off..dst_off + row_bytes]
                .copy_from_slice(&tile[src_off..src_off + row_bytes]);
        }
    }
}

/// Pre-resolved immutable view into cached premultiplied corner frost tiles for a single frame.
pub(crate) struct PreparedCornerFrost<'a> {
    target_w: i32,
    target_h: i32,
    rects: [Rect; 4],
    premul_tiles: &'a [Vec<u8>; 4],
    top_band_bottom: i32,
    bot_band_top: i32,
}

impl<'a> PreparedCornerFrost<'a> {
    /// Copies matching cached corner frost pixels into already-zeroed destination `[lx0..lx1) x [ly0..ly1)`.
    pub(crate) fn copy_onto_zeroed_span(
        &self,
        target: &mut BgraTarget<'_>,
        lx0: i32,
        ly0: i32,
        lx1: i32,
        ly1: i32,
    ) {
        if ly1 <= self.bot_band_top && ly0 >= self.top_band_bottom {
            return;
        }
        let clipped_arg = Rect::new(
            lx0.max(0),
            ly0.max(0),
            lx1.min(self.target_w),
            ly1.min(self.target_h),
        );
        if clipped_arg.is_empty() {
            return;
        }
        for (corner_idx, rect) in self.rects.iter().enumerate() {
            let Some(ix) = rect.intersect(clipped_arg) else {
                continue;
            };
            let tile_w = rect.width() as usize;
            let tile_h = rect.height() as usize;
            let tile = &self.premul_tiles[corner_idx];
            if tile.len() < tile_w * tile_h * 4 {
                continue;
            }
            let copy_bytes = (ix.width() as usize) * 4;
            let tx0 = (ix.left - rect.left) as usize;
            let dst_x0 = ix.left as usize;
            for gy in ix.top..ix.bottom {
                let ty = (gy - rect.top) as usize;
                let src_off = (ty * tile_w + tx0) * 4;
                let dst_off = (gy as usize) * target.stride + dst_x0 * 4;
                target.bytes[dst_off..dst_off + copy_bytes]
                    .copy_from_slice(&tile[src_off..src_off + copy_bytes]);
            }
        }
    }
}

/// Resolves and prepares the active premultiplied corner frost cache entry once per frame.
pub(crate) fn prepare_corner_frost_for_target<'a>(
    target_w: i32,
    target_h: i32,
    intensity: f32,
    ui_scale: f32,
    theme: WinterTheme,
    cache: &'a mut CornerFrostCache,
) -> Option<PreparedCornerFrost<'a>> {
    if target_w <= 0
        || target_h <= 0
        || !intensity.is_finite()
        || !ui_scale.is_finite()
        || intensity <= 0.005
    {
        return None;
    }
    let intensity_u16 = intensity_to_u16(intensity);
    let entry = ensure_entry_and_premul(cache, target_w, target_h, ui_scale, theme, intensity_u16);
    let top_band_bottom = [entry.rects[0], entry.rects[1]]
        .into_iter()
        .filter(|r| !r.is_empty())
        .map(|r| r.bottom)
        .max()
        .unwrap_or(0);
    let bot_band_top = [entry.rects[2], entry.rects[3]]
        .into_iter()
        .filter(|r| !r.is_empty())
        .map(|r| r.top)
        .min()
        .unwrap_or(target_h);
    Some(PreparedCornerFrost {
        target_w,
        target_h,
        rects: entry.rects,
        premul_tiles: &entry.premul_tiles,
        top_band_bottom,
        bot_band_top,
    })
}

/// Fast-copies only the portions of cached premultiplied corner frost intersecting `clip_local`
/// (in local `[0, width) x [0, height)` pixel coordinates) onto already-zeroed destination rows.
#[cfg(test)]
pub(crate) fn copy_corner_frost_clipped_onto_zeroed(
    target: &mut BgraTarget<'_>,
    clip_local: Rect,
    intensity: f32,
    ui_scale: f32,
    theme: WinterTheme,
    cache: &mut CornerFrostCache,
) {
    if clip_local.is_empty()
        || !intensity.is_finite()
        || !ui_scale.is_finite()
        || intensity <= 0.005
    {
        return;
    }
    let Some((target_w, target_h)) = validate_target(target) else {
        return;
    };
    let Some(clipped_arg) = clip_local.intersect(Rect::new(0, 0, target_w, target_h)) else {
        return;
    };

    let intensity_u16 = intensity_to_u16(intensity);
    let entry = ensure_entry_and_premul(cache, target_w, target_h, ui_scale, theme, intensity_u16);

    for (corner_idx, rect) in entry.rects.iter().enumerate() {
        let Some(ix) = rect.intersect(clipped_arg) else {
            continue;
        };
        let tile_w = rect.width() as usize;
        let tile_h = rect.height() as usize;
        let tile = &entry.premul_tiles[corner_idx];
        if tile.len() < tile_w * tile_h * 4 {
            continue;
        }
        let copy_bytes = (ix.width() as usize) * 4;
        let tx0 = (ix.left - rect.left) as usize;
        let lx0 = ix.left as usize;

        for gy in ix.top..ix.bottom {
            let ty = (gy - rect.top) as usize;
            let src_off = (ty * tile_w + tx0) * 4;
            let dst_off = (gy as usize) * target.stride + lx0 * 4;
            target.bytes[dst_off..dst_off + copy_bytes]
                .copy_from_slice(&tile[src_off..src_off + copy_bytes]);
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
    fn large_cached_corner_tiles_match_stateless_render_for_all_themes() {
        let screen = Rect::new(-1360, 0, 0, 1360);
        let stride = 1360 * 4;
        let mut cached = vec![0; 1360 * stride];
        let mut stateless = vec![0; 1360 * stride];
        let mut cache = CornerFrostCache::default();

        for theme in WinterTheme::ALL {
            cached.fill(0);
            stateless.fill(0);
            draw_corner_frost_cached(
                &mut BgraTarget {
                    screen,
                    stride,
                    bytes: &mut cached,
                },
                0.45,
                2.0,
                theme,
                &mut cache,
            );
            draw_corner_frost(
                &mut BgraTarget {
                    screen,
                    stride,
                    bytes: &mut stateless,
                },
                0.45,
                2.0,
                theme,
            );
            assert_eq!(cached, stateless, "{theme:?}");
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

    #[test]
    fn corner_frost_decays_smoothly_without_high_contrast_concentric_rings() {
        let screen = Rect::new(0, 0, 400, 400);
        let stride = 400 * 4;
        let mut bytes = vec![0u8; 400 * stride];

        draw_corner_frost(
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut bytes,
            },
            0.35,
            1.0,
            WinterTheme::ClassicFrost,
        );

        assert_premul_invariant(&bytes);

        let diag_alphas: Vec<i32> = (0..66usize)
            .map(|d| i32::from(bytes[d * stride + d * 4 + 3]))
            .collect();
        let inner_avg = diag_alphas[0..22].iter().sum::<i32>() as f64 / 22.0;
        let mid_avg = diag_alphas[22..44].iter().sum::<i32>() as f64 / 22.0;
        let outer_avg = diag_alphas[44..66].iter().sum::<i32>() as f64 / 22.0;

        assert!(
            inner_avg > mid_avg && mid_avg > outer_avg,
            "expected monotonic average corner fade along diagonal: inner={inner_avg:.1}, mid={mid_avg:.1}, outer={outer_avg:.1}"
        );

        let max_step = diag_alphas
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .max()
            .unwrap_or(0);
        assert!(
            max_step <= 8,
            "expected smooth corner frost gradient without concentric ring bands, max diagonal alpha step={max_step}"
        );
    }

    #[test]
    fn fast_zeroed_and_tiled_copies_match_draw_corner_frost_bit_for_bit() {
        use super::{copy_corner_frost_cached_onto_zeroed, copy_corner_frost_clipped_onto_zeroed};

        let screen = Rect::new(-160, 0, 160, 180); // 320x180
        let w = screen.width();
        let h = screen.height();
        let stride = (w as usize) * 4 + 8;
        let mut cache = CornerFrostCache::default();

        for (idx, theme) in WinterTheme::ALL.iter().copied().enumerate() {
            for intensity in [0.35_f32, 0.80_f32] {
                let scale = if idx.is_multiple_of(2) { 1.0 } else { 1.5 };
                let mut ref_buf = vec![0u8; (h as usize) * stride];
                let mut full_copy_buf = vec![0u8; (h as usize) * stride];
                let mut tiled_copy_buf = vec![0u8; (h as usize) * stride];

                draw_corner_frost(
                    &mut BgraTarget {
                        screen,
                        stride,
                        bytes: &mut ref_buf,
                    },
                    intensity,
                    scale,
                    theme,
                );
                copy_corner_frost_cached_onto_zeroed(
                    &mut BgraTarget {
                        screen,
                        stride,
                        bytes: &mut full_copy_buf,
                    },
                    intensity,
                    scale,
                    theme,
                    &mut cache,
                );

                // Reconstruct across 64x64 disjoint local tiles.
                let mut y = 0;
                while y < h {
                    let mut x = 0;
                    while x < w {
                        let clip = Rect::new(x, y, (x + 64).min(w), (y + 64).min(h));
                        copy_corner_frost_clipped_onto_zeroed(
                            &mut BgraTarget {
                                screen,
                                stride,
                                bytes: &mut tiled_copy_buf,
                            },
                            clip,
                            intensity,
                            scale,
                            theme,
                            &mut cache,
                        );
                        x += 64;
                    }
                    y += 64;
                }

                assert_eq!(full_copy_buf, ref_buf);
                assert_eq!(tiled_copy_buf, ref_buf);
            }
        }
    }

    #[test]
    fn classic_frost_is_perceptibly_visible_over_win11_light_backdrop() {
        let screen = Rect::new(0, 0, 320, 240);
        let stride = 320 * 4;
        let mut frost_buf = vec![0u8; 240 * stride];
        draw_corner_frost(
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut frost_buf,
            },
            0.30,
            1.5,
            WinterTheme::ClassicFrost,
        );

        let bg = [237u8, 244u8, 252u8]; // Win11 Light backdrop (#EDF4FC)
        let mut max_channel_delta = 0u8;
        for px in frost_buf.as_chunks::<4>().0 {
            let a = px[3];
            if a == 0 {
                continue;
            }
            let inv = u16::from(255u8 - a);
            let out_r = (u16::from(px[2]) + (u16::from(bg[0]) * inv + 127) / 255).min(255) as u8;
            let out_g = (u16::from(px[1]) + (u16::from(bg[1]) * inv + 127) / 255).min(255) as u8;
            let out_b = (u16::from(px[0]) + (u16::from(bg[2]) * inv + 127) / 255).min(255) as u8;
            max_channel_delta = max_channel_delta
                .max(out_r.abs_diff(bg[0]))
                .max(out_g.abs_diff(bg[1]))
                .max(out_b.abs_diff(bg[2]));
        }
        assert!(
            max_channel_delta >= 6,
            "expected ClassicFrost over #EDF4FC light sky to produce >= 6 RGB delta, got {max_channel_delta}"
        );
    }

    #[test]
    fn all_winter_themes_corner_frost_visible_on_win11_light_backdrop() {
        let screen = Rect::new(0, 0, 320, 240);
        let stride = 320 * 4;
        let bg = [243u8, 246u8, 250u8];
        for theme in WinterTheme::ALL {
            let mut frost_buf = vec![0u8; 240 * stride];
            draw_corner_frost(
                &mut BgraTarget {
                    screen,
                    stride,
                    bytes: &mut frost_buf,
                },
                0.30,
                1.5,
                theme,
            );
            // Center pixel must stay completely clear.
            let center_off = (120 * stride) + (160 * 4);
            assert_eq!(frost_buf[center_off + 3], 0);

            let mut max_delta = 0u8;
            for px in frost_buf.as_chunks::<4>().0 {
                let a = px[3];
                assert!(px[0] <= a && px[1] <= a && px[2] <= a);
                if a == 0 {
                    continue;
                }
                let inv = u16::from(255u8 - a);
                let out_r =
                    (u16::from(px[2]) + (u16::from(bg[0]) * inv + 127) / 255).min(255) as u8;
                let out_g =
                    (u16::from(px[1]) + (u16::from(bg[1]) * inv + 127) / 255).min(255) as u8;
                let out_b =
                    (u16::from(px[0]) + (u16::from(bg[2]) * inv + 127) / 255).min(255) as u8;
                max_delta = max_delta
                    .max(out_r.abs_diff(bg[0]))
                    .max(out_g.abs_diff(bg[1]))
                    .max(out_b.abs_diff(bg[2]));
            }
            assert!(
                max_delta >= 8,
                "expected {theme:?} corner frost over Win11 light backdrop to reach >= 8 RGB delta, got {max_delta}"
            );
        }
    }
}
