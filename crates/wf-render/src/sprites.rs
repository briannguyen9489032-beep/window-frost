//! Procedural 32x32 snowflake alpha sprites (original, zero third-party assets).

use std::f32::consts::{FRAC_PI_3, FRAC_PI_6};
use std::sync::OnceLock;
use wf_core::{DepthLayer, WinterTheme};

pub const SPRITE_SIZE: usize = 32;
pub const SPRITE_COUNT: usize = 8;
pub(crate) const HERO_SIZE: usize = 128;
pub(crate) const HERO_MID_SIZE: usize = 64;

pub type SpriteMask = [u8; SPRITE_SIZE * SPRITE_SIZE];
pub(crate) type HeroSpriteMask = [u8; HERO_SIZE * HERO_SIZE];
pub(crate) type HeroMidMask = [u8; HERO_MID_SIZE * HERO_MID_SIZE];

struct HeroAtlas {
    hi: Box<[HeroSpriteMask; 4]>,
    mid: Box<[HeroMidMask; 4]>,
    hi_max_uv_r_sq: [f32; 4],
    mid_max_uv_r_sq: [f32; 4],
}

static SHARED_SPRITES: OnceLock<[SpriteMask; SPRITE_COUNT]> = OnceLock::new();
static SHARED_HERO_ATLAS: OnceLock<HeroAtlas> = OnceLock::new();

/// Builds 8 procedural 32x32 snowflake alpha masks.
pub fn build_sprites() -> [SpriteMask; SPRITE_COUNT] {
    [
        build_soft_bokeh_orb(),
        build_winter_crystal_star(),
        build_hex_frost_crystal(),
        build_ice_sparkle_mote(),
        build_delicate_fern_crystal(),
        build_frost_blossom_crystal(),
        build_fluffy_powder_puff(),
        build_twin_barbed_star(),
    ]
}

/// Builds smoothly dilated perimeter masks from the 8 procedural sprites for tiny far flakes.
pub(crate) fn build_sprite_halos(
    sprites: &[SpriteMask; SPRITE_COUNT],
) -> [SpriteMask; SPRITE_COUNT] {
    let mut halos = [[0u8; SPRITE_SIZE * SPRITE_SIZE]; SPRITE_COUNT];
    let offsets: Vec<(isize, isize, f32)> = (-2isize..=2)
        .flat_map(|dy| {
            (-2isize..=2).filter_map(move |dx| {
                let dist = ((dx * dx + dy * dy) as f32).sqrt();
                if dist <= 2.2 {
                    let weight = (1.0 - dist / 2.4).clamp(0.0, 1.0);
                    Some((dx, dy, weight))
                } else {
                    None
                }
            })
        })
        .collect();

    for (sprite_idx, sprite) in sprites.iter().enumerate() {
        let halo = &mut halos[sprite_idx];
        for y in 0..SPRITE_SIZE {
            for x in 0..SPRITE_SIZE {
                let mut best = 0.0f32;
                for &(dx, dy, weight) in &offsets {
                    let sx = x as isize + dx;
                    let sy = y as isize + dy;
                    if sx < 0 || sy < 0 || sx >= SPRITE_SIZE as isize || sy >= SPRITE_SIZE as isize
                    {
                        continue;
                    }
                    let sample = f32::from(sprite[(sy as usize) * SPRITE_SIZE + (sx as usize)]);
                    best = best.max(sample * weight);
                }
                halo[y * SPRITE_SIZE + x] = best.clamp(0.0, 255.0).round() as u8;
            }
        }
        // Keep exact corner pixels transparent for clean bilinear clamping.
        halo[0] = 0;
        halo[SPRITE_SIZE - 1] = 0;
        halo[(SPRITE_SIZE - 1) * SPRITE_SIZE] = 0;
        halo[SPRITE_SIZE * SPRITE_SIZE - 1] = 0;
    }

    halos
}

/// Computes a square mask's rotation-invariant squared UV radius bound (including bilinear filter
/// margin) so pixels outside the circle are guaranteed to sample zero alpha.
pub(crate) fn compute_mask_max_uv_radius_sq(mask: &[u8], size: usize) -> f32 {
    let center = (size as f32) * 0.5 - 0.5;
    let mut max_r_sq = 0.0_f32;
    for y in 0..size {
        let dy = y as f32 - center;
        let row = y * size;
        for x in 0..size {
            if mask[row + x] != 0 {
                let dx = x as f32 - center;
                let r_sq = dx * dx + dy * dy;
                if r_sq > max_r_sq {
                    max_r_sq = r_sq;
                }
            }
        }
    }
    let r_with_margin = max_r_sq.sqrt() + 1.5;
    let uv_r = r_with_margin / (size as f32);
    (uv_r * uv_r).min(0.5)
}

/// Computes each sprite's rotation-invariant squared UV radius bound (including bilinear filter
/// margin) so pixels outside the circle are guaranteed to sample zero alpha.
pub(crate) fn compute_sprite_max_uv_radius_sq(
    sprites: &[SpriteMask; SPRITE_COUNT],
) -> [f32; SPRITE_COUNT] {
    let mut bounds = [0.5_f32; SPRITE_COUNT];
    for (idx, sprite) in sprites.iter().enumerate() {
        bounds[idx] = compute_mask_max_uv_radius_sq(sprite, SPRITE_SIZE);
    }
    bounds
}

/// Returns soft 3D bottom-right snow-belly `(B, G, R)` shading per theme and depth layer.
#[inline]
pub(crate) fn flake_shade_bgr(theme: WinterTheme, depth: DepthLayer) -> (u8, u8, u8) {
    match theme {
        WinterTheme::ClassicFrost | WinterTheme::MoonlitSilver | WinterTheme::HolidaySparkle => {
            match depth {
                DepthLayer::Near => (238, 206, 174),
                DepthLayer::Mid => (232, 198, 164),
                DepthLayer::Far => (228, 194, 160),
            }
        }
        WinterTheme::ArcticAurora => (226, 224, 168),
        WinterTheme::CozyHearth => (186, 206, 226),
    }
}

/// Returns a theme- and depth-tuned cool winter-slate directional shadow `(B, G, R)` color.
#[inline]
pub(crate) fn flake_halo_bgr(theme: WinterTheme, depth: DepthLayer) -> (u8, u8, u8) {
    match theme {
        WinterTheme::ClassicFrost | WinterTheme::MoonlitSilver | WinterTheme::HolidaySparkle => {
            match depth {
                DepthLayer::Near => (172, 130, 92),
                DepthLayer::Mid => (164, 122, 86),
                DepthLayer::Far => (166, 124, 88),
            }
        }
        WinterTheme::ArcticAurora => (162, 142, 92),
        WinterTheme::CozyHearth => (128, 142, 162),
    }
}

/// Returns a lazily initialized shared sprite atlas for stateless draw helpers.
pub(crate) fn shared_sprites() -> &'static [SpriteMask; SPRITE_COUNT] {
    SHARED_SPRITES.get_or_init(build_sprites)
}

fn build_hero_atlas() -> HeroAtlas {
    let heroes = build_hero_crystals();
    let mut hi = Box::new([[0u8; HERO_SIZE * HERO_SIZE]; 4]);
    let mut mid = Box::new([[0u8; HERO_MID_SIZE * HERO_MID_SIZE]; 4]);
    let mut hi_max_uv_r_sq = [0.5_f32; 4];
    let mut mid_max_uv_r_sq = [0.5_f32; 4];

    for (i, src) in heroes.iter().enumerate() {
        let len = hi[i].len().min(src.len());
        hi[i][..len].copy_from_slice(&src[..len]);
        hi_max_uv_r_sq[i] = compute_mask_max_uv_radius_sq(&hi[i], HERO_SIZE);

        let dst = &mut mid[i];
        for y in 0..HERO_MID_SIZE {
            let sy0 = (y * 2) * HERO_SIZE;
            let sy1 = sy0 + HERO_SIZE;
            let dy = y * HERO_MID_SIZE;
            for x in 0..HERO_MID_SIZE {
                let sx = x * 2;
                let sum = u16::from(hi[i][sy0 + sx])
                    + u16::from(hi[i][sy0 + sx + 1])
                    + u16::from(hi[i][sy1 + sx])
                    + u16::from(hi[i][sy1 + sx + 1]);
                dst[dy + x] = ((sum + 2) >> 2) as u8;
            }
        }
        dst[0] = 0;
        dst[HERO_MID_SIZE - 1] = 0;
        dst[(HERO_MID_SIZE - 1) * HERO_MID_SIZE] = 0;
        dst[HERO_MID_SIZE * HERO_MID_SIZE - 1] = 0;
        mid_max_uv_r_sq[i] = compute_mask_max_uv_radius_sq(dst, HERO_MID_SIZE);
    }

    HeroAtlas {
        hi,
        mid,
        hi_max_uv_r_sq,
        mid_max_uv_r_sq,
    }
}

#[inline]
const fn hero_slot_for_index(sprite_idx: usize) -> Option<usize> {
    match sprite_idx {
        1 => Some(0),
        4 => Some(1),
        5 => Some(2),
        7 => Some(3),
        _ => None,
    }
}

/// Returns a `128x128` high-resolution crystal mask for large crystal sprites (`1, 4, 5, 7`).
#[cfg(test)]
pub(crate) fn hero_sprite_for_index(sprite_idx: usize) -> Option<&'static [u8]> {
    let slot = hero_slot_for_index(sprite_idx)?;
    let atlas = SHARED_HERO_ATLAS.get_or_init(build_hero_atlas);
    Some(&atlas.hi[slot][..])
}

/// Returns a `128x128` high-resolution crystal mask and its tight squared UV bound.
pub(crate) fn hero_hi_for_index(sprite_idx: usize) -> Option<(&'static HeroSpriteMask, f32)> {
    let slot = hero_slot_for_index(sprite_idx)?;
    let atlas = SHARED_HERO_ATLAS.get_or_init(build_hero_atlas);
    Some((&atlas.hi[slot], atlas.hi_max_uv_r_sq[slot]))
}

/// Returns a `64x64` mip-mapped crystal mask and its tight squared UV bound.
pub(crate) fn hero_mid_for_index(sprite_idx: usize) -> Option<(&'static HeroMidMask, f32)> {
    let slot = hero_slot_for_index(sprite_idx)?;
    let atlas = SHARED_HERO_ATLAS.get_or_init(build_hero_atlas);
    Some((&atlas.mid[slot], atlas.mid_max_uv_r_sq[slot]))
}

/// Returns a theme- and depth-tinted `(B, G, R)` color for a snowflake sprite.
#[inline]
pub(crate) fn flake_tint_bgr(theme: WinterTheme, depth: DepthLayer, sprite: u8) -> (u8, u8, u8) {
    match theme {
        WinterTheme::ClassicFrost => match depth {
            DepthLayer::Far => (255, 238, 222),
            DepthLayer::Mid => (255, 246, 236),
            DepthLayer::Near => (255, 252, 248),
        },
        WinterTheme::ArcticAurora => match depth {
            DepthLayer::Far => (240, 250, 206),
            DepthLayer::Mid => (246, 255, 228),
            DepthLayer::Near => (250, 255, 242),
        },
        WinterTheme::MoonlitSilver => match depth {
            DepthLayer::Far => (250, 236, 224),
            DepthLayer::Mid => (254, 246, 240),
            DepthLayer::Near => (255, 252, 248),
        },
        WinterTheme::CozyHearth => match depth {
            DepthLayer::Far => (226, 242, 255),
            DepthLayer::Mid => (238, 248, 255),
            DepthLayer::Near => (246, 252, 255),
        },
        WinterTheme::HolidaySparkle => match (depth, sprite % 7) {
            (DepthLayer::Mid | DepthLayer::Near, 1) => (116, 214, 255), // warm gold crystal glint
            (DepthLayer::Mid | DepthLayer::Near, 3) => (174, 150, 255), // crimson-rose crystal glint
            (DepthLayer::Mid | DepthLayer::Near, 5) => (182, 240, 170), // pine-emerald crystal glint
            (DepthLayer::Far, _) => (255, 244, 236),
            (DepthLayer::Mid, _) => (255, 250, 248),
            (DepthLayer::Near, _) => (255, 254, 253),
        },
    }
}

/// Samples a `32x32` alpha mask with bilinear interpolation in texel space (`sx = u * 32 - 0.5`).
#[inline(always)]
pub(crate) fn sample_sprite_bilinear_texel(sprite: &SpriteMask, sx: f32, sy: f32) -> u8 {
    let x0 = sx.floor() as isize;
    let y0 = sy.floor() as isize;
    if x0 < -1 || y0 < -1 || x0 >= SPRITE_SIZE as isize || y0 >= SPRITE_SIZE as isize {
        return 0;
    }
    let fx = ((sx - (x0 as f32)) * 256.0) as u32;
    let fy = ((sy - (y0 as f32)) * 256.0) as u32;
    let inv_fx = 256 - fx;
    let inv_fy = 256 - fy;

    if x0 >= 0 && x0 < (SPRITE_SIZE as isize - 1) && y0 >= 0 && y0 < (SPRITE_SIZE as isize - 1) {
        let row0 = (y0 as usize) * SPRITE_SIZE + (x0 as usize);
        let row1 = row0 + SPRITE_SIZE;
        let c00 = u32::from(sprite[row0]);
        let c10 = u32::from(sprite[row0 + 1]);
        let c01 = u32::from(sprite[row1]);
        let c11 = u32::from(sprite[row1 + 1]);
        let top = c00 * inv_fx + c10 * fx;
        let bot = c01 * inv_fx + c11 * fx;
        ((top * inv_fy + bot * fy + 32_768) >> 16) as u8
    } else {
        let sample = |x: isize, y: isize| -> u32 {
            if x < 0 || y < 0 || x >= SPRITE_SIZE as isize || y >= SPRITE_SIZE as isize {
                0
            } else {
                u32::from(sprite[(y as usize) * SPRITE_SIZE + (x as usize)])
            }
        };
        let top = sample(x0, y0) * inv_fx + sample(x0 + 1, y0) * fx;
        let bot = sample(x0, y0 + 1) * inv_fx + sample(x0 + 1, y0 + 1) * fx;
        ((top * inv_fy + bot * fy + 32_768) >> 16) as u8
    }
}

/// Samples a square `size x size` alpha mask with 16.16 fixed-point texel coordinates.
#[cfg(test)]
#[inline(always)]
pub(crate) fn sample_mask_bilinear_fp16(sprite: &[u8], size: usize, sx_fp: i32, sy_fp: i32) -> u8 {
    let x0 = (sx_fp >> 16) as isize;
    let y0 = (sy_fp >> 16) as isize;
    if (x0 as usize) < (size - 1) && (y0 as usize) < (size - 1) {
        let fx = ((sx_fp >> 8) & 0xFF) as u32;
        let fy = ((sy_fp >> 8) & 0xFF) as u32;
        let inv_fx = 256 - fx;
        let inv_fy = 256 - fy;
        let row0 = (y0 as usize) * size + (x0 as usize);
        let row1 = row0 + size;
        let c00 = u32::from(sprite[row0]);
        let c10 = u32::from(sprite[row0 + 1]);
        let c01 = u32::from(sprite[row1]);
        let c11 = u32::from(sprite[row1 + 1]);
        let top = c00 * inv_fx + c10 * fx;
        let bot = c01 * inv_fx + c11 * fx;
        ((top * inv_fy + bot * fy + 32_768) >> 16) as u8
    } else if x0 >= -1 && y0 >= -1 && x0 < size as isize && y0 < size as isize {
        let fx = ((sx_fp >> 8) & 0xFF) as u32;
        let fy = ((sy_fp >> 8) & 0xFF) as u32;
        let inv_fx = 256 - fx;
        let inv_fy = 256 - fy;
        let sample = |x: isize, y: isize| -> u32 {
            if x < 0 || y < 0 || x >= size as isize || y >= size as isize {
                0
            } else {
                u32::from(sprite[(y as usize) * size + (x as usize)])
            }
        };
        let top = sample(x0, y0) * inv_fx + sample(x0 + 1, y0) * fx;
        let bot = sample(x0, y0 + 1) * inv_fx + sample(x0 + 1, y0 + 1) * fx;
        ((top * inv_fy + bot * fy + 32_768) >> 16) as u8
    } else {
        0
    }
}

/// Samples a compile-time power-of-two square alpha mask (`SIZE = 1 << SHIFT`, `LEN = SIZE * SIZE`)
/// with 16.16 fixed-point texel coordinates, zero bounds checks on the interior path, and a
/// sparse-texel early out.
#[inline(always)]
pub(crate) fn sample_pow2_bilinear_fp16<const SHIFT: u32, const SIZE: usize, const LEN: usize>(
    sprite: &[u8; LEN],
    sx_fp: i32,
    sy_fp: i32,
) -> u8 {
    const {
        assert!(SIZE == (1usize << SHIFT) && LEN == SIZE * SIZE);
    }
    let x0_u = (sx_fp >> 16) as u32;
    let y0_u = (sy_fp >> 16) as u32;
    if x0_u < (SIZE as u32 - 1) && y0_u < (SIZE as u32 - 1) {
        let row0 = ((y0_u as usize) << SHIFT) | (x0_u as usize);
        let row1 = row0 + SIZE;
        let c00 = sprite[row0];
        let c10 = sprite[row0 + 1];
        let c01 = sprite[row1];
        let c11 = sprite[row1 + 1];
        if (c00 | c10 | c01 | c11) == 0 {
            return 0;
        }
        let fx = ((sx_fp >> 8) & 0xFF) as u32;
        let fy = ((sy_fp >> 8) & 0xFF) as u32;
        let inv_fx = 256 - fx;
        let inv_fy = 256 - fy;
        let top = u32::from(c00) * inv_fx + u32::from(c10) * fx;
        let bot = u32::from(c01) * inv_fx + u32::from(c11) * fx;
        ((top * inv_fy + bot * fy + 32_768) >> 16) as u8
    } else {
        let x0 = (sx_fp >> 16) as isize;
        let y0 = (sy_fp >> 16) as isize;
        if x0 >= -1 && y0 >= -1 && x0 < SIZE as isize && y0 < SIZE as isize {
            let fx = ((sx_fp >> 8) & 0xFF) as u32;
            let fy = ((sy_fp >> 8) & 0xFF) as u32;
            let inv_fx = 256 - fx;
            let inv_fy = 256 - fy;
            let sample = |x: isize, y: isize| -> u32 {
                if x < 0 || y < 0 || x >= SIZE as isize || y >= SIZE as isize {
                    0
                } else {
                    u32::from(sprite[((y as usize) << SHIFT) | (x as usize)])
                }
            };
            let top = sample(x0, y0) * inv_fx + sample(x0 + 1, y0) * fx;
            let bot = sample(x0, y0 + 1) * inv_fx + sample(x0 + 1, y0 + 1) * fx;
            ((top * inv_fy + bot * fy + 32_768) >> 16) as u8
        } else {
            0
        }
    }
}

/// Samples a `32x32` alpha mask with 16.16 fixed-point texel coordinates.
#[inline(always)]
pub(crate) fn sample_sprite_bilinear_fp16(sprite: &SpriteMask, sx_fp: i32, sy_fp: i32) -> u8 {
    sample_pow2_bilinear_fp16::<5, SPRITE_SIZE, { SPRITE_SIZE * SPRITE_SIZE }>(sprite, sx_fp, sy_fp)
}

/// Precomputes bit-identical vertical bilinear sums across row `y0 = sy_fp >> 16` for unrotated
/// (`sin_a == 0`) horizontal scans on a power-of-two fixed-size mask (`out.len() >= SIZE + 2`).
#[inline]
pub(crate) fn precompute_unrotated_row_v_pow2<
    const SHIFT: u32,
    const SIZE: usize,
    const LEN: usize,
>(
    sprite: &[u8; LEN],
    sy_fp: i32,
    out: &mut [u32],
) -> bool {
    const {
        assert!(SIZE == (1usize << SHIFT) && LEN == SIZE * SIZE);
    }
    if out.len() < SIZE + 2 {
        return false;
    }
    let y0 = (sy_fp >> 16) as isize;
    if y0 < -1 || y0 >= SIZE as isize {
        return false;
    }
    let fy = ((sy_fp >> 8) & 0xFF) as u32;
    let inv_fy = 256 - fy;
    let out = &mut out[..SIZE + 2];
    out[0] = 0;
    out[SIZE + 1] = 0;
    if y0 >= 0 && (y0 + 1) < SIZE as isize {
        let row0 = (y0 as usize) << SHIFT;
        let row1 = row0 + SIZE;
        for x in 0..SIZE {
            out[x + 1] = u32::from(sprite[row0 + x]) * inv_fy + u32::from(sprite[row1 + x]) * fy;
        }
    } else if y0 == -1 {
        for x in 0..SIZE {
            out[x + 1] = u32::from(sprite[x]) * fy;
        }
    } else {
        let row0 = (SIZE - 1) << SHIFT;
        for x in 0..SIZE {
            out[x + 1] = u32::from(sprite[row0 + x]) * inv_fy;
        }
    }
    true
}

/// Completes the horizontal bilinear pass from a scanline table filled by
/// [`precompute_unrotated_row_v_pow2`], matching [`sample_pow2_bilinear_fp16`] bit-for-bit.
#[inline(always)]
pub(crate) fn sample_unrotated_col_v_pow2<const SIZE: usize>(row_v: &[u32], sx_fp: i32) -> u8 {
    let x0 = (sx_fp >> 16) as isize;
    if x0 < -1 || x0 >= SIZE as isize {
        return 0;
    }
    let idx = (x0 + 1) as usize;
    if idx + 1 >= row_v.len() {
        return 0;
    }
    let fx = ((sx_fp >> 8) & 0xFF) as u32;
    let inv_fx = 256 - fx;
    ((row_v[idx] * inv_fx + row_v[idx + 1] * fx + 32_768) >> 16) as u8
}

/// Precomputes bit-identical vertical bilinear sums across row `y0 = sy_fp >> 16` for unrotated
/// (`sin_a == 0`) horizontal scans (`out[x + 1]` stores `top[x]*inv_fy + bot[x]*fy` for `x = -1..=32`).
#[cfg(test)]
#[inline]
pub(crate) fn precompute_unrotated_row_v(
    sprite: &SpriteMask,
    sy_fp: i32,
    out: &mut [u32; SPRITE_SIZE + 2],
) -> bool {
    precompute_unrotated_row_v_pow2::<5, SPRITE_SIZE, { SPRITE_SIZE * SPRITE_SIZE }>(
        sprite, sy_fp, out,
    )
}

/// Completes the horizontal bilinear pass from a scanline table filled by
/// [`precompute_unrotated_row_v`], matching [`sample_sprite_bilinear_fp16`] bit-for-bit.
#[cfg(test)]
#[inline(always)]
pub(crate) fn sample_unrotated_col_v(row_v: &[u32; SPRITE_SIZE + 2], sx_fp: i32) -> u8 {
    sample_unrotated_col_v_pow2::<SPRITE_SIZE>(row_v, sx_fp)
}

/// Samples a `32x32` alpha mask with bilinear interpolation in normalized `[0, 1)` UV space.
#[inline]
pub(crate) fn sample_sprite_bilinear(sprite: &SpriteMask, u: f32, v: f32) -> u8 {
    let sx = u * (SPRITE_SIZE as f32) - 0.5;
    let sy = v * (SPRITE_SIZE as f32) - 0.5;
    sample_sprite_bilinear_texel(sprite, sx, sy)
}

#[inline]
fn aa_coverage(dist: f32, half_width: f32, feather: f32) -> f32 {
    (1.0 - (dist - half_width).max(0.0) / feather).clamp(0.0, 1.0)
}

#[inline]
fn segment_dist(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> (f32, f32) {
    let abx = bx - ax;
    let aby = by - ay;
    let len_sq = abx * abx + aby * aby;
    if len_sq <= 1e-6 {
        return ((px - ax).hypot(py - ay), 0.0);
    }
    let t = (((px - ax) * abx + (py - ay) * aby) / len_sq).clamp(0.0, 1.0);
    let cx = ax + abx * t;
    let cy = ay + aby * t;
    ((px - cx).hypot(py - cy), t)
}

#[inline]
fn fold_sixfold(dx: f32, dy: f32) -> (f32, f32, f32, f32) {
    let r = dx.hypot(dy);
    let theta = dy.atan2(dx).rem_euclid(FRAC_PI_3);
    let a = (theta - FRAC_PI_6).abs();
    let u = r * a.cos();
    let v = r * a.sin();
    (r, a, u, v)
}

fn build_soft_bokeh_orb() -> SpriteMask {
    let mut mask = [0u8; SPRITE_SIZE * SPRITE_SIZE];
    let center = 16.0f32;
    let max_r = 14.5f32;
    for y in 0..SPRITE_SIZE {
        for x in 0..SPRITE_SIZE {
            let dx = x as f32 + 0.5 - center;
            let dy = y as f32 + 0.5 - center;
            let d = (dx * dx + dy * dy).sqrt() / max_r;
            let alpha = if d >= 1.0 {
                0.0
            } else {
                let s = 1.0 - d * d;
                s.powf(2.2) * 255.0
            };
            mask[y * SPRITE_SIZE + x] = alpha.round() as u8;
        }
    }
    mask
}

fn build_winter_crystal_star() -> SpriteMask {
    let mut mask = [0u8; SPRITE_SIZE * SPRITE_SIZE];
    let center = 16.0f32;
    let max_r = 14.5f32;
    let chevrons = [
        (4.6f32, 0.0f32, 7.0f32, 2.7f32, 0.44f32),
        (8.4f32, 0.0f32, 10.5f32, 2.2f32, 0.38f32),
    ];

    for y in 0..SPRITE_SIZE {
        for x in 0..SPRITE_SIZE {
            let dx = x as f32 + 0.5 - center;
            let dy = y as f32 + 0.5 - center;
            let (r, _a, u, v) = fold_sixfold(dx, dy);
            if r >= max_r {
                continue;
            }

            let tip_fade = ((max_r - r) / 1.1).clamp(0.0, 1.0);
            let (arm_d, arm_t) = segment_dist(u, v, 0.0, 0.0, 13.4, 0.0);
            let arm_hw = 0.62 - 0.22 * arm_t;
            let arm = aa_coverage(arm_d, arm_hw, 0.62) * (1.0 - 0.12 * arm_t);

            let mut chev_cov = 0.0f32;
            for &(ax, ay, bx, by, hw) in &chevrons {
                let (d, t) = segment_dist(u, v, ax, ay, bx, by);
                let c = aa_coverage(d, hw, 0.62) * (1.0 - 0.24 * t);
                chev_cov = chev_cov.max(c);
            }

            let core = (1.0 - r / 2.5).clamp(0.0, 1.0).powf(1.15);
            let intensity = (arm.max(chev_cov).max(core) * tip_fade).clamp(0.0, 1.0);
            mask[y * SPRITE_SIZE + x] = (intensity * 255.0).round() as u8;
        }
    }
    mask
}

fn build_hex_frost_crystal() -> SpriteMask {
    let mut mask = [0u8; SPRITE_SIZE * SPRITE_SIZE];
    let center = 16.0f32;
    let max_r = 14.0f32;
    let sqrt3_over_2 = 0.866_025_4f32;
    for y in 0..SPRITE_SIZE {
        for x in 0..SPRITE_SIZE {
            let px = (x as f32 + 0.5 - center).abs();
            let py = (y as f32 + 0.5 - center).abs();
            let hex_d = (px * sqrt3_over_2 + py * 0.5).max(py) / max_r;
            if hex_d >= 1.0 {
                continue;
            }
            let r = (px * px + py * py).sqrt() / max_r;
            let facet = (1.0 - hex_d).clamp(0.0, 1.0).powf(1.4);
            let core = (1.0 - r * 1.4).clamp(0.0, 1.0).powf(1.8) * 0.45;
            let intensity = (facet * 0.78 + core).clamp(0.0, 1.0);
            mask[y * SPRITE_SIZE + x] = (intensity * 255.0).round() as u8;
        }
    }
    mask
}

fn build_ice_sparkle_mote() -> SpriteMask {
    let mut mask = [0u8; SPRITE_SIZE * SPRITE_SIZE];
    let center = 16.0f32;
    let max_r = 13.5f32;
    for y in 0..SPRITE_SIZE {
        for x in 0..SPRITE_SIZE {
            let dx = x as f32 + 0.5 - center;
            let dy = y as f32 + 0.5 - center;
            let r = (dx * dx + dy * dy).sqrt();
            if r >= max_r {
                continue;
            }
            let radial = (1.0 - r / max_r).clamp(0.0, 1.0);
            let core = (1.0 - r / 5.0).clamp(0.0, 1.0).powf(1.4);
            let cross = ((dx.abs() / (r + 1.0)).powf(5.0) + (dy.abs() / (r + 1.0)).powf(5.0))
                .clamp(0.0, 1.0)
                * radial.powf(1.2)
                * 0.6;
            let intensity = (core + radial.powf(2.6) * 0.55 + cross).clamp(0.0, 1.0);
            mask[y * SPRITE_SIZE + x] = (intensity * 255.0).round() as u8;
        }
    }
    mask
}

fn build_delicate_fern_crystal() -> SpriteMask {
    let mut mask = [0u8; SPRITE_SIZE * SPRITE_SIZE];
    let center = 16.0f32;
    let max_r = 14.6f32;
    let sqrt3_over_2 = 0.866_025_4f32;
    // 4 pairs of delicate fern side-fronds along each of the 6 arms.
    let fronds = [
        (3.0f32, 0.0f32, 5.2f32, 2.3f32, 0.42f32),
        (5.6f32, 0.0f32, 8.8f32, 3.4f32, 0.42f32),
        (8.5f32, 0.0f32, 11.1f32, 2.7f32, 0.38f32),
        (10.9f32, 0.0f32, 12.6f32, 1.7f32, 0.34f32),
    ];

    for y in 0..SPRITE_SIZE {
        for x in 0..SPRITE_SIZE {
            let dx = x as f32 + 0.5 - center;
            let dy = y as f32 + 0.5 - center;
            let (r, _a, u, v) = fold_sixfold(dx, dy);
            if r >= max_r {
                continue;
            }

            let tip_fade = ((max_r - r) / 1.1).clamp(0.0, 1.0);
            let (arm_d, arm_t) = segment_dist(u, v, 0.0, 0.0, 14.0, 0.0);
            let arm_hw = 0.56 - 0.16 * arm_t;
            let arm = aa_coverage(arm_d, arm_hw, 0.58) * (1.0 - 0.10 * arm_t);

            let mut frond_cov = 0.0f32;
            for &(ax, ay, bx, by, hw) in &fronds {
                let (d, t) = segment_dist(u, v, ax, ay, bx, by);
                let c = aa_coverage(d, hw, 0.58) * (1.0 - 0.22 * t);
                frond_cov = frond_cov.max(c);
            }

            let hex_d = (dx.abs() * sqrt3_over_2 + dy.abs() * 0.5).max(dy.abs());
            let hex_plate = aa_coverage(hex_d, 2.2, 0.65) * 0.96;
            let core = (1.0 - r / 2.2).clamp(0.0, 1.0);
            let intensity =
                (arm.max(frond_cov).max(hex_plate).max(core) * tip_fade).clamp(0.0, 1.0);
            mask[y * SPRITE_SIZE + x] = (intensity * 255.0).round() as u8;
        }
    }
    mask
}

/// Builds a soft-feathered organic six-petalled frost blossom with smooth radial falloff.
fn build_frost_blossom_crystal() -> SpriteMask {
    let mut mask = [0u8; SPRITE_SIZE * SPRITE_SIZE];
    let center = 16.0f32;
    let max_r = 14.5f32;
    for y in 0..SPRITE_SIZE {
        for x in 0..SPRITE_SIZE {
            let dx = x as f32 + 0.5 - center;
            let dy = y as f32 + 0.5 - center;
            let (r, _a, u, v) = fold_sixfold(dx, dy);
            if r >= max_r {
                continue;
            }

            let radial_fade = (1.0 - (r / max_r).powi(2)).clamp(0.0, 1.0).powf(1.35);

            // Soft teardrop blossom petals with scalloped tips and gentle radial taper.
            let petal_width = 1.45 + 1.55 * (u / 11.8).clamp(0.0, 1.0).powf(0.8);
            let du = (u - 7.3) / 6.3;
            let dv = v / petal_width;
            let petal_d2 = du * du + dv * dv;
            let petal = if petal_d2 < 1.0 {
                (1.0 - petal_d2).powf(1.85) * 0.88
            } else {
                0.0
            };

            // Delicate glowing petal midrib and pearlescent blossom heart.
            let midrib = (1.0 - (v / 1.15).clamp(0.0, 1.0)).powf(2.0)
                * (1.0 - ((u - 7.2).abs() / 5.6).clamp(0.0, 1.0))
                * 0.28;
            let core = (1.0 - (r / 4.2).powi(2)).clamp(0.0, 1.0).powf(1.55) * 0.94;

            let intensity = ((core + petal * 0.85 + midrib) * radial_fade).clamp(0.0, 1.0);
            mask[y * SPRITE_SIZE + x] = (intensity * 255.0).round() as u8;
        }
    }
    mask
}

fn build_fluffy_powder_puff() -> SpriteMask {
    let mut mask = [0u8; SPRITE_SIZE * SPRITE_SIZE];
    let center = 16.0f32;
    let max_r = 14.6f32;

    // Three-fold symmetric lobe offsets keep the alpha centroid centered at (16, 16)
    // while giving a softly scalloped, cloud-like snow puff contour.
    let mut lobes = [(0.0f32, 0.0f32, 9.2f32, 0.92f32); 7];
    for i in 0..6 {
        let angle = (i as f32) * FRAC_PI_3 + 0.25;
        let (dist, lobe_r, weight) = if i % 2 == 0 {
            (6.0, 6.7, 0.84)
        } else {
            (5.4, 5.4, 0.72)
        };
        lobes[i + 1] = (angle.cos() * dist, angle.sin() * dist, lobe_r, weight);
    }

    for y in 0..SPRITE_SIZE {
        for x in 0..SPRITE_SIZE {
            let dx = x as f32 + 0.5 - center;
            let dy = y as f32 + 0.5 - center;
            let r = dx.hypot(dy);
            if r >= max_r {
                continue;
            }

            let mut complement = 1.0f32;
            for &(lx, ly, lr, w) in &lobes {
                let d = (dx - lx).hypot(dy - ly) / lr;
                if d < 1.0 {
                    let s = (1.0 - d * d).powf(1.75) * w;
                    complement *= 1.0 - s;
                }
            }
            let outer_fade = ((max_r - r) / 1.4).clamp(0.0, 1.0);
            let intensity = ((1.0 - complement) * outer_fade).clamp(0.0, 1.0);
            mask[y * SPRITE_SIZE + x] = (intensity * 255.0).round() as u8;
        }
    }
    mask
}

fn build_twin_barbed_star() -> SpriteMask {
    let mut mask = [0u8; SPRITE_SIZE * SPRITE_SIZE];
    let center = 16.0f32;
    let max_r = 14.6f32;
    let barbs = [
        (4.2f32, 0.0f32, 6.8f32, 3.1f32, 0.48f32),
        (7.4f32, 0.0f32, 10.2f32, 3.0f32, 0.44f32),
        (10.5f32, 0.0f32, 12.3f32, 1.8f32, 0.36f32),
    ];

    for y in 0..SPRITE_SIZE {
        for x in 0..SPRITE_SIZE {
            let dx = x as f32 + 0.5 - center;
            let dy = y as f32 + 0.5 - center;
            let (r, a, u, v) = fold_sixfold(dx, dy);
            if r >= max_r {
                continue;
            }

            let tip_fade = ((max_r - r) / 1.1).clamp(0.0, 1.0);
            let (arm_d, arm_t) = segment_dist(u, v, 0.0, 0.0, 14.1, 0.0);
            let arm_hw = 0.72 - 0.24 * arm_t;
            let arm = aa_coverage(arm_d, arm_hw, 0.60);

            let mut barb_cov = 0.0f32;
            for &(ax, ay, bx, by, hw) in &barbs {
                let (d, t) = segment_dist(u, v, ax, ay, bx, by);
                let c = aa_coverage(d, hw, 0.60) * (1.0 - 0.20 * t);
                barb_cov = barb_cov.max(c);
            }

            // Faceted hexagonal center crystal ring.
            let ring_d = (u - 2.9).abs();
            let ring_arm = if u <= 3.3 {
                aa_coverage(ring_d, 0.46, 0.55) * 0.92
            } else {
                0.0
            };

            // Short crisp inter-arm diamond needles midway between main arms.
            let inter_a = (FRAC_PI_6 - a).abs();
            let inter_u = r * inter_a.cos();
            let inter_v = r * inter_a.sin();
            let (inter_d, inter_t) = segment_dist(inter_u, inter_v, 0.0, 0.0, 5.4, 0.0);
            let inter = aa_coverage(inter_d, 0.42 * (1.0 - 0.38 * inter_t), 0.58) * 0.88;

            let core = (1.0 - r / 2.4).clamp(0.0, 1.0);
            let intensity =
                (arm.max(barb_cov).max(ring_arm).max(inter).max(core) * tip_fade).clamp(0.0, 1.0);
            mask[y * SPRITE_SIZE + x] = (intensity * 255.0).round() as u8;
        }
    }
    mask
}

fn build_hero_crystals() -> [Vec<u8>; 4] {
    [
        build_hero_ice_star_128(),
        build_hero_fern_dendrite_128(),
        build_hero_frost_blossom_128(),
        build_hero_ornate_star_128(),
    ]
}

#[inline]
fn faceted_hex_dist(dx: f32, dy: f32) -> f32 {
    const SQRT3_OVER_2: f32 = 0.866_025_4;
    let ax = dx.abs();
    let ay = dy.abs();
    (ax * SQRT3_OVER_2 + ay * 0.5).max(ay)
}

fn build_hero_ice_star_128() -> Vec<u8> {
    let mut mask = vec![0u8; HERO_SIZE * HERO_SIZE];
    let center = (HERO_SIZE as f32) * 0.5;
    let max_r = 59.0f32;
    let chevrons = [
        (16.0f32, 0.0f32, 26.5f32, 11.0f32, 1.45f32),
        (29.0f32, 0.0f32, 41.0f32, 12.2f32, 1.35f32),
        (42.0f32, 0.0f32, 51.0f32, 8.6f32, 1.15f32),
    ];

    for y in 0..HERO_SIZE {
        for x in 0..HERO_SIZE {
            let dx = x as f32 + 0.5 - center;
            let dy = y as f32 + 0.5 - center;
            let (r, _a, u, v) = fold_sixfold(dx, dy);
            if r >= max_r {
                continue;
            }
            let tip_fade = ((max_r - r) / 2.2).clamp(0.0, 1.0);
            let (arm_d, arm_t) = segment_dist(u, v, 0.0, 0.0, 56.5, 0.0);
            let arm_hw = 2.0 - 0.8 * arm_t;
            let arm = aa_coverage(arm_d, arm_hw, 1.2) * (1.0 - 0.08 * arm_t);

            let mut chev_cov = 0.0f32;
            for &(ax, ay, bx, by, hw) in &chevrons {
                let (d, t) = segment_dist(u, v, ax, ay, bx, by);
                let c = aa_coverage(d, hw * (1.0 - 0.25 * t), 1.15);
                chev_cov = chev_cov.max(c);
            }

            let hex = faceted_hex_dist(dx, dy);
            let inner_star = aa_coverage((hex - 7.8).abs(), 1.35, 1.1) * 0.92;
            let center_gem = aa_coverage(hex, 4.2, 1.1) * 0.96;
            let intensity =
                (arm.max(chev_cov).max(inner_star).max(center_gem) * tip_fade).clamp(0.0, 1.0);
            mask[y * HERO_SIZE + x] = (intensity * 255.0).round() as u8;
        }
    }
    mask
}

fn build_hero_fern_dendrite_128() -> Vec<u8> {
    let mut mask = vec![0u8; HERO_SIZE * HERO_SIZE];
    let center = (HERO_SIZE as f32) * 0.5;
    let max_r = 59.5f32;
    let fronds = [
        (12.0f32, 0.0f32, 19.5f32, 7.8f32, 1.35f32),
        (22.0f32, 0.0f32, 34.0f32, 13.0f32, 1.45f32),
        (32.0f32, 0.0f32, 44.5f32, 13.5f32, 1.40f32),
        (41.0f32, 0.0f32, 50.5f32, 10.2f32, 1.25f32),
        (49.0f32, 0.0f32, 54.5f32, 6.0f32, 1.05f32),
    ];

    for y in 0..HERO_SIZE {
        for x in 0..HERO_SIZE {
            let dx = x as f32 + 0.5 - center;
            let dy = y as f32 + 0.5 - center;
            let (r, _a, u, v) = fold_sixfold(dx, dy);
            if r >= max_r {
                continue;
            }
            let tip_fade = ((max_r - r) / 2.0).clamp(0.0, 1.0);
            let (arm_d, arm_t) = segment_dist(u, v, 0.0, 0.0, 58.0, 0.0);
            let arm_hw = 1.85 - 0.65 * arm_t;
            let arm = aa_coverage(arm_d, arm_hw, 1.15);

            let mut branch_cov = 0.0f32;
            for (idx, &(ax, ay, bx, by, hw)) in fronds.iter().enumerate() {
                let (d, t) = segment_dist(u, v, ax, ay, bx, by);
                let c = aa_coverage(d, hw * (1.0 - 0.22 * t), 1.1);
                branch_cov = branch_cov.max(c);

                // Delicate secondary side-twiglets off the two longest mid-arm fronds.
                if idx == 1 || idx == 2 {
                    let fx = bx - ax;
                    let fy = by - ay;
                    let flen = fx.hypot(fy).max(1.0);
                    let dir_x = fx / flen;
                    let dir_y = fy / flen;
                    let perp_x = -dir_y;
                    let perp_y = dir_x;
                    for &along in &[0.40f32, 0.68f32] {
                        let ox = ax + fx * along;
                        let oy = ay + fy * along;
                        let twig_len = if idx == 1 { 4.2 } else { 3.6 };
                        for &side in &[-1.0f32, 1.0f32] {
                            let tx = ox + (dir_x * 0.72 + perp_x * side * 0.69) * twig_len;
                            let ty = oy + (dir_y * 0.72 + perp_y * side * 0.69) * twig_len;
                            let (td, tt) = segment_dist(u, v, ox, oy, tx, ty);
                            let tc = aa_coverage(td, 0.85 * (1.0 - 0.35 * tt), 1.0) * 0.90;
                            branch_cov = branch_cov.max(tc);
                        }
                    }
                }
            }

            // Faceted hexagonal center filigree ring with open negative space.
            let hex = faceted_hex_dist(dx, dy);
            let hex_ring = aa_coverage((hex - 7.4).abs(), 1.35, 1.0) * 0.94;
            let inner_hub = aa_coverage(hex, 3.0, 1.0) * 0.92;
            let intensity =
                (arm.max(branch_cov).max(hex_ring).max(inner_hub) * tip_fade).clamp(0.0, 1.0);
            mask[y * HERO_SIZE + x] = (intensity * 255.0).round() as u8;
        }
    }
    mask
}

fn build_hero_frost_blossom_128() -> Vec<u8> {
    let mut mask = vec![0u8; HERO_SIZE * HERO_SIZE];
    let center = (HERO_SIZE as f32) * 0.5;
    let max_r = 58.0f32;

    for y in 0..HERO_SIZE {
        for x in 0..HERO_SIZE {
            let dx = x as f32 + 0.5 - center;
            let dy = y as f32 + 0.5 - center;
            let (r, _a, u, v) = fold_sixfold(dx, dy);
            if r >= max_r {
                continue;
            }
            let tip_fade = ((max_r - r) / 3.0).clamp(0.0, 1.0);
            let hex = faceted_hex_dist(dx, dy);

            // Broad faceted hexagonal inner plate with sculpted frosted margin.
            let plate = aa_coverage(hex, 15.5, 1.6) * 0.76;
            let plate_rim = aa_coverage((hex - 15.5).abs(), 1.6, 1.2) * 0.95;

            // Flared crystal ribs and notched broad crystal tips along each of the 6 lobes.
            let (rib_d, rib_t) = segment_dist(u, v, 0.0, 0.0, 52.0, 0.0);
            let rib = aa_coverage(rib_d, 2.6 - 0.9 * rib_t, 1.3) * 0.94;

            let (wing_d, wing_t) = segment_dist(u, v, 24.0, 0.0, 44.0, 11.5);
            let wing = aa_coverage(wing_d, 2.2 - 0.7 * wing_t, 1.3) * 0.88;

            let (tip_notch_d, _) = segment_dist(u, v, 36.0, 0.0, 49.0, 6.2);
            let tip_petal = aa_coverage(tip_notch_d, 2.4, 1.4) * 0.86;

            let center_dot = aa_coverage(hex, 5.5, 1.2) * 0.96;
            let intensity = (plate
                .max(plate_rim)
                .max(rib)
                .max(wing)
                .max(tip_petal)
                .max(center_dot)
                * tip_fade)
                .clamp(0.0, 1.0);
            mask[y * HERO_SIZE + x] = (intensity * 255.0).round() as u8;
        }
    }
    mask
}

fn build_hero_ornate_star_128() -> Vec<u8> {
    let mut mask = vec![0u8; HERO_SIZE * HERO_SIZE];
    let center = (HERO_SIZE as f32) * 0.5;
    let max_r = 59.5f32;
    let barbs = [
        (16.0f32, 0.0f32, 26.0f32, 11.8f32, 1.55f32),
        (28.0f32, 0.0f32, 39.5f32, 13.5f32, 1.45f32),
        (39.0f32, 0.0f32, 49.0f32, 10.0f32, 1.30f32),
        (49.0f32, 0.0f32, 54.5f32, 5.8f32, 1.10f32),
    ];

    for y in 0..HERO_SIZE {
        for x in 0..HERO_SIZE {
            let dx = x as f32 + 0.5 - center;
            let dy = y as f32 + 0.5 - center;
            let (r, a, u, v) = fold_sixfold(dx, dy);
            if r >= max_r {
                continue;
            }
            let tip_fade = ((max_r - r) / 2.0).clamp(0.0, 1.0);
            let (arm_d, arm_t) = segment_dist(u, v, 0.0, 0.0, 58.0, 0.0);
            let arm = aa_coverage(arm_d, 2.05 - 0.72 * arm_t, 1.15);

            let mut barb_cov = 0.0f32;
            for &(ax, ay, bx, by, hw) in &barbs {
                let (d, t) = segment_dist(u, v, ax, ay, bx, by);
                let c = aa_coverage(d, hw * (1.0 - 0.25 * t), 1.1);
                barb_cov = barb_cov.max(c);
            }

            // Crisp double-rimmed hexagonal core.
            let hex = faceted_hex_dist(dx, dy);
            let ring_outer = aa_coverage((hex - 14.5).abs(), 1.25, 1.0) * 0.94;
            let ring_inner = aa_coverage((hex - 9.0).abs(), 1.1, 1.0) * 0.90;
            let hub = aa_coverage(hex, 3.6, 1.0) * 0.96;

            // Faceted inter-arm ice spears midway between main arms.
            let inter_a = (FRAC_PI_6 - a).abs();
            let inter_u = r * inter_a.cos();
            let inter_v = r * inter_a.sin();
            let (inter_d, inter_t) = segment_dist(inter_u, inter_v, 9.0, 0.0, 24.0, 0.0);
            let inter = aa_coverage(inter_d, 1.55 * (1.0 - 0.55 * inter_t), 1.1) * 0.90;

            let intensity = (arm
                .max(barb_cov)
                .max(ring_outer)
                .max(ring_inner)
                .max(hub)
                .max(inter)
                * tip_fade)
                .clamp(0.0, 1.0);
            mask[y * HERO_SIZE + x] = (intensity * 255.0).round() as u8;
        }
    }
    mask
}

#[cfg(test)]
mod tests {
    use super::{SPRITE_COUNT, SPRITE_SIZE, build_sprites, sample_sprite_bilinear};

    #[test]
    fn all_eight_sprites_are_non_empty_and_centered() {
        let sprites = build_sprites();
        assert_eq!(sprites.len(), SPRITE_COUNT);
        assert_eq!(SPRITE_COUNT, 8);

        for (idx, mask) in sprites.iter().enumerate() {
            let mut sum_w = 0.0f64;
            let mut sum_x = 0.0f64;
            let mut sum_y = 0.0f64;
            let mut nonzero = 0usize;
            let mut max_alpha = 0u8;

            for y in 0..SPRITE_SIZE {
                for x in 0..SPRITE_SIZE {
                    let a = mask[y * SPRITE_SIZE + x];
                    if a > 0 {
                        nonzero += 1;
                    }
                    max_alpha = max_alpha.max(a);
                    let w = f64::from(a);
                    sum_w += w;
                    sum_x += (x as f64 + 0.5) * w;
                    sum_y += (y as f64 + 0.5) * w;
                }
            }

            assert!(
                nonzero >= 64 && max_alpha >= 180,
                "sprite {idx} is unexpectedly sparse or dim: nonzero={nonzero}, max={max_alpha}"
            );

            let cx = sum_x / sum_w;
            let cy = sum_y / sum_w;
            assert!(
                (cx - 16.0).abs() <= 0.25 && (cy - 16.0).abs() <= 0.25,
                "sprite {idx} is off-center: centroid=({cx:.3}, {cy:.3})"
            );

            // Corner pixels remain transparent so bilinear sampling never clips at edges.
            assert_eq!(mask[0], 0, "sprite {idx} top-left corner must be zero");
            assert_eq!(
                mask[SPRITE_SIZE - 1],
                0,
                "sprite {idx} top-right corner must be zero"
            );
            assert_eq!(
                mask[(SPRITE_SIZE - 1) * SPRITE_SIZE],
                0,
                "sprite {idx} bottom-left corner must be zero"
            );
            assert_eq!(
                mask[SPRITE_SIZE * SPRITE_SIZE - 1],
                0,
                "sprite {idx} bottom-right corner must be zero"
            );
        }
    }

    #[test]
    fn all_eight_sprites_have_distinct_silhouettes() {
        let sprites = build_sprites();
        for i in 0..SPRITE_COUNT {
            for j in (i + 1)..SPRITE_COUNT {
                let l1_diff: u64 = sprites[i]
                    .iter()
                    .zip(sprites[j].iter())
                    .map(|(&a, &b)| u64::from(a.abs_diff(b)))
                    .sum();
                assert!(
                    l1_diff > 4_000,
                    "sprites {i} and {j} are not sufficiently distinct (L1={l1_diff})"
                );
            }
        }
    }

    #[test]
    fn bilinear_sampling_returns_zero_outside_bounds() {
        let sprites = build_sprites();
        assert_eq!(sample_sprite_bilinear(&sprites[0], -0.2, 0.5), 0);
        assert_eq!(sample_sprite_bilinear(&sprites[0], 1.2, 0.5), 0);
        assert!(sample_sprite_bilinear(&sprites[0], 0.5, 0.5) > 180);
    }

    #[test]
    fn holiday_sparkle_produces_distinct_festive_accent_colors_vs_classic_frost() {
        use super::flake_tint_bgr;
        use wf_core::{DepthLayer, WinterTheme};

        let mut accent_tints = Vec::new();
        let mut classic_tints = Vec::new();
        for depth in [DepthLayer::Mid, DepthLayer::Near] {
            for sprite in 0..(SPRITE_COUNT as u8) {
                let holiday = flake_tint_bgr(WinterTheme::HolidaySparkle, depth, sprite);
                let classic = flake_tint_bgr(WinterTheme::ClassicFrost, depth, sprite);
                classic_tints.push(classic);
                if holiday != (255, 250, 248) && holiday != (255, 254, 253) {
                    accent_tints.push(holiday);
                    assert_ne!(holiday, classic);
                }
            }
        }

        // Warm gold, crimson-rose, and pine-emerald accents are all present alongside white crystals.
        assert!(accent_tints.contains(&(116, 214, 255)));
        assert!(accent_tints.contains(&(174, 150, 255)));
        assert!(accent_tints.contains(&(182, 240, 170)));
        assert!(accent_tints.len() >= 6);
        assert!(classic_tints.iter().all(|&(b, _, r)| b >= r));
    }

    #[test]
    fn hero_crystals_128_are_centered_sharp_and_distinct() {
        use super::{HERO_SIZE, build_hero_crystals, hero_sprite_for_index};

        let heroes = build_hero_crystals();
        assert_eq!(heroes.len(), 4);
        assert!(hero_sprite_for_index(1).is_some());
        assert!(hero_sprite_for_index(4).is_some());
        assert!(hero_sprite_for_index(5).is_some());
        assert!(hero_sprite_for_index(7).is_some());
        assert!(hero_sprite_for_index(0).is_none());

        for (idx, mask) in heroes.iter().enumerate() {
            assert_eq!(mask.len(), HERO_SIZE * HERO_SIZE);
            let mut sum_w = 0.0f64;
            let mut sum_x = 0.0f64;
            let mut sum_y = 0.0f64;
            let mut nonzero = 0usize;
            for y in 0..HERO_SIZE {
                for x in 0..HERO_SIZE {
                    let a = mask[y * HERO_SIZE + x];
                    if a > 0 {
                        nonzero += 1;
                    }
                    let w = f64::from(a);
                    sum_w += w;
                    sum_x += (x as f64 + 0.5) * w;
                    sum_y += (y as f64 + 0.5) * w;
                }
            }
            assert!(nonzero >= 1_200, "hero {idx} too sparse: {nonzero}");
            let cx = sum_x / sum_w;
            let cy = sum_y / sum_w;
            assert!(
                (cx - 64.0).abs() <= 0.5 && (cy - 64.0).abs() <= 0.5,
                "hero {idx} off center: ({cx:.3}, {cy:.3})"
            );
            assert_eq!(mask[0], 0);
            assert_eq!(mask[HERO_SIZE - 1], 0);
            assert_eq!(mask[(HERO_SIZE - 1) * HERO_SIZE], 0);
            assert_eq!(mask[HERO_SIZE * HERO_SIZE - 1], 0);
        }

        for i in 0..heroes.len() {
            for j in (i + 1)..heroes.len() {
                let l1: u64 = heroes[i]
                    .iter()
                    .zip(heroes[j].iter())
                    .map(|(&a, &b)| u64::from(a.abs_diff(b)))
                    .sum();
                assert!(
                    l1 > 60_000,
                    "hero {i} and {j} not distinct enough (L1={l1})"
                );
            }
        }
    }

    #[test]
    fn sample_pow2_bilinear_fp16_matches_generic_across_32_64_and_128() {
        use super::{
            HERO_MID_SIZE, HERO_SIZE, SPRITE_SIZE, hero_hi_for_index, hero_mid_for_index,
            sample_mask_bilinear_fp16, sample_pow2_bilinear_fp16, shared_sprites,
        };

        let sprite32 = &shared_sprites()[4];
        let (hero64, _) = hero_mid_for_index(4).expect("hero mid mask for sprite 4");
        let (hero128, _) = hero_hi_for_index(4).expect("hero hi mask for sprite 4");

        let coords = [
            -120_000, -65_536, -32_768, -1, 0, 1, 32_768, 65_536, 98_304, 1_015_808, 2_031_616,
            2_097_152, 4_128_768, 4_194_304, 8_323_072, 8_388_608, 9_000_000,
        ];
        for &sy in &coords {
            for &sx in &coords {
                assert_eq!(
                    sample_pow2_bilinear_fp16::<5, SPRITE_SIZE, { SPRITE_SIZE * SPRITE_SIZE }>(
                        sprite32, sx, sy
                    ),
                    sample_mask_bilinear_fp16(sprite32, SPRITE_SIZE, sx, sy),
                    "32x32 mismatch at ({sx}, {sy})"
                );
                assert_eq!(
                    sample_pow2_bilinear_fp16::<6, HERO_MID_SIZE, { HERO_MID_SIZE * HERO_MID_SIZE }>(
                        hero64, sx, sy
                    ),
                    sample_mask_bilinear_fp16(hero64, HERO_MID_SIZE, sx, sy),
                    "64x64 mismatch at ({sx}, {sy})"
                );
                assert_eq!(
                    sample_pow2_bilinear_fp16::<7, HERO_SIZE, { HERO_SIZE * HERO_SIZE }>(
                        hero128, sx, sy
                    ),
                    sample_mask_bilinear_fp16(hero128, HERO_SIZE, sx, sy),
                    "128x128 mismatch at ({sx}, {sy})"
                );
            }
        }
    }

    #[test]
    fn hero_mid_64_mips_and_bounds_are_valid() {
        use super::{HERO_MID_SIZE, hero_hi_for_index, hero_mid_for_index};

        for idx in [1usize, 4, 5, 7] {
            let (hi, hi_r_sq) = hero_hi_for_index(idx).expect("hero hi");
            let (mid, mid_r_sq) = hero_mid_for_index(idx).expect("hero mid");
            assert!(hi_r_sq > 0.0 && hi_r_sq <= 0.5);
            assert!(mid_r_sq > 0.0 && mid_r_sq <= 0.5);
            assert_eq!(mid[0], 0);
            assert_eq!(mid[HERO_MID_SIZE - 1], 0);
            assert_eq!(mid[(HERO_MID_SIZE - 1) * HERO_MID_SIZE], 0);
            assert_eq!(mid[HERO_MID_SIZE * HERO_MID_SIZE - 1], 0);
            let center_sum: u32 = ((HERO_MID_SIZE / 2 - 4)..(HERO_MID_SIZE / 2 + 4))
                .flat_map(|y| {
                    ((HERO_MID_SIZE / 2 - 4)..(HERO_MID_SIZE / 2 + 4))
                        .map(move |x| u32::from(mid[y * HERO_MID_SIZE + x]))
                })
                .sum();
            assert!(center_sum > 2_000 && !hi.is_empty());
        }
        assert!(hero_mid_for_index(0).is_none());
        assert!(hero_hi_for_index(2).is_none());
    }
}
