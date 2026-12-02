//! Pure-Rust premultiplied BGRA software rasterizer for Window Frost.

pub mod clump;
pub mod drift;
pub mod frost;
pub mod icicle;
mod sprites;
pub mod toy;

use sprites::{
    HERO_MID_SIZE, HERO_SIZE, SPRITE_COUNT, SPRITE_SIZE, SpriteMask, build_sprite_halos,
    build_sprites, compute_sprite_max_uv_radius_sq, flake_halo_bgr, flake_shade_bgr,
    flake_tint_bgr, hero_hi_for_index, hero_mid_for_index, precompute_unrotated_row_v_pow2,
    sample_pow2_bilinear_fp16, sample_sprite_bilinear_fp16, sample_unrotated_col_v_pow2,
};
use wf_core::{
    BgraTarget, DepthLayer, DirtyRegionState, Flake, Frame, Rasterizer, Rect, WinterTheme,
};

/// Tracks the previous rendered bounding box in target pixel coordinates so redundant
/// full-frame buffer clears can be skipped on sparse updates.
pub type DirtyTracker = DirtyRegionState;

const DIRTY_TILE_SIZE: i32 = 32;
const DRIFT_CHUNK_WIDTH: usize = 128;
const DRIFT_CHUNK_HALO: usize = 10;
const DRIFT_CACHE_MAX_ENTRIES: usize = 128;
const DRIFT_CACHE_MAX_HEIGHT: i32 = 264;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DriftChunkKey {
    owner_id: u64,
    chunk_idx: u16,
    chunk_w: u16,
    total_len: u32,
    chunk_max_h: u8,
    overhang_drop: u8,
    theme_id: u8,
    end_left_h: u8,
    end_right_h: u8,
    halo_hash: u64,
}

#[derive(Debug, Clone)]
struct DriftChunkEntry {
    key: DriftChunkKey,
    last_used: u64,
    halo_heights: Vec<u8>,
    bytes: Vec<u8>,
}

#[derive(Debug, Default, Clone)]
struct DriftChunkCache {
    tick: u64,
    entries: Vec<DriftChunkEntry>,
}

#[inline]
fn hash_heights_fnv1a(heights: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325_u64;
    for &b in heights {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

#[inline]
fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

#[inline]
fn drift_chunk_signature(drift_idx: usize, x0: i32, y: i32, key: &DriftChunkKey) -> u64 {
    let mut h =
        splitmix64(key.halo_hash ^ ((drift_idx as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)));
    h = splitmix64(h ^ key.owner_id);
    h = splitmix64(
        h ^ ((u64::from(key.chunk_idx) << 48)
            | (u64::from(key.chunk_w) << 32)
            | u64::from(key.total_len)),
    );
    h = splitmix64(
        h ^ ((u64::from(key.chunk_max_h) << 32)
            | (u64::from(key.overhang_drop) << 24)
            | (u64::from(key.theme_id) << 16)
            | (u64::from(key.end_left_h) << 8)
            | u64::from(key.end_right_h)),
    );
    splitmix64(h ^ (((x0 as u32 as u64) << 32) | (y as u32 as u64)))
}

#[inline]
fn is_tile_marked(mask: &[u64], tile_cols: u16, tx: usize, ty: usize) -> bool {
    let idx = ty * usize::from(tile_cols) + tx;
    (mask[idx >> 6] & (1u64 << (idx & 63))) != 0
}

#[inline]
fn set_tile_bit(mask: &mut [u64], tile_cols: u16, tx: usize, ty: usize) {
    let idx = ty * usize::from(tile_cols) + tx;
    mask[idx >> 6] |= 1u64 << (idx & 63);
}

/// Software rasterizer producing premultiplied BGRA pixels for layered windows.
#[derive(Debug, Clone)]
pub struct SoftwareRasterizer {
    sprites: [SpriteMask; SPRITE_COUNT],
    halos: [SpriteMask; SPRITE_COUNT],
    sprite_max_uv_r_sq: [f32; SPRITE_COUNT],
    halo_max_uv_r_sq: [f32; SPRITE_COUNT],
    frost_cache: frost::CornerFrostCache,
    drift_chunk_cache: DriftChunkCache,
    tile_mask_scratch: Vec<u64>,
    curr_drift_hashes_scratch: Vec<u64>,
    redraw_mask_scratch: Vec<u64>,
    drift_smooth_scratch: Vec<f32>,
}

impl Default for SoftwareRasterizer {
    fn default() -> Self {
        Self::new()
    }
}

impl SoftwareRasterizer {
    /// Creates a new rasterizer with precomputed procedural snowflake sprites.
    pub fn new() -> Self {
        let sprites = build_sprites();
        let halos = build_sprite_halos(&sprites);
        let sprite_max_uv_r_sq = compute_sprite_max_uv_radius_sq(&sprites);
        let halo_max_uv_r_sq = compute_sprite_max_uv_radius_sq(&halos);
        Self {
            sprites,
            halos,
            sprite_max_uv_r_sq,
            halo_max_uv_r_sq,
            frost_cache: frost::CornerFrostCache::default(),
            drift_chunk_cache: DriftChunkCache::default(),
            tile_mask_scratch: Vec::new(),
            curr_drift_hashes_scratch: Vec::new(),
            redraw_mask_scratch: Vec::new(),
            drift_smooth_scratch: Vec::new(),
        }
    }

    fn draw_flake(&self, flake: &Flake, theme: WinterTheme, target: &mut BgraTarget<'_>) {
        if !flake.x.is_finite()
            || !flake.y.is_finite()
            || !flake.radius.is_finite()
            || flake.alpha == 0
            || flake.radius <= 0.0
        {
            return;
        }
        let target_w = target.screen.width();
        let target_h = target.screen.height();

        let local_cx = f64::from(flake.x) - f64::from(target.screen.left);
        let local_cy = f64::from(flake.y) - f64::from(target.screen.top);
        let r = f64::from(flake.radius).max(0.5);
        let use_halo_shadow = r < 2.0;
        let shadow_dx = (r * 0.20).clamp(0.55, 0.85);
        let shadow_dy = (r * 0.26).clamp(0.65, 0.95);
        let r_outer = r + 1.0;

        let (bx0, by0, bx1, by1) = if use_halo_shadow {
            (
                local_cx - r_outer,
                local_cy - r_outer,
                local_cx + r_outer,
                local_cy + r_outer,
            )
        } else {
            (
                local_cx - r,
                local_cy - r,
                local_cx + r + shadow_dx,
                local_cy + r + shadow_dy,
            )
        };

        let cx0 = bx0.floor().clamp(0.0, f64::from(target_w)) as i32;
        let cy0 = by0.floor().clamp(0.0, f64::from(target_h)) as i32;
        let cx1 = bx1.ceil().clamp(0.0, f64::from(target_w)) as i32;
        let cy1 = by1.ceil().clamp(0.0, f64::from(target_h)) as i32;
        if cx1 <= cx0 || cy1 <= cy0 {
            return;
        }

        let sprite_idx = (flake.sprite as usize) % SPRITE_COUNT;
        let sprite = &self.sprites[sprite_idx];
        let halo_r_sq = self.halo_max_uv_r_sq[sprite_idx];
        let diam = (2.0 * r) as f32;
        let outer_diam = (2.0 * r_outer) as f32;
        let halo_sprite = &self.halos[sprite_idx];
        let (tint_b, tint_g, tint_r) = flake_tint_bgr(theme, flake.depth, flake.sprite);
        let is_ethereal_hero = r >= 8.5 && flake.alpha <= 170;
        let (shade_b, shade_g, shade_r) = if is_ethereal_hero && theme != WinterTheme::CozyHearth {
            (236, 212, 184)
        } else {
            flake_shade_bgr(theme, flake.depth)
        };
        let (hb, hg, hr) = flake_halo_bgr(theme, flake.depth);
        let effective_alpha = if flake.depth == DepthLayer::Mid
            && matches!(flake.sprite % 8, 1 | 2 | 3 | 4 | 5 | 7)
            && flake.flutter_phase_rad.is_finite()
        {
            // Exact 1.0 when flutter_phase_rad == 0.0, gently shimmers 0.86..1.0 during flight.
            let shimmer = 1.0 - 0.14 * (0.5 - 0.5 * flake.flutter_phase_rad.cos());
            (f32::from(flake.alpha) * shimmer).round().clamp(0.0, 255.0) as u8
        } else {
            flake.alpha
        };
        let shadow_weight: u32 = if is_ethereal_hero {
            92
        } else {
            match flake.depth {
                DepthLayer::Near => 154,
                DepthLayer::Mid => 142,
                DepthLayer::Far => 168,
            }
        };
        let eff_alpha_u32 = u32::from(effective_alpha);
        let eff_alpha_u16 = u16::from(effective_alpha);

        let cx_f32 = local_cx as f32;
        let cy_f32 = local_cy as f32;
        let inv_diam = (1.0 / (2.0 * r)) as f32;
        let outer_inv_diam = (1.0 / (2.0 * r_outer)) as f32;
        let outer_tex_scale = (SPRITE_SIZE as f32) * outer_inv_diam;

        let (sin_a, cos_a) = if flake.rotation_rad.is_finite() && flake.rotation_rad.abs() > 1e-4 {
            flake.rotation_rad.sin_cos()
        } else {
            (0.0f32, 1.0f32)
        };

        let sdx_f32 = shadow_dx as f32;
        let sdy_f32 = shadow_dy as f32;
        let sdy_inv = sdy_f32 * inv_diam;
        let sdy_outer_inv = sdy_f32 * outer_inv_diam;

        let start_x = cx0 as f32 + 0.5;
        let start_du = (start_x - cx_f32) * inv_diam;
        let start_du_outer = (start_x - sdx_f32 - cx_f32) * outer_inv_diam;
        let dir_dt_dx_fp = (0.65 * inv_diam * 65536.0) as i32;

        let (fill_x0, fill_x1) = horizontal_domain_bounds(cx_f32, r as f32, inv_diam, cx0, cx1);

        let tb_u32 = u32::from(tint_b);
        let tg_u32 = u32::from(tint_g);
        let tr_u32 = u32::from(tint_r);
        let sb_u32 = u32::from(shade_b);
        let sg_u32 = u32::from(shade_g);
        let sr_u32 = u32::from(shade_r);

        if !use_halo_shadow {
            let (sh_x0, sh_x1) =
                horizontal_domain_bounds(cx_f32 + sdx_f32, r as f32, inv_diam, cx0, cx1);
            let params = FlakeDirectParams {
                cx0,
                cy0,
                cx1,
                cy1,
                cx_f32,
                cy_f32,
                inv_diam,
                diam,
                sin_a,
                cos_a,
                sdx_f32,
                sdy_f32,
                sdy_inv,
                fill_x0,
                fill_x1,
                sh_x0,
                sh_x1,
                start_du,
                dir_dt_dx_fp,
                eff_alpha_u32,
                eff_alpha_u16,
                shadow_weight,
                halo_bgr: [hb, hg, hr],
                tint_bgr: [tb_u32, tg_u32, tr_u32],
                shade_bgr: [sb_u32, sg_u32, sr_u32],
            };
            if r >= 12.0
                && let Some((hero_hi, hero_r_sq)) = hero_hi_for_index(sprite_idx)
            {
                if sin_a == 0.0 {
                    draw_flake_unrotated_rows::<
                        7,
                        HERO_SIZE,
                        { HERO_SIZE * HERO_SIZE },
                        { HERO_SIZE + 2 },
                    >(hero_hi, hero_r_sq, &params, target);
                } else {
                    draw_flake_rotated_rows::<7, HERO_SIZE, { HERO_SIZE * HERO_SIZE }>(
                        hero_hi, hero_r_sq, &params, target,
                    );
                }
            } else if r >= 6.5
                && let Some((hero_mid, hero_r_sq)) = hero_mid_for_index(sprite_idx)
            {
                if sin_a == 0.0 {
                    draw_flake_unrotated_rows::<
                        6,
                        HERO_MID_SIZE,
                        { HERO_MID_SIZE * HERO_MID_SIZE },
                        { HERO_MID_SIZE + 2 },
                    >(hero_mid, hero_r_sq, &params, target);
                } else {
                    draw_flake_rotated_rows::<6, HERO_MID_SIZE, { HERO_MID_SIZE * HERO_MID_SIZE }>(
                        hero_mid, hero_r_sq, &params, target,
                    );
                }
            } else if sin_a == 0.0 {
                draw_flake_unrotated_rows::<
                    5,
                    SPRITE_SIZE,
                    { SPRITE_SIZE * SPRITE_SIZE },
                    { SPRITE_SIZE + 2 },
                >(sprite, self.sprite_max_uv_r_sq[sprite_idx], &params, target);
            } else {
                draw_flake_rotated_rows::<5, SPRITE_SIZE, { SPRITE_SIZE * SPRITE_SIZE }>(
                    sprite,
                    self.sprite_max_uv_r_sq[sprite_idx],
                    &params,
                    target,
                );
            }
            return;
        }

        let fill_r_sq = self.sprite_max_uv_r_sq[sprite_idx];
        let tex_scale = (SPRITE_SIZE as f32) * inv_diam;
        let dtx_dx_fp = (cos_a * tex_scale * 65536.0) as i32;
        let dty_dx_fp = (sin_a * tex_scale * 65536.0) as i32;
        let odtx_dx_fp = (cos_a * outer_tex_scale * 65536.0) as i32;
        let odty_dx_fp = (sin_a * outer_tex_scale * 65536.0) as i32;
        let (sh_x0, sh_x1) =
            horizontal_domain_bounds(cx_f32 + sdx_f32, r_outer as f32, outer_inv_diam, cx0, cx1);

        for ly in cy0..cy1 {
            let py = ly as f32 + 0.5;
            let dv_fill = (py - cy_f32) * inv_diam;
            let fill_row_in = (-0.5..0.5).contains(&dv_fill);
            let row_offset = (ly as usize) * target.stride;

            let dv_sh_outer = (py - cy_f32) * outer_inv_diam - sdy_outer_inv;
            let sh_row_in = (-0.5..0.5).contains(&dv_sh_outer);
            let mut fx0 = f32::INFINITY;
            let mut fx1 = f32::NEG_INFINITY;
            if fill_row_in && dv_fill * dv_fill < fill_r_sq {
                let half_x = (fill_r_sq - dv_fill * dv_fill).sqrt() * diam + 1.0;
                fx0 = fx0.min(cx_f32 - half_x);
                fx1 = fx1.max(cx_f32 + half_x);
            }
            if sh_row_in && dv_sh_outer * dv_sh_outer < halo_r_sq {
                let half_x = (halo_r_sq - dv_sh_outer * dv_sh_outer).sqrt() * outer_diam + 1.0;
                let sh_cx = cx_f32 + sdx_f32;
                fx0 = fx0.min(sh_cx - half_x);
                fx1 = fx1.max(sh_cx + half_x);
            }
            if fx1 <= fx0 {
                continue;
            }
            let row_x0 = (fx0.floor() as i32).clamp(cx0, cx1);
            let row_x1 = (fx1.ceil() as i32).clamp(cx0, cx1);
            if row_x0 >= row_x1 {
                continue;
            }
            let skip = row_x0 - cx0;
            let mut tx_fp = (((start_du * cos_a - dv_fill * sin_a) * (SPRITE_SIZE as f32) + 15.5)
                * 65536.0) as i32;
            let mut ty_fp = (((start_du * sin_a + dv_fill * cos_a) * (SPRITE_SIZE as f32) + 15.5)
                * 65536.0) as i32;
            let mut dir_t_fp = ((start_du * 0.65 + dv_fill * 0.95 + 0.5) * 65536.0) as i32;
            let mut otx_fp =
                (((start_du_outer * cos_a - dv_sh_outer * sin_a) * (SPRITE_SIZE as f32) + 15.5)
                    * 65536.0) as i32;
            let mut oty_fp =
                (((start_du_outer * sin_a + dv_sh_outer * cos_a) * (SPRITE_SIZE as f32) + 15.5)
                    * 65536.0) as i32;
            if skip > 0 {
                tx_fp = tx_fp.wrapping_add(dtx_dx_fp.wrapping_mul(skip));
                ty_fp = ty_fp.wrapping_add(dty_dx_fp.wrapping_mul(skip));
                dir_t_fp = dir_t_fp.wrapping_add(dir_dt_dx_fp.wrapping_mul(skip));
                otx_fp = otx_fp.wrapping_add(odtx_dx_fp.wrapping_mul(skip));
                oty_fp = oty_fp.wrapping_add(odty_dx_fp.wrapping_mul(skip));
            }

            let row = &mut target.bytes[row_offset..row_offset + (row_x1 as usize) * 4];
            for lx in row_x0..row_x1 {
                let fill_mask = if fill_row_in && lx >= fill_x0 && lx < fill_x1 {
                    sample_sprite_bilinear_fp16(sprite, tx_fp, ty_fp)
                } else {
                    0
                };
                let shadow_mask = if sh_row_in && lx >= sh_x0 && lx < sh_x1 {
                    sample_sprite_bilinear_fp16(halo_sprite, otx_fp, oty_fp)
                } else {
                    0
                };

                if shadow_mask != 0 || fill_mask != 0 {
                    let fill_att = 256 - ((u32::from(fill_mask) * 218) >> 8);
                    let shadow_a =
                        ((u32::from(shadow_mask) * fill_att * eff_alpha_u32 * shadow_weight
                            + 8_355_840)
                            >> 24)
                            .min(255) as u8;
                    let fill_a = div255_round(u16::from(fill_mask) * eff_alpha_u16);
                    blend_flake_pixel_fused(
                        &mut row[(lx as usize) * 4..][..4],
                        [hb, hg, hr],
                        shadow_a,
                        fill_a,
                        dir_t_fp,
                        [tb_u32, tg_u32, tr_u32],
                        [sb_u32, sg_u32, sr_u32],
                    );
                }

                tx_fp = tx_fp.wrapping_add(dtx_dx_fp);
                ty_fp = ty_fp.wrapping_add(dty_dx_fp);
                dir_t_fp = dir_t_fp.wrapping_add(dir_dt_dx_fp);
                otx_fp = otx_fp.wrapping_add(odtx_dx_fp);
                oty_fp = oty_fp.wrapping_add(odty_dx_fp);
            }
        }
    }

    fn draw_cached_drift_strip(
        &mut self,
        drift: &wf_core::DriftSegment,
        heights: &[u8],
        overhang_drop: u8,
        theme: WinterTheme,
        target: &mut BgraTarget<'_>,
        tile_mask: Option<(u16, &[u64])>,
    ) {
        if heights.is_empty() {
            return;
        }
        let eff_overhang =
            if heights.len() >= drift::OVERHANG_MIN_SEGMENT_LEN && drift.y >= target.screen.top {
                overhang_drop.min(drift::OVERHANG_MAX_DROP as u8)
            } else {
                0
            };
        let total_len = match u32::try_from(heights.len()) {
            Ok(v) if v > 0 => v,
            _ => {
                drift::draw_sculpted_drift_with_scratch(
                    drift,
                    heights,
                    theme,
                    target,
                    &mut self.drift_smooth_scratch,
                );
                drift::draw_drift_bezel_overhang_clamped(
                    drift,
                    heights,
                    theme,
                    eff_overhang,
                    target,
                );
                return;
            }
        };
        let end_left_h = heights[0];
        let end_right_h = heights[heights.len() - 1];
        let theme_tag = theme_id(theme);
        let total_chunks = heights.len().div_ceil(DRIFT_CHUNK_WIDTH);
        let vis_col_lo = (i64::from(target.screen.left) - i64::from(drift.x0))
            .clamp(0, heights.len() as i64) as usize;
        let vis_col_hi = (i64::from(target.screen.right) - i64::from(drift.x0))
            .clamp(0, heights.len() as i64) as usize;
        if vis_col_hi <= vis_col_lo {
            return;
        }
        let first_chunk = vis_col_lo / DRIFT_CHUNK_WIDTH;
        let last_chunk = (vis_col_hi - 1) / DRIFT_CHUNK_WIDTH;
        let _ = total_chunks;

        for chunk_ordinal in first_chunk..=last_chunk {
            let c0 = chunk_ordinal * DRIFT_CHUNK_WIDTH;
            let c1 = (c0 + DRIFT_CHUNK_WIDTH).min(heights.len());
            let Some(&chunk_max_h) = heights[c0..c1].iter().max() else {
                continue;
            };
            if chunk_max_h == 0 {
                continue;
            }
            let chunk_overhang = if chunk_max_h >= drift::OVERHANG_MIN_HEIGHT {
                eff_overhang
            } else {
                0
            };
            let chunk_h = i32::from(chunk_max_h) + i32::from(chunk_overhang);
            let Some(chunk_x0) = drift.x0.checked_add(c0 as i32) else {
                continue;
            };
            let Some(chunk_x1) = drift.x0.checked_add(c1 as i32) else {
                continue;
            };
            let Some(top_y) = drift.y.checked_sub(i32::from(chunk_max_h)) else {
                continue;
            };
            let Some(bot_y) = drift.y.checked_add(i32::from(chunk_overhang)) else {
                continue;
            };
            let chunk_rect = Rect::new(chunk_x0, top_y, chunk_x1, bot_y);
            let Some(vis) = chunk_rect.intersect(target.screen) else {
                continue;
            };
            if chunk_h <= 0 || chunk_h > DRIFT_CACHE_MAX_HEIGHT {
                let mut sub_target = BgraTarget {
                    screen: target.screen,
                    stride: target.stride,
                    bytes: target.bytes,
                };
                drift::draw_sculpted_drift_with_scratch(
                    drift,
                    heights,
                    theme,
                    &mut sub_target,
                    &mut self.drift_smooth_scratch,
                );
                drift::draw_drift_bezel_overhang_clamped(
                    drift,
                    heights,
                    theme,
                    chunk_overhang,
                    &mut sub_target,
                );
                return;
            }

            if let Some((tile_cols, mask)) = tile_mask {
                let lx0 = vis.left - target.screen.left;
                let lx1 = vis.right - target.screen.left;
                let ly0 = vis.top - target.screen.top;
                let ly1 = vis.bottom - target.screen.top;
                let tx0 = (lx0 / DIRTY_TILE_SIZE) as usize;
                let tx1 = ((lx1 - 1) / DIRTY_TILE_SIZE) as usize;
                let ty0 = (ly0 / DIRTY_TILE_SIZE) as usize;
                let ty1 = ((ly1 - 1) / DIRTY_TILE_SIZE) as usize;
                let mut any_dirty = false;
                'check: for ty in ty0..=ty1 {
                    for tx in tx0..=tx1 {
                        if is_tile_marked(mask, tile_cols, tx, ty) {
                            any_dirty = true;
                            break 'check;
                        }
                    }
                }
                if !any_dirty {
                    continue;
                }
            }

            let halo_start = c0.saturating_sub(DRIFT_CHUNK_HALO);
            let halo_end = (c1 + DRIFT_CHUNK_HALO).min(heights.len());
            let halo_slice = &heights[halo_start..halo_end];
            let Ok(chunk_idx) = u16::try_from(chunk_ordinal) else {
                continue;
            };
            let key = DriftChunkKey {
                owner_id: drift.owner.0,
                chunk_idx,
                chunk_w: (c1 - c0) as u16,
                total_len,
                chunk_max_h,
                overhang_drop: chunk_overhang,
                theme_id: theme_tag,
                end_left_h,
                end_right_h,
                halo_hash: hash_heights_fnv1a(halo_slice),
            };

            self.drift_chunk_cache.tick += 1;
            let now_tick = self.drift_chunk_cache.tick;
            let slot = if let Some(idx) =
                self.drift_chunk_cache.entries.iter().position(|entry| {
                    entry.key == key && entry.halo_heights.as_slice() == halo_slice
                }) {
                idx
            } else {
                let idx = if self.drift_chunk_cache.entries.len() < DRIFT_CACHE_MAX_ENTRIES {
                    self.drift_chunk_cache.entries.push(DriftChunkEntry {
                        key,
                        last_used: now_tick,
                        halo_heights: Vec::new(),
                        bytes: Vec::new(),
                    });
                    self.drift_chunk_cache.entries.len() - 1
                } else {
                    self.drift_chunk_cache
                        .entries
                        .iter()
                        .enumerate()
                        .min_by_key(|(_, entry)| entry.last_used)
                        .map(|(i, _)| i)
                        .unwrap_or(0)
                };

                let chunk_stride = (c1 - c0) * 4;
                let byte_len = (chunk_h as usize) * chunk_stride;
                let entry = &mut self.drift_chunk_cache.entries[idx];
                entry.key = key;
                entry.halo_heights.clear();
                entry.halo_heights.extend_from_slice(halo_slice);
                entry.bytes.resize(byte_len, 0);
                entry.bytes.fill(0);
                let mut strip_target = BgraTarget {
                    screen: chunk_rect,
                    stride: chunk_stride,
                    bytes: &mut entry.bytes,
                };
                drift::draw_sculpted_drift_with_scratch(
                    drift,
                    heights,
                    theme,
                    &mut strip_target,
                    &mut self.drift_smooth_scratch,
                );
                drift::draw_drift_bezel_overhang_clamped(
                    drift,
                    heights,
                    theme,
                    chunk_overhang,
                    &mut strip_target,
                );
                idx
            };

            let entry = &mut self.drift_chunk_cache.entries[slot];
            entry.last_used = now_tick;
            let chunk_stride = (c1 - c0) * 4;
            blit_chunk_masked(
                &entry.bytes,
                chunk_stride,
                chunk_rect,
                vis,
                target,
                tile_mask,
            );
        }
    }

    fn draw_dynamic_primitives_masked(
        &mut self,
        frame: Frame<'_>,
        target: &mut BgraTarget<'_>,
        tile_mask: Option<(u16, &[u64])>,
    ) {
        let ui_scale = if frame.ui_scale.is_finite() {
            frame.ui_scale.clamp(0.75, 2.5)
        } else {
            1.0
        };
        for flake in frame.flakes {
            if flake.depth == DepthLayer::Far {
                self.draw_flake(flake, frame.theme, target);
            }
        }
        for ic in frame.icicles {
            icicle::draw_icicle_with_theme(ic, frame.theme, target);
        }
        for shard in frame.shards {
            icicle::draw_falling_shard(shard, target);
        }
        for (idx, drift) in frame.drifts.iter().enumerate() {
            if let Some(heights) = frame.drift_heights(drift) {
                self.draw_cached_drift_strip(
                    drift,
                    heights,
                    frame.drift_overhang(idx, drift::OVERHANG_MAX_DROP as u8),
                    frame.theme,
                    target,
                    tile_mask,
                );
            }
        }
        for clump in frame.clumps {
            clump::draw_cascade_clump(clump, target);
        }
        for plow in frame.snowplows {
            let plow_scale = if plow.ui_scale.is_finite() && plow.ui_scale > 0.0 {
                plow.ui_scale.clamp(0.75, 2.5)
            } else {
                ui_scale
            };
            toy::draw_snowplow_scaled(plow, plow_scale, target);
        }
        for snowman in frame.snowmen {
            let man_scale = if snowman.ui_scale.is_finite() && snowman.ui_scale > 0.0 {
                snowman.ui_scale.clamp(0.75, 2.5)
            } else {
                ui_scale
            };
            toy::draw_snowman_scaled_with_wind(snowman, man_scale, frame.wind, target);
        }
        for ball in frame.snowballs {
            let ball_scale = if ball.ui_scale.is_finite() && ball.ui_scale > 0.0 {
                ball.ui_scale.clamp(0.75, 2.5)
            } else {
                ui_scale
            };
            toy::draw_snowball_scaled(ball, ball_scale, target);
        }
        for flake in frame.flakes {
            if flake.depth != DepthLayer::Far {
                self.draw_flake(flake, frame.theme, target);
            }
        }
    }

    /// Rasterizes `frame` into `target` using 32x32 tile-grid dirty tracking, corner-frost
    /// retention, and unchanged snowbank tile retention, clearing only changed or newly vacated tiles.
    ///
    /// Returns the changed screen-space rectangle when pixels were cleared or drawn,
    /// `Some(target.screen)` on the first draw or when `target.screen` changes, or `None`
    /// when `target` is invalid or both static frost and drift hashes are unchanged and no
    /// ephemeral primitives (flakes, icicles, shards, clumps, toys) occupy either frame.
    pub fn draw_dirty(
        &mut self,
        frame: Frame<'_>,
        mut target: BgraTarget<'_>,
        dirty: &mut DirtyTracker,
    ) -> Option<Rect> {
        let (width, height, row_bytes) = validate_target(&target)?;
        let ui_scale = if frame.ui_scale.is_finite() {
            frame.ui_scale.clamp(0.75, 2.5)
        } else {
            1.0
        };
        let target_w = i32::try_from(width).ok()?;
        let target_h = i32::try_from(height).ok()?;
        let tile_cols = ((target_w + DIRTY_TILE_SIZE - 1) / DIRTY_TILE_SIZE) as u16;
        let tile_rows = ((target_h + DIRTY_TILE_SIZE - 1) / DIRTY_TILE_SIZE) as u16;
        let total_tiles = usize::from(tile_cols) * usize::from(tile_rows);
        let word_count = total_tiles.div_ceil(64);

        let ephemeral_bounds = collect_ephemeral_tiles_and_bounds(
            frame,
            target.screen,
            tile_cols,
            &mut self.tile_mask_scratch,
        );
        let drift_bounds = accumulate_drift_tile_hashes(
            frame,
            target.screen,
            tile_cols,
            tile_rows,
            &mut self.curr_drift_hashes_scratch,
        );
        let current_dyn_bounds = union_rects(ephemeral_bounds, drift_bounds);
        debug_assert_eq!(self.tile_mask_scratch.len(), word_count);
        debug_assert_eq!(self.curr_drift_hashes_scratch.len(), total_tiles);

        let frost_rects = frost::corner_frost_rects(target.screen, frame.frost_vignette, ui_scale);
        let has_frost = frost_rects.iter().any(|r| !r.is_empty());
        let frost_key = (
            ui_scale.to_bits(),
            theme_id(frame.theme),
            frost::intensity_to_u16(frame.frost_vignette),
        );

        let layout_changed = dirty.last_screen != Some(target.screen)
            || dirty.tile_cols != tile_cols
            || dirty.tile_rows != tile_rows
            || dirty.prev_tiles.len() != word_count
            || dirty.prev_drift_hashes.len() != total_tiles;

        if layout_changed {
            for y in 0..height {
                let start = y * target.stride;
                target.bytes[start..start + row_bytes].fill(0);
            }
            if has_frost {
                frost::copy_corner_frost_cached_onto_zeroed(
                    &mut target,
                    frame.frost_vignette,
                    ui_scale,
                    frame.theme,
                    &mut self.frost_cache,
                );
            }
            self.draw_dynamic_primitives_masked(frame, &mut target, None);
            dirty.last_screen = Some(target.screen);
            dirty.last_bounds = current_dyn_bounds;
            dirty.last_frost_rects = frost_rects;
            dirty.last_frost_key = Some(frost_key);
            dirty.tile_cols = tile_cols;
            dirty.tile_rows = tile_rows;
            dirty.prev_tiles.clear();
            dirty.prev_tiles.extend_from_slice(&self.tile_mask_scratch);
            dirty.prev_drift_hashes.clear();
            dirty
                .prev_drift_hashes
                .extend_from_slice(&self.curr_drift_hashes_scratch);
            return Some(target.screen);
        }

        let frost_changed =
            dirty.last_frost_key != Some(frost_key) || dirty.last_frost_rects != frost_rects;

        self.redraw_mask_scratch.clear();
        self.redraw_mask_scratch.resize(word_count, 0);
        for (dst, (&prev_w, &curr_w)) in self
            .redraw_mask_scratch
            .iter_mut()
            .zip(dirty.prev_tiles.iter().zip(self.tile_mask_scratch.iter()))
        {
            *dst = prev_w | curr_w;
        }
        for (tile_idx, (&prev_h, &curr_h)) in dirty
            .prev_drift_hashes
            .iter()
            .zip(self.curr_drift_hashes_scratch.iter())
            .enumerate()
        {
            if prev_h != curr_h {
                let tx = tile_idx % usize::from(tile_cols);
                let ty = tile_idx / usize::from(tile_cols);
                set_tile_bit(&mut self.redraw_mask_scratch, tile_cols, tx, ty);
            }
        }
        if frost_changed {
            for rect in dirty.last_frost_rects.into_iter().chain(frost_rects) {
                if let Some(clipped) = rect.intersect(target.screen) {
                    mark_local_rect(
                        target.screen,
                        tile_cols,
                        &mut self.redraw_mask_scratch,
                        clipped.left - target.screen.left,
                        clipped.top - target.screen.top,
                        clipped.right - target.screen.left,
                        clipped.bottom - target.screen.top,
                    );
                }
            }
        }

        let changed = compute_tile_mask_bounds(
            target.screen,
            tile_cols,
            tile_rows,
            &self.redraw_mask_scratch,
        );
        if changed.is_some() {
            let prepared_frost = if has_frost {
                frost::prepare_corner_frost_for_target(
                    target_w,
                    target_h,
                    frame.frost_vignette,
                    ui_scale,
                    frame.theme,
                    &mut self.frost_cache,
                )
            } else {
                None
            };
            clear_marked_tiles(
                &mut target,
                &self.redraw_mask_scratch,
                tile_cols,
                tile_rows,
                prepared_frost.as_ref(),
            );
            let redraw_mask = std::mem::take(&mut self.redraw_mask_scratch);
            self.draw_dynamic_primitives_masked(
                frame,
                &mut target,
                Some((tile_cols, &redraw_mask)),
            );
            self.redraw_mask_scratch = redraw_mask;
        }

        dirty.last_bounds = current_dyn_bounds;
        dirty.last_frost_rects = frost_rects;
        dirty.last_frost_key = Some(frost_key);
        dirty.prev_tiles.copy_from_slice(&self.tile_mask_scratch);
        dirty
            .prev_drift_hashes
            .copy_from_slice(&self.curr_drift_hashes_scratch);
        changed
    }
}

fn blit_chunk_masked(
    chunk_bytes: &[u8],
    chunk_stride: usize,
    chunk_rect: Rect,
    vis: Rect,
    target: &mut BgraTarget<'_>,
    tile_mask: Option<(u16, &[u64])>,
) {
    let screen_left = target.screen.left;
    let screen_top = target.screen.top;
    let vis_lx0 = vis.left - screen_left;
    let vis_lx1 = vis.right - screen_left;
    let vis_ly0 = vis.top - screen_top;
    let vis_ly1 = vis.bottom - screen_top;

    let Some((tile_cols, mask)) = tile_mask else {
        let copy_w = vis.width() as usize;
        let copy_h = vis.height() as usize;
        let src_x0 = (vis.left - chunk_rect.left) as usize;
        let src_y0 = (vis.top - chunk_rect.top) as usize;
        let dst_x0 = vis_lx0 as usize;
        let dst_y0 = vis_ly0 as usize;
        for row in 0..copy_h {
            let src_row_off = (src_y0 + row) * chunk_stride + src_x0 * 4;
            let dst_row_off = (dst_y0 + row) * target.stride + dst_x0 * 4;
            let src_row = &chunk_bytes[src_row_off..src_row_off + copy_w * 4];
            let dst_row = &mut target.bytes[dst_row_off..dst_row_off + copy_w * 4];
            for (spx, dpx) in src_row
                .as_chunks::<4>()
                .0
                .iter()
                .zip(dst_row.as_chunks_mut::<4>().0.iter_mut())
            {
                let sa = spx[3];
                if sa == 0 {
                    continue;
                }
                if sa == 255 || dpx[3] == 0 {
                    *dpx = *spx;
                } else {
                    blend_premul_src_over_bgra(dpx, spx[0], spx[1], spx[2], sa);
                }
            }
        }
        return;
    };

    let ty0 = (vis_ly0 / DIRTY_TILE_SIZE) as usize;
    let ty1 = ((vis_ly1 - 1) / DIRTY_TILE_SIZE) as usize;
    let tx_min = (vis_lx0 / DIRTY_TILE_SIZE) as usize;
    let tx_max = ((vis_lx1 - 1) / DIRTY_TILE_SIZE) as usize;

    for ty in ty0..=ty1 {
        let band_ly0 = vis_ly0.max((ty as i32) * DIRTY_TILE_SIZE);
        let band_ly1 = vis_ly1.min(((ty as i32) + 1) * DIRTY_TILE_SIZE);
        if band_ly1 <= band_ly0 {
            continue;
        }
        let mut tx = tx_min;
        while tx <= tx_max {
            if !is_tile_marked(mask, tile_cols, tx, ty) {
                tx += 1;
                continue;
            }
            let tx0 = tx;
            tx += 1;
            while tx <= tx_max && is_tile_marked(mask, tile_cols, tx, ty) {
                tx += 1;
            }
            let span_lx0 = vis_lx0.max((tx0 as i32) * DIRTY_TILE_SIZE);
            let span_lx1 = vis_lx1.min((tx as i32) * DIRTY_TILE_SIZE);
            if span_lx1 <= span_lx0 {
                continue;
            }
            let copy_w = (span_lx1 - span_lx0) as usize;
            let src_x0 = (span_lx0 + screen_left - chunk_rect.left) as usize;
            let dst_x0 = span_lx0 as usize;
            for ly in band_ly0..band_ly1 {
                let src_y = (ly + screen_top - chunk_rect.top) as usize;
                let src_row_off = src_y * chunk_stride + src_x0 * 4;
                let dst_row_off = (ly as usize) * target.stride + dst_x0 * 4;
                let src_row = &chunk_bytes[src_row_off..src_row_off + copy_w * 4];
                let dst_row = &mut target.bytes[dst_row_off..dst_row_off + copy_w * 4];
                for (spx, dpx) in src_row
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .zip(dst_row.as_chunks_mut::<4>().0.iter_mut())
                {
                    let sa = spx[3];
                    if sa == 0 {
                        continue;
                    }
                    if sa == 255 || dpx[3] == 0 {
                        *dpx = *spx;
                    } else {
                        blend_premul_src_over_bgra(dpx, spx[0], spx[1], spx[2], sa);
                    }
                }
            }
        }
    }
}

fn compute_tile_mask_bounds(
    screen: Rect,
    tile_cols: u16,
    tile_rows: u16,
    tile_mask: &[u64],
) -> Option<Rect> {
    let cols = usize::from(tile_cols);
    let rows = usize::from(tile_rows);
    let target_w = screen.width();
    let target_h = screen.height();
    let mut min_tx = usize::MAX;
    let mut max_tx = 0usize;
    let mut min_ty = usize::MAX;
    let mut max_ty = 0usize;

    for ty in 0..rows {
        let row_base = ty * cols;
        for tx in 0..cols {
            let idx = row_base + tx;
            if (tile_mask[idx >> 6] & (1u64 << (idx & 63))) != 0 {
                min_tx = min_tx.min(tx);
                max_tx = max_tx.max(tx);
                min_ty = min_ty.min(ty);
                max_ty = max_ty.max(ty);
            }
        }
    }
    if min_tx == usize::MAX {
        return None;
    }
    let lx0 = (min_tx as i32) * DIRTY_TILE_SIZE;
    let ly0 = (min_ty as i32) * DIRTY_TILE_SIZE;
    let lx1 = ((max_tx as i32 + 1) * DIRTY_TILE_SIZE).min(target_w);
    let ly1 = ((max_ty as i32 + 1) * DIRTY_TILE_SIZE).min(target_h);
    local_i32_to_screen_rect(screen, lx0, ly0, lx1, ly1)
}

fn accumulate_drift_tile_hashes(
    frame: Frame<'_>,
    screen: Rect,
    tile_cols: u16,
    tile_rows: u16,
    out_hashes: &mut Vec<u64>,
) -> Option<Rect> {
    let total_tiles = usize::from(tile_cols) * usize::from(tile_rows);
    out_hashes.clear();
    out_hashes.resize(total_tiles, 0);
    if total_tiles == 0 || screen.is_empty() {
        return None;
    }

    let mut bounds: Option<Rect> = None;

    let theme_tag = theme_id(frame.theme);
    let cols = usize::from(tile_cols);
    for (drift_idx, drift) in frame.drifts.iter().enumerate() {
        let Some(heights) = frame.drift_heights(drift) else {
            continue;
        };
        let Ok(total_len) = u32::try_from(heights.len()) else {
            continue;
        };
        if total_len == 0 {
            continue;
        }
        let eff_overhang =
            if heights.len() >= drift::OVERHANG_MIN_SEGMENT_LEN && drift.y >= screen.top {
                frame
                    .drift_overhang(drift_idx, drift::OVERHANG_MAX_DROP as u8)
                    .min(drift::OVERHANG_MAX_DROP as u8)
            } else {
                0
            };
        let vis_col_lo =
            (i64::from(screen.left) - i64::from(drift.x0)).clamp(0, heights.len() as i64) as usize;
        let vis_col_hi =
            (i64::from(screen.right) - i64::from(drift.x0)).clamp(0, heights.len() as i64) as usize;
        if vis_col_hi <= vis_col_lo {
            continue;
        }
        let first_chunk = vis_col_lo / DRIFT_CHUNK_WIDTH;
        let last_chunk = (vis_col_hi - 1) / DRIFT_CHUNK_WIDTH;
        let end_left_h = heights[0];
        let end_right_h = heights[heights.len() - 1];

        for chunk_ordinal in first_chunk..=last_chunk {
            let c0 = chunk_ordinal * DRIFT_CHUNK_WIDTH;
            let c1 = (c0 + DRIFT_CHUNK_WIDTH).min(heights.len());
            let Some(&chunk_max_h) = heights[c0..c1].iter().max() else {
                continue;
            };
            if chunk_max_h == 0 {
                continue;
            }
            let chunk_overhang = if chunk_max_h >= drift::OVERHANG_MIN_HEIGHT {
                eff_overhang
            } else {
                0
            };
            let Some(chunk_x0) = drift.x0.checked_add(c0 as i32) else {
                continue;
            };
            let Some(chunk_x1) = drift.x0.checked_add(c1 as i32) else {
                continue;
            };
            let Some(top_y) = drift.y.checked_sub(i32::from(chunk_max_h)) else {
                continue;
            };
            let Some(bot_y) = drift.y.checked_add(i32::from(chunk_overhang)) else {
                continue;
            };
            let chunk_rect = Rect::new(chunk_x0, top_y, chunk_x1, bot_y);
            let Some(vis) = chunk_rect.intersect(screen) else {
                continue;
            };
            let Ok(chunk_idx) = u16::try_from(chunk_ordinal) else {
                continue;
            };
            let halo_start = c0.saturating_sub(DRIFT_CHUNK_HALO);
            let halo_end = (c1 + DRIFT_CHUNK_HALO).min(heights.len());
            let key = DriftChunkKey {
                owner_id: drift.owner.0,
                chunk_idx,
                chunk_w: (c1 - c0) as u16,
                total_len,
                chunk_max_h,
                overhang_drop: chunk_overhang,
                theme_id: theme_tag,
                end_left_h,
                end_right_h,
                halo_hash: hash_heights_fnv1a(&heights[halo_start..halo_end]),
            };
            let sig = drift_chunk_signature(drift_idx, drift.x0, drift.y, &key);
            expand_bounds(&mut bounds, Some(vis));
            let lx0 = vis.left - screen.left;
            let lx1 = vis.right - screen.left;
            let ly0 = vis.top - screen.top;
            let ly1 = vis.bottom - screen.top;
            let tx0 = (lx0 / DIRTY_TILE_SIZE) as usize;
            let tx1 = ((lx1 - 1) / DIRTY_TILE_SIZE) as usize;
            let ty0 = (ly0 / DIRTY_TILE_SIZE) as usize;
            let ty1 = ((ly1 - 1) / DIRTY_TILE_SIZE) as usize;
            for ty in ty0..=ty1 {
                let row_base = ty * cols;
                for tx in tx0..=tx1 {
                    let t_idx = row_base + tx;
                    out_hashes[t_idx] = splitmix64(out_hashes[t_idx] ^ sig);
                }
            }
        }
    }
    bounds
}

const fn theme_id(theme: WinterTheme) -> u8 {
    match theme {
        WinterTheme::ClassicFrost => 0,
        WinterTheme::ArcticAurora => 1,
        WinterTheme::MoonlitSilver => 2,
        WinterTheme::CozyHearth => 3,
        WinterTheme::HolidaySparkle => 4,
    }
}

fn clear_marked_tiles(
    target: &mut BgraTarget<'_>,
    tile_mask: &[u64],
    tile_cols: u16,
    tile_rows: u16,
    restore_frost: Option<&frost::PreparedCornerFrost<'_>>,
) {
    let target_w = target.screen.width();
    let target_h = target.screen.height();
    let cols = usize::from(tile_cols);
    let rows = usize::from(tile_rows);

    for ty in 0..rows {
        let row_base = ty * cols;
        let ly0 = (ty as i32) * DIRTY_TILE_SIZE;
        let ly1 = (ly0 + DIRTY_TILE_SIZE).min(target_h);
        if ly1 <= ly0 {
            continue;
        }

        let mut tx = 0usize;
        while tx < cols {
            let idx = row_base + tx;
            if (tile_mask[idx >> 6] & (1u64 << (idx & 63))) == 0 {
                tx += 1;
                continue;
            }
            let tx0 = tx;
            tx += 1;
            while tx < cols {
                let next_idx = row_base + tx;
                if (tile_mask[next_idx >> 6] & (1u64 << (next_idx & 63))) == 0 {
                    break;
                }
                tx += 1;
            }
            let lx0 = (tx0 as i32) * DIRTY_TILE_SIZE;
            let lx1 = ((tx as i32) * DIRTY_TILE_SIZE).min(target_w);
            if lx1 <= lx0 {
                continue;
            }

            let byte_x0 = (lx0 as usize) * 4;
            let clear_bytes = ((lx1 - lx0) as usize) * 4;
            for ly in (ly0 as usize)..(ly1 as usize) {
                let start = ly * target.stride + byte_x0;
                target.bytes[start..start + clear_bytes].fill(0);
            }

            if let Some(params) = restore_frost {
                params.copy_onto_zeroed_span(target, lx0, ly0, lx1, ly1);
            }
        }
    }
}

#[inline]
fn mark_local_rect(
    screen: Rect,
    tile_cols: u16,
    out_mask: &mut [u64],
    cx0: i32,
    cy0: i32,
    cx1: i32,
    cy1: i32,
) -> Option<Rect> {
    let clipped = local_i32_to_screen_rect(screen, cx0, cy0, cx1, cy1)?;
    let lx0 = clipped.left - screen.left;
    let ly0 = clipped.top - screen.top;
    let lx1 = clipped.right - screen.left;
    let ly1 = clipped.bottom - screen.top;
    let tx0 = (lx0 / DIRTY_TILE_SIZE) as usize;
    let tx1 = ((lx1 - 1) / DIRTY_TILE_SIZE) as usize;
    let ty0 = (ly0 / DIRTY_TILE_SIZE) as usize;
    let ty1 = ((ly1 - 1) / DIRTY_TILE_SIZE) as usize;
    let cols = usize::from(tile_cols);
    for ty in ty0..=ty1 {
        let row_base = ty * cols;
        for tx in tx0..=tx1 {
            let idx = row_base + tx;
            out_mask[idx >> 6] |= 1u64 << (idx & 63);
        }
    }
    Some(clipped)
}

#[inline]
fn mark_local_f64_rect(
    screen: Rect,
    tile_cols: u16,
    out_mask: &mut [u64],
    lx0: f64,
    ly0: f64,
    lx1: f64,
    ly1: f64,
) -> Option<Rect> {
    if !lx0.is_finite() || !ly0.is_finite() || !lx1.is_finite() || !ly1.is_finite() {
        return None;
    }
    let target_w = f64::from(screen.width());
    let target_h = f64::from(screen.height());
    let cx0 = lx0.floor().clamp(0.0, target_w) as i32;
    let cy0 = ly0.floor().clamp(0.0, target_h) as i32;
    let cx1 = lx1.ceil().clamp(0.0, target_w) as i32;
    let cy1 = ly1.ceil().clamp(0.0, target_h) as i32;
    mark_local_rect(screen, tile_cols, out_mask, cx0, cy0, cx1, cy1)
}

#[inline]
fn validate_target(target: &BgraTarget<'_>) -> Option<(usize, usize, usize)> {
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
    Some((width, height, row_bytes))
}

#[inline]
fn local_i32_to_screen_rect(screen: Rect, lx0: i32, ly0: i32, lx1: i32, ly1: i32) -> Option<Rect> {
    if lx1 <= lx0 || ly1 <= ly0 {
        return None;
    }
    let left = (i64::from(screen.left) + i64::from(lx0))
        .clamp(i64::from(screen.left), i64::from(screen.right)) as i32;
    let top = (i64::from(screen.top) + i64::from(ly0))
        .clamp(i64::from(screen.top), i64::from(screen.bottom)) as i32;
    let right = (i64::from(screen.left) + i64::from(lx1))
        .clamp(i64::from(screen.left), i64::from(screen.right)) as i32;
    let bottom = (i64::from(screen.top) + i64::from(ly1))
        .clamp(i64::from(screen.top), i64::from(screen.bottom)) as i32;
    let rect = Rect::new(left, top, right, bottom);
    if rect.is_empty() { None } else { Some(rect) }
}

#[inline]
fn union_rects(a: Option<Rect>, b: Option<Rect>) -> Option<Rect> {
    match (a, b) {
        (Some(r1), Some(r2)) => Some(Rect::new(
            r1.left.min(r2.left),
            r1.top.min(r2.top),
            r1.right.max(r2.right),
            r1.bottom.max(r2.bottom),
        )),
        (Some(r), None) | (None, Some(r)) => Some(r),
        (None, None) => None,
    }
}

#[inline]
fn expand_bounds(acc: &mut Option<Rect>, candidate: Option<Rect>) {
    *acc = union_rects(*acc, candidate);
}

fn collect_ephemeral_tiles_and_bounds(
    frame: Frame<'_>,
    screen: Rect,
    tile_cols: u16,
    out_mask: &mut Vec<u64>,
) -> Option<Rect> {
    if screen.is_empty() {
        out_mask.clear();
        return None;
    }
    let tile_rows = ((screen.height() + DIRTY_TILE_SIZE - 1) / DIRTY_TILE_SIZE) as u16;
    let word_count = (usize::from(tile_cols) * usize::from(tile_rows)).div_ceil(64);
    out_mask.clear();
    out_mask.resize(word_count, 0);

    let screen_left = f64::from(screen.left);
    let screen_top = f64::from(screen.top);
    let ui_scale = if frame.ui_scale.is_finite() {
        frame.ui_scale.clamp(0.75, 2.5)
    } else {
        1.0
    };
    let mut bounds: Option<Rect> = None;

    for ic in frame.icicles {
        if ic.alpha == 0
            || !ic.x.is_finite()
            || !ic.length.is_finite()
            || !ic.root_width.is_finite()
            || !ic.glint_phase_rad.is_finite()
            || ic.length <= 0.0
            || ic.root_width <= 0.0
        {
            continue;
        }
        let local_cx = f64::from(ic.x) - screen_left;
        let local_top = f64::from(ic.root_y) - screen_top;
        let root_half = (f64::from(ic.root_width) * 0.5).max(0.5);
        let max_half = root_half * 1.08 + 2.5;
        expand_bounds(
            &mut bounds,
            mark_local_f64_rect(
                screen,
                tile_cols,
                out_mask,
                local_cx - max_half,
                local_top - 1.0,
                local_cx + max_half,
                local_top + f64::from(ic.length) + 2.0,
            ),
        );
    }

    for shard in frame.shards {
        if shard.alpha == 0
            || !shard.x.is_finite()
            || !shard.y.is_finite()
            || !shard.length.is_finite()
            || !shard.width.is_finite()
            || !shard.angle_rad.is_finite()
            || shard.length <= 0.0
            || shard.width <= 0.0
        {
            continue;
        }
        let local_cx = f64::from(shard.x) - screen_left;
        let local_cy = f64::from(shard.y) - screen_top;
        let half_len = (f64::from(shard.length) * 0.5).max(0.5);
        let half_wid = (f64::from(shard.width) * 0.5).max(0.5);
        let bound_r = half_len.hypot(half_wid) + 2.5;
        expand_bounds(
            &mut bounds,
            mark_local_f64_rect(
                screen,
                tile_cols,
                out_mask,
                local_cx - bound_r,
                local_cy - bound_r,
                local_cx + bound_r,
                local_cy + bound_r,
            ),
        );
    }

    for clump in frame.clumps {
        if !clump.x.is_finite()
            || !clump.y.is_finite()
            || !clump.radius.is_finite()
            || !clump.angle_rad.is_finite()
            || !clump.stretch.is_finite()
            || clump.alpha == 0
            || clump.radius <= 0.0
            || clump.stretch <= 0.0
        {
            continue;
        }
        let local_cx = f64::from(clump.x) - screen_left;
        let local_cy = f64::from(clump.y) - screen_top;
        let r = f64::from(clump.radius).max(0.5);
        let st = f64::from(clump.stretch).clamp(0.1, 8.0);
        let half = r * st.max(1.0) + 2.5;
        expand_bounds(
            &mut bounds,
            mark_local_f64_rect(
                screen,
                tile_cols,
                out_mask,
                local_cx - half,
                local_cy - half,
                local_cx + half,
                local_cy + half,
            ),
        );
    }

    for plow in frame.snowplows {
        if !plow.x.is_finite()
            || !plow.baseline_y.is_finite()
            || !plow.tread_phase.is_finite()
            || !plow.beacon_phase.is_finite()
        {
            continue;
        }
        let plow_scale = if plow.ui_scale.is_finite() && plow.ui_scale > 0.0 {
            plow.ui_scale.clamp(0.75, 2.5)
        } else {
            ui_scale
        };
        let scale = f64::from(plow_scale);
        let local_x = f64::from(plow.x) - screen_left;
        let local_y = f64::from(plow.baseline_y) - screen_top;
        let mut lx0 = local_x - 38.0 * scale - 2.0;
        let mut lx1 = local_x + 38.0 * scale + 2.0;
        if plow.clip_x0 < plow.clip_x1 {
            lx0 = lx0.max(f64::from(plow.clip_x0) - screen_left);
            lx1 = lx1.min(f64::from(plow.clip_x1) - screen_left);
        }
        if lx1 > lx0 {
            expand_bounds(
                &mut bounds,
                mark_local_f64_rect(
                    screen,
                    tile_cols,
                    out_mask,
                    lx0,
                    local_y - 32.0 * scale - 2.0,
                    lx1,
                    local_y + 2.0,
                ),
            );
        }
    }

    for snowman in frame.snowmen {
        if !snowman.x.is_finite()
            || !snowman.baseline_y.is_finite()
            || !snowman.melt.is_finite()
            || !snowman.sway_phase.is_finite()
            || !snowman.lean_rad.is_finite()
            || !snowman.squash.is_finite()
            || !snowman.wave_phase.is_finite()
            || !snowman.wave_strength.is_finite()
            || !snowman.look_x.is_finite()
            || snowman.tier_radii.iter().any(|r| !r.is_finite())
            || snowman.tier_offsets_y.iter().any(|o| !o.is_finite())
        {
            continue;
        }
        let tiers = snowman.visible_tiers.min(3);
        let melt = f64::from(snowman.melt).clamp(0.0, 1.0);
        let r0 = f64::from(snowman.tier_radii[0]);
        if tiers == 0 || melt >= 1.0 || r0 <= 0.0 {
            continue;
        }
        let man_scale = if snowman.ui_scale.is_finite() && snowman.ui_scale > 0.0 {
            snowman.ui_scale.clamp(0.75, 2.5)
        } else {
            ui_scale
        };
        let scale = f64::from(man_scale);
        let r1 = f64::from(snowman.tier_radii[1]).max(0.0);
        let r2 = f64::from(snowman.tier_radii[2]).max(0.0);
        let max_r = r0.max(r1).max(r2);
        let max_off = snowman
            .tier_offsets_y
            .iter()
            .copied()
            .fold(0.0_f32, f32::max)
            .max(0.0);
        let local_x = f64::from(snowman.x) - screen_left;
        let local_y = f64::from(snowman.baseline_y) - screen_top;
        let squash_y_max = (1.0 - f64::from(snowman.squash).clamp(-0.25, 0.35)).max(1.0);
        let top_h = ((r0 + r1 + r2) * 2.05 * squash_y_max
            + r2 * 1.45 * squash_y_max
            + f64::from(max_off)
            + 14.0)
            * scale
            + 4.0;
        let lean_x = top_h * f64::from(snowman.lean_rad).clamp(-0.65, 0.65).abs().sin() * 0.72;
        let half_w = (max_r * 3.1 + 14.0) * scale + lean_x + 4.0;
        expand_bounds(
            &mut bounds,
            mark_local_f64_rect(
                screen,
                tile_cols,
                out_mask,
                local_x - half_w,
                local_y - top_h,
                local_x + half_w,
                local_y + 2.0,
            ),
        );
    }

    for ball in frame.snowballs {
        if !ball.x.is_finite()
            || !ball.y.is_finite()
            || !ball.radius.is_finite()
            || !ball.baseline_y.is_finite()
            || !ball.spin_rad.is_finite()
            || !ball.squash.is_finite()
            || ball.alpha == 0
            || ball.radius <= 0.0
        {
            continue;
        }
        let ball_scale = if ball.ui_scale.is_finite() && ball.ui_scale > 0.0 {
            ball.ui_scale.clamp(0.75, 2.5)
        } else {
            ui_scale
        };
        let scale = f64::from(ball_scale);
        let r = f64::from(ball.radius) * scale;
        let local_x = f64::from(ball.x) - screen_left;
        let local_y = f64::from(ball.y) - screen_top;
        let local_base_y = f64::from(ball.baseline_y) - screen_top;
        let half_w = r * 1.45 + 3.0;
        let mut bx0 = local_x - half_w;
        let mut bx1 = local_x + half_w;
        if ball.clip_x0 < ball.clip_x1 {
            bx0 = bx0.max(f64::from(ball.clip_x0) - screen_left);
            bx1 = bx1.min(f64::from(ball.clip_x1) - screen_left);
        }
        if bx1 > bx0 {
            let y0 = (local_y - r * 1.45 - 2.0).min(local_base_y - 2.0 * scale - 2.0);
            let y1 = local_base_y + 2.0;
            expand_bounds(
                &mut bounds,
                mark_local_f64_rect(screen, tile_cols, out_mask, bx0, y0, bx1, y1),
            );
        }
    }

    for flake in frame.flakes {
        if !flake.x.is_finite()
            || !flake.y.is_finite()
            || !flake.radius.is_finite()
            || flake.alpha == 0
            || flake.radius <= 0.0
        {
            continue;
        }
        let local_x = f64::from(flake.x) - screen_left;
        let local_y = f64::from(flake.y) - screen_top;
        let r = f64::from(flake.radius).max(0.5);
        expand_bounds(
            &mut bounds,
            mark_local_f64_rect(
                screen,
                tile_cols,
                out_mask,
                local_x - r - 2.0,
                local_y - r - 2.0,
                local_x + r + 2.0,
                local_y + r + 2.0,
            ),
        );
    }

    bounds
}

impl Rasterizer for SoftwareRasterizer {
    fn draw(&mut self, frame: Frame<'_>, mut target: BgraTarget<'_>) {
        let Some((_width, height, row_bytes)) = validate_target(&target) else {
            return;
        };

        // Clear only the active pixel rows inside the target slice.
        for y in 0..height {
            let start = y * target.stride;
            target.bytes[start..start + row_bytes].fill(0);
        }

        let ui_scale = if frame.ui_scale.is_finite() {
            frame.ui_scale.clamp(0.75, 2.5)
        } else {
            1.0
        };
        frost::copy_corner_frost_cached_onto_zeroed(
            &mut target,
            frame.frost_vignette,
            ui_scale,
            frame.theme,
            &mut self.frost_cache,
        );
        self.draw_dynamic_primitives_masked(frame, &mut target, None);
    }

    fn draw_tracked(
        &mut self,
        frame: Frame<'_>,
        target: BgraTarget<'_>,
        dirty: &mut DirtyRegionState,
    ) -> bool {
        self.draw_dirty(frame, target, dirty).is_some()
    }

    fn draw_tracked_rect(
        &mut self,
        frame: Frame<'_>,
        target: BgraTarget<'_>,
        dirty: &mut DirtyRegionState,
    ) -> Option<Rect> {
        self.draw_dirty(frame, target, dirty)
    }
}

#[inline(always)]
fn div255_round(x: u16) -> u8 {
    let t = u32::from(x) + 128;
    ((t + (t >> 8)) >> 8) as u8
}

/// Evaluates `div255_round(c0 * inv_a)` and `div255_round(c1 * inv_a)` in parallel via `u64` SWAR.
#[inline(always)]
fn div255_round_x2(c0: u8, c1: u8, inv_a: u16) -> (u8, u8) {
    let inv = u64::from(inv_a);
    let p0 = u64::from(c0) * inv + 128;
    let p1 = u64::from(c1) * inv + 128;
    let packed = p0 | (p1 << 32);
    let res = (packed + ((packed >> 8) & 0x0000_FFFF_0000_FFFF)) >> 8;
    ((res & 0xFF) as u8, ((res >> 32) & 0xFF) as u8)
}

#[inline]
fn premul_channel(channel: u8, alpha: u8) -> u8 {
    div255_round(u16::from(channel) * u16::from(alpha))
}

#[inline(always)]
pub(crate) fn blend_premul_src_over_bgra(dst: &mut [u8], sb: u8, sg: u8, sr: u8, sa: u8) {
    if sa == 0 {
        return;
    }
    if dst[3] == 0 {
        dst[0] = sb.min(sa);
        dst[1] = sg.min(sa);
        dst[2] = sr.min(sa);
        dst[3] = sa;
        return;
    }

    let inv_a = 255 - u16::from(sa);
    let (db, dg) = div255_round_x2(dst[0], dst[1], inv_a);
    let (dr, da) = div255_round_x2(dst[2], dst[3], inv_a);
    let out_b = (u16::from(sb) + u16::from(db)).min(255) as u8;
    let out_g = (u16::from(sg) + u16::from(dg)).min(255) as u8;
    let out_r = (u16::from(sr) + u16::from(dr)).min(255) as u8;
    let out_a = (u16::from(sa) + u16::from(da)).min(255) as u8;

    dst[0] = out_b.min(out_a);
    dst[1] = out_g.min(out_a);
    dst[2] = out_r.min(out_a);
    dst[3] = out_a;
}

struct FlakeDirectParams {
    cx0: i32,
    cy0: i32,
    cx1: i32,
    cy1: i32,
    cx_f32: f32,
    cy_f32: f32,
    inv_diam: f32,
    diam: f32,
    sin_a: f32,
    cos_a: f32,
    sdx_f32: f32,
    sdy_f32: f32,
    sdy_inv: f32,
    fill_x0: i32,
    fill_x1: i32,
    sh_x0: i32,
    sh_x1: i32,
    start_du: f32,
    dir_dt_dx_fp: i32,
    eff_alpha_u32: u32,
    eff_alpha_u16: u16,
    shadow_weight: u32,
    halo_bgr: [u8; 3],
    tint_bgr: [u32; 3],
    shade_bgr: [u32; 3],
}

#[inline]
fn horizontal_domain_bounds(
    center_x: f32,
    half_extent: f32,
    inv_diam: f32,
    cx0: i32,
    cx1: i32,
) -> (i32, i32) {
    let mut x0 = ((center_x - half_extent - 0.5).floor() as i32).clamp(cx0, cx1);
    while x0 < cx1 && ((x0 as f32 + 0.5) - center_x) * inv_diam < -0.5 {
        x0 += 1;
    }
    while x0 > cx0 && ((x0 as f32 - 0.5) - center_x) * inv_diam >= -0.5 {
        x0 -= 1;
    }
    let mut x1 = ((center_x + half_extent - 0.5).ceil() as i32 + 1).clamp(x0, cx1);
    while x1 > x0 && ((x1 as f32 - 0.5) - center_x) * inv_diam >= 0.5 {
        x1 -= 1;
    }
    while x1 < cx1 && ((x1 as f32 + 0.5) - center_x) * inv_diam < 0.5 {
        x1 += 1;
    }
    (x0, x1)
}

#[inline(always)]
fn blend_flake_mask_pixel(
    dst: &mut [u8],
    fill_mask: u8,
    shadow_mask: u8,
    dir_t_fp: i32,
    p: &FlakeDirectParams,
) {
    if shadow_mask != 0 || fill_mask != 0 {
        let fill_att = 256 - ((u32::from(fill_mask) * 218) >> 8);
        let shadow_a = ((u32::from(shadow_mask) * fill_att * p.eff_alpha_u32 * p.shadow_weight
            + 8_355_840)
            >> 24)
            .min(255) as u8;
        let fill_a = div255_round(u16::from(fill_mask) * p.eff_alpha_u16);
        blend_flake_pixel_fused(
            dst,
            p.halo_bgr,
            shadow_a,
            fill_a,
            dir_t_fp,
            p.tint_bgr,
            p.shade_bgr,
        );
    }
}

#[inline(always)]
fn flake_direct_row_span(
    ly: i32,
    fill_r_sq: f32,
    p: &FlakeDirectParams,
) -> Option<(i32, i32, f32, bool, bool)> {
    let py = ly as f32 + 0.5;
    let dv_fill = (py - p.cy_f32) * p.inv_diam;
    let fill_row_in = (-0.5..0.5).contains(&dv_fill);
    let dv_sh = dv_fill - p.sdy_inv;
    let sh_row_in = (-0.5..0.5).contains(&dv_sh);
    if !fill_row_in && !sh_row_in {
        return None;
    }

    let mut fx0 = f32::INFINITY;
    let mut fx1 = f32::NEG_INFINITY;
    if fill_row_in && dv_fill * dv_fill < fill_r_sq {
        let half_x = (fill_r_sq - dv_fill * dv_fill).sqrt() * p.diam + 1.0;
        fx0 = fx0.min(p.cx_f32 - half_x);
        fx1 = fx1.max(p.cx_f32 + half_x);
    }
    if sh_row_in && dv_sh * dv_sh < fill_r_sq {
        let half_x = (fill_r_sq - dv_sh * dv_sh).sqrt() * p.diam + 1.0;
        let sh_cx = p.cx_f32 + p.sdx_f32;
        fx0 = fx0.min(sh_cx - half_x);
        fx1 = fx1.max(sh_cx + half_x);
    }
    if fx1 <= fx0 {
        return None;
    }
    let row_x0 = (fx0.floor() as i32).clamp(p.cx0, p.cx1);
    let row_x1 = (fx1.ceil() as i32).clamp(p.cx0, p.cx1);
    if row_x0 >= row_x1 {
        return None;
    }
    Some((row_x0, row_x1, dv_fill, fill_row_in, sh_row_in))
}

#[inline(never)]
fn draw_flake_unrotated_rows<
    const SHIFT: u32,
    const SIZE: usize,
    const LEN: usize,
    const ROW_V_LEN: usize,
>(
    sprite: &[u8; LEN],
    fill_r_sq: f32,
    p: &FlakeDirectParams,
    target: &mut BgraTarget<'_>,
) {
    const {
        assert!(
            SIZE == (1usize << SHIFT)
                && LEN == SIZE * SIZE
                && ROW_V_LEN == SIZE + 2
                && SIZE <= HERO_SIZE
        );
    }
    let fill_center = (SIZE as f32) * 0.5 - 0.5;
    let tex_scale = (SIZE as f32) * p.inv_diam;
    let dtx_dx_fp = (tex_scale * 65536.0) as i32;
    let sh_dtx_fp = ((-p.sdx_f32 * tex_scale) * 65536.0) as i32;
    let sh_dty_fp = ((-p.sdy_f32 * tex_scale) * 65536.0) as i32;

    let mut fill_row_v = [0u32; ROW_V_LEN];
    let mut sh_row_v = [0u32; ROW_V_LEN];

    for ly in p.cy0..p.cy1 {
        let Some((row_x0, row_x1, dv_fill, fill_row_in, sh_row_in)) =
            flake_direct_row_span(ly, fill_r_sq, p)
        else {
            continue;
        };

        let skip = row_x0 - p.cx0;
        let mut tx_fp = ((p.start_du * (SIZE as f32) + fill_center) * 65536.0) as i32;
        let ty_fp = ((dv_fill * (SIZE as f32) + fill_center) * 65536.0) as i32;
        let mut dir_t_fp = ((p.start_du * 0.65 + dv_fill * 0.95 + 0.5) * 65536.0) as i32;
        if skip > 0 {
            tx_fp = tx_fp.wrapping_add(dtx_dx_fp.wrapping_mul(skip));
            dir_t_fp = dir_t_fp.wrapping_add(p.dir_dt_dx_fp.wrapping_mul(skip));
        }

        let fill_valid = fill_row_in
            && precompute_unrotated_row_v_pow2::<SHIFT, SIZE, LEN>(sprite, ty_fp, &mut fill_row_v);
        let sh_valid = sh_row_in
            && precompute_unrotated_row_v_pow2::<SHIFT, SIZE, LEN>(
                sprite,
                ty_fp.wrapping_add(sh_dty_fp),
                &mut sh_row_v,
            );
        let mut sh_tx_fp = tx_fp.wrapping_add(sh_dtx_fp);

        let row_offset = (ly as usize) * target.stride;
        let row = &mut target.bytes[row_offset..row_offset + (row_x1 as usize) * 4];
        for lx in row_x0..row_x1 {
            let fill_mask = if fill_valid && lx >= p.fill_x0 && lx < p.fill_x1 {
                sample_unrotated_col_v_pow2::<SIZE>(&fill_row_v, tx_fp)
            } else {
                0
            };
            let shadow_mask = if sh_valid && lx >= p.sh_x0 && lx < p.sh_x1 {
                sample_unrotated_col_v_pow2::<SIZE>(&sh_row_v, sh_tx_fp)
            } else {
                0
            };

            blend_flake_mask_pixel(
                &mut row[(lx as usize) * 4..][..4],
                fill_mask,
                shadow_mask,
                dir_t_fp,
                p,
            );

            tx_fp = tx_fp.wrapping_add(dtx_dx_fp);
            sh_tx_fp = sh_tx_fp.wrapping_add(dtx_dx_fp);
            dir_t_fp = dir_t_fp.wrapping_add(p.dir_dt_dx_fp);
        }
    }
}

#[inline(never)]
fn draw_flake_rotated_rows<const SHIFT: u32, const SIZE: usize, const LEN: usize>(
    sprite: &[u8; LEN],
    fill_r_sq: f32,
    p: &FlakeDirectParams,
    target: &mut BgraTarget<'_>,
) {
    const {
        assert!(SIZE == (1usize << SHIFT) && LEN == SIZE * SIZE);
    }
    let fill_center = (SIZE as f32) * 0.5 - 0.5;
    let tex_scale = (SIZE as f32) * p.inv_diam;
    let dtx_dx_fp = (p.cos_a * tex_scale * 65536.0) as i32;
    let dty_dx_fp = (p.sin_a * tex_scale * 65536.0) as i32;
    let sh_dtx_fp = (((-p.sdx_f32 * p.cos_a + p.sdy_f32 * p.sin_a) * tex_scale) * 65536.0) as i32;
    let sh_dty_fp = (((-p.sdx_f32 * p.sin_a - p.sdy_f32 * p.cos_a) * tex_scale) * 65536.0) as i32;

    for ly in p.cy0..p.cy1 {
        let Some((row_x0, row_x1, dv_fill, fill_row_in, sh_row_in)) =
            flake_direct_row_span(ly, fill_r_sq, p)
        else {
            continue;
        };

        let skip = row_x0 - p.cx0;
        let mut tx_fp = (((p.start_du * p.cos_a - dv_fill * p.sin_a) * (SIZE as f32) + fill_center)
            * 65536.0) as i32;
        let mut ty_fp = (((p.start_du * p.sin_a + dv_fill * p.cos_a) * (SIZE as f32) + fill_center)
            * 65536.0) as i32;
        let mut dir_t_fp = ((p.start_du * 0.65 + dv_fill * 0.95 + 0.5) * 65536.0) as i32;
        if skip > 0 {
            tx_fp = tx_fp.wrapping_add(dtx_dx_fp.wrapping_mul(skip));
            ty_fp = ty_fp.wrapping_add(dty_dx_fp.wrapping_mul(skip));
            dir_t_fp = dir_t_fp.wrapping_add(p.dir_dt_dx_fp.wrapping_mul(skip));
        }

        let row_offset = (ly as usize) * target.stride;
        let row = &mut target.bytes[row_offset..row_offset + (row_x1 as usize) * 4];

        let inner_x0 = row_x0.max(p.fill_x0).max(p.sh_x0);
        let inner_x1 = row_x1.min(p.fill_x1).min(p.sh_x1);
        if fill_row_in && sh_row_in && inner_x0 < inner_x1 {
            for lx in row_x0..inner_x0 {
                let fill_mask = if lx >= p.fill_x0 && lx < p.fill_x1 {
                    sample_pow2_bilinear_fp16::<SHIFT, SIZE, LEN>(sprite, tx_fp, ty_fp)
                } else {
                    0
                };
                let shadow_mask = if lx >= p.sh_x0 && lx < p.sh_x1 {
                    sample_pow2_bilinear_fp16::<SHIFT, SIZE, LEN>(
                        sprite,
                        tx_fp.wrapping_add(sh_dtx_fp),
                        ty_fp.wrapping_add(sh_dty_fp),
                    )
                } else {
                    0
                };
                blend_flake_mask_pixel(
                    &mut row[(lx as usize) * 4..][..4],
                    fill_mask,
                    shadow_mask,
                    dir_t_fp,
                    p,
                );
                tx_fp = tx_fp.wrapping_add(dtx_dx_fp);
                ty_fp = ty_fp.wrapping_add(dty_dx_fp);
                dir_t_fp = dir_t_fp.wrapping_add(p.dir_dt_dx_fp);
            }
            for lx in inner_x0..inner_x1 {
                let fill_mask = sample_pow2_bilinear_fp16::<SHIFT, SIZE, LEN>(sprite, tx_fp, ty_fp);
                let shadow_mask = sample_pow2_bilinear_fp16::<SHIFT, SIZE, LEN>(
                    sprite,
                    tx_fp.wrapping_add(sh_dtx_fp),
                    ty_fp.wrapping_add(sh_dty_fp),
                );
                blend_flake_mask_pixel(
                    &mut row[(lx as usize) * 4..][..4],
                    fill_mask,
                    shadow_mask,
                    dir_t_fp,
                    p,
                );
                tx_fp = tx_fp.wrapping_add(dtx_dx_fp);
                ty_fp = ty_fp.wrapping_add(dty_dx_fp);
                dir_t_fp = dir_t_fp.wrapping_add(p.dir_dt_dx_fp);
            }
            for lx in inner_x1..row_x1 {
                let fill_mask = if lx >= p.fill_x0 && lx < p.fill_x1 {
                    sample_pow2_bilinear_fp16::<SHIFT, SIZE, LEN>(sprite, tx_fp, ty_fp)
                } else {
                    0
                };
                let shadow_mask = if lx >= p.sh_x0 && lx < p.sh_x1 {
                    sample_pow2_bilinear_fp16::<SHIFT, SIZE, LEN>(
                        sprite,
                        tx_fp.wrapping_add(sh_dtx_fp),
                        ty_fp.wrapping_add(sh_dty_fp),
                    )
                } else {
                    0
                };
                blend_flake_mask_pixel(
                    &mut row[(lx as usize) * 4..][..4],
                    fill_mask,
                    shadow_mask,
                    dir_t_fp,
                    p,
                );
                tx_fp = tx_fp.wrapping_add(dtx_dx_fp);
                ty_fp = ty_fp.wrapping_add(dty_dx_fp);
                dir_t_fp = dir_t_fp.wrapping_add(p.dir_dt_dx_fp);
            }
        } else {
            for lx in row_x0..row_x1 {
                let fill_mask = if fill_row_in && lx >= p.fill_x0 && lx < p.fill_x1 {
                    sample_pow2_bilinear_fp16::<SHIFT, SIZE, LEN>(sprite, tx_fp, ty_fp)
                } else {
                    0
                };
                let shadow_mask = if sh_row_in && lx >= p.sh_x0 && lx < p.sh_x1 {
                    sample_pow2_bilinear_fp16::<SHIFT, SIZE, LEN>(
                        sprite,
                        tx_fp.wrapping_add(sh_dtx_fp),
                        ty_fp.wrapping_add(sh_dty_fp),
                    )
                } else {
                    0
                };
                blend_flake_mask_pixel(
                    &mut row[(lx as usize) * 4..][..4],
                    fill_mask,
                    shadow_mask,
                    dir_t_fp,
                    p,
                );
                tx_fp = tx_fp.wrapping_add(dtx_dx_fp);
                ty_fp = ty_fp.wrapping_add(dty_dx_fp);
                dir_t_fp = dir_t_fp.wrapping_add(p.dir_dt_dx_fp);
            }
        }
    }
}

#[inline(always)]
fn blend_flake_pixel_fused(
    dst: &mut [u8],
    halo_bgr: [u8; 3],
    shadow_a: u8,
    fill_a: u8,
    dir_t_fp: i32,
    tint_bgr: [u32; 3],
    shade_bgr: [u32; 3],
) {
    if fill_a == 0 {
        if shadow_a > 0 {
            blend_premul_bgra(dst, halo_bgr[0], halo_bgr[1], halo_bgr[2], shadow_a);
        }
        return;
    }

    let q = (dir_t_fp.clamp(0, 65_536) >> 8) as u32;
    let shade_q = (q * q * (768 - 2 * q) + 32_768) >> 16;
    let inv_q = 256 - shade_q;
    let fb = ((tint_bgr[0] * inv_q + shade_bgr[0] * shade_q + 128) >> 8) as u8;
    let fg = ((tint_bgr[1] * inv_q + shade_bgr[1] * shade_q + 128) >> 8) as u8;
    let fr = ((tint_bgr[2] * inv_q + shade_bgr[2] * shade_q + 128) >> 8) as u8;

    if shadow_a == 0 {
        blend_premul_bgra(dst, fb, fg, fr, fill_a);
        return;
    }

    let pfb = u16::from(premul_channel(fb, fill_a));
    let pfg = u16::from(premul_channel(fg, fill_a));
    let pfr = u16::from(premul_channel(fr, fill_a));
    let psb = premul_channel(halo_bgr[0], shadow_a);
    let psg = premul_channel(halo_bgr[1], shadow_a);
    let psr = premul_channel(halo_bgr[2], shadow_a);

    let inv_fa = 255 - u16::from(fill_a);
    let ca =
        (u16::from(fill_a) + u16::from(div255_round(u16::from(shadow_a) * inv_fa))).min(255) as u8;
    let cb = ((pfb + u16::from(div255_round(u16::from(psb) * inv_fa))).min(u16::from(ca))) as u8;
    let cg = ((pfg + u16::from(div255_round(u16::from(psg) * inv_fa))).min(u16::from(ca))) as u8;
    let cr = ((pfr + u16::from(div255_round(u16::from(psr) * inv_fa))).min(u16::from(ca))) as u8;
    blend_premul_src_over_bgra(dst, cb, cg, cr, ca);
}

#[inline]
pub(crate) fn blend_premul_bgra(dst: &mut [u8], src_b: u8, src_g: u8, src_r: u8, src_a: u8) {
    let pb = premul_channel(src_b, src_a);
    let pg = premul_channel(src_g, src_a);
    let pr = premul_channel(src_r, src_a);
    blend_premul_src_over_bgra(dst, pb, pg, pr, src_a);
}

#[cfg(test)]
mod tests {
    use super::{DRIFT_CACHE_MAX_ENTRIES, DirtyTracker, SoftwareRasterizer};
    use wf_core::{BgraTarget, DriftSegment, Flake, Frame, Rasterizer, Rect, WindowId};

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
    fn negative_origin_places_flake_at_local_offset() {
        let mut raster = SoftwareRasterizer::new();
        let screen = Rect::new(-1920, -100, -1820, 0); // 100x100
        let stride = 100 * 4;
        let mut bytes = vec![0u8; 100 * stride];

        let flake = Flake::basic(-1870.0, -50.0, 4.0, 0, 255);
        raster.draw(
            Frame {
                flakes: &[flake],
                ..Frame::empty()
            },
            BgraTarget {
                screen,
                stride,
                bytes: &mut bytes,
            },
        );

        let center_offset = 50 * stride + 50 * 4;
        assert!(bytes[center_offset + 3] > 0);
        // Corner far from the flake stays transparent.
        assert_eq!(&bytes[0..4], &[0, 0, 0, 0]);
        assert_premul_invariant(&bytes);
    }

    #[test]
    fn premultiplied_invariant_holds_for_flakes_and_drifts() {
        let mut raster = SoftwareRasterizer::new();
        let screen = Rect::new(0, 0, 128, 128);
        let stride = 128 * 4;
        let mut bytes = vec![0u8; 128 * stride];

        let contour = [12u8; 80];
        let drifts = [DriftSegment {
            owner: WindowId(1),
            x0: 20,
            y: 80,
            contour_start: 0,
            contour_len: 80,
        }];
        let flakes = [
            Flake::basic(60.0, 74.0, 5.0, 1, 210),
            Flake::basic(40.0, 30.0, 3.5, 2, 180),
        ];
        raster.draw(
            Frame {
                flakes: &flakes,
                drifts: &drifts,
                drift_contour: &contour,
                ..Frame::empty()
            },
            BgraTarget {
                screen,
                stride,
                bytes: &mut bytes,
            },
        );

        assert_premul_invariant(&bytes);
        let drift_sample = 75 * stride + 60 * 4;
        assert!(bytes[drift_sample + 3] > 0);
    }

    #[test]
    fn out_of_bounds_and_clipped_primitives_do_not_panic_or_corrupt_padding() {
        let mut raster = SoftwareRasterizer::new();
        let screen = Rect::new(0, 0, 32, 32);
        let stride = 32 * 4 + 16; // explicit row padding
        let mut bytes = vec![0x77u8; 32 * stride];

        let mut contour = vec![12u8; 30];
        contour.extend(std::iter::repeat_n(10u8, 100));
        let drifts = [
            DriftSegment {
                owner: WindowId(1),
                x0: -20,
                y: 6,
                contour_start: 0,
                contour_len: 30, // clips top and left
            },
            DriftSegment {
                owner: WindowId(2),
                x0: 500,
                y: 20,
                contour_start: 30,
                contour_len: 100, // fully off-screen
            },
        ];
        let flakes = [
            Flake::basic(-100.0, -100.0, 5.0, 3, 255),
            Flake::basic(31.5, 31.5, 4.0, 1, 255),
        ];

        raster.draw(
            Frame {
                flakes: &flakes,
                drifts: &drifts,
                drift_contour: &contour,
                ..Frame::empty()
            },
            BgraTarget {
                screen,
                stride,
                bytes: &mut bytes,
            },
        );

        // Padding bytes at the end of each row remain untouched.
        for y in 0..32 {
            let pad_start = y * stride + 32 * 4;
            assert!(bytes[pad_start..pad_start + 16].iter().all(|&b| b == 0x77));
            assert_premul_invariant(&bytes[y * stride..pad_start]);
        }
    }

    #[test]
    fn clearing_target_resets_nonzero_bytes_before_empty_frame() {
        let mut raster = SoftwareRasterizer::new();
        let screen = Rect::new(0, 0, 16, 16);
        let stride = 16 * 4;
        let mut bytes = vec![0xFFu8; 16 * stride];

        raster.draw(
            Frame::empty(),
            BgraTarget {
                screen,
                stride,
                bytes: &mut bytes,
            },
        );

        assert!(bytes.iter().all(|&b| b == 0));
    }

    #[test]
    fn invalid_buffer_size_and_stride_overflow_fail_closed() {
        let mut raster = SoftwareRasterizer::new();

        // Exact Codex repro: 1x2 target with stride = usize::MAX / 2 + 1 and 4-byte buffer.
        let mut tiny = [0xAAu8; 4];
        raster.draw(
            Frame::empty(),
            BgraTarget {
                screen: Rect::new(0, 0, 1, 2),
                stride: usize::MAX / 2 + 1,
                bytes: &mut tiny,
            },
        );
        assert_eq!(tiny, [0xAA; 4]);

        // Stride smaller than row_bytes fails closed.
        let mut under_stride = [0xBBu8; 16];
        raster.draw(
            Frame::empty(),
            BgraTarget {
                screen: Rect::new(0, 0, 4, 1),
                stride: 8,
                bytes: &mut under_stride,
            },
        );
        assert_eq!(under_stride, [0xBB; 16]);

        // Undersized byte slice fails closed.
        let mut short_buf = [0xCCu8; 12];
        raster.draw(
            Frame::empty(),
            BgraTarget {
                screen: Rect::new(0, 0, 2, 2),
                stride: 8,
                bytes: &mut short_buf,
            },
        );
        assert_eq!(short_buf, [0xCC; 12]);
    }

    #[test]
    fn clamped_drift_paints_zero_alpha_inside_foreground_rects() {
        let mut raster = SoftwareRasterizer::new();
        let screen = Rect::new(0, 0, 120, 80);
        let stride = 120 * 4;
        let mut bytes = vec![0u8; 80 * stride];

        // Clamped rear drifts along y=60 for foreground rects ending at y=59 (max_h=1) and y=50 (max_h=10).
        let mut contour = vec![1u8; 40];
        contour.extend(std::iter::repeat_n(10u8, 40));
        let drifts = [
            DriftSegment {
                owner: WindowId(1),
                x0: 40,
                y: 60,
                contour_start: 0,
                contour_len: 40,
            },
            DriftSegment {
                owner: WindowId(1),
                x0: 80,
                y: 60,
                contour_start: 40,
                contour_len: 40,
            },
        ];

        raster.draw(
            Frame {
                drifts: &drifts,
                drift_contour: &contour,
                ..Frame::empty()
            },
            BgraTarget {
                screen,
                stride,
                bytes: &mut bytes,
            },
        );

        assert_premul_invariant(&bytes);

        // Foreground [0, 40) x [0, 60) has zero alpha.
        for y in 0..60 {
            for x in 0..40 {
                assert_eq!(bytes[y * stride + x * 4 + 3], 0);
            }
        }
        // Foreground [40, 80) x [0, 59) has zero alpha; row 59 has drift alpha.
        for y in 0..59 {
            for x in 40..80 {
                assert_eq!(bytes[y * stride + x * 4 + 3], 0);
            }
        }
        assert!(bytes[59 * stride + 60 * 4 + 3] > 0);

        // Foreground [80, 120) x [0, 50) has zero alpha; row 50..60 has drift alpha.
        for y in 0..50 {
            for x in 80..120 {
                assert_eq!(bytes[y * stride + x * 4 + 3], 0);
            }
        }
        assert!(bytes[55 * stride + 100 * 4 + 3] > 0);
    }

    #[test]
    fn sloped_one_pixel_drift_segments_preserve_exact_peak_height() {
        let mut raster = SoftwareRasterizer::new();
        let screen = Rect::new(0, 0, 32, 32);
        let stride = 32 * 4;
        let mut bytes = vec![0u8; 32 * stride];

        // 1px-wide sloped mound 1..=7..=1 along y=20 (peak at x=16).
        let heights = [1u8, 2, 3, 4, 5, 6, 7, 6, 5, 4, 3, 2, 1];
        let drifts = [DriftSegment {
            owner: WindowId(1),
            x0: 10,
            y: 20,
            contour_start: 0,
            contour_len: heights.len() as u32,
        }];

        raster.draw(
            Frame {
                drifts: &drifts,
                drift_contour: &heights,
                ..Frame::empty()
            },
            BgraTarget {
                screen,
                stride,
                bytes: &mut bytes,
            },
        );

        assert_premul_invariant(&bytes);
        // Peak column x=16 must paint all 7 rows [13, 20) and zero at row 12 and row 20.
        assert_eq!(bytes[12 * stride + 16 * 4 + 3], 0);
        for y in 13..20 {
            assert!(
                bytes[y * stride + 16 * 4 + 3] > 0,
                "expected nonzero alpha at peak row {y}"
            );
        }
        assert_eq!(bytes[20 * stride + 16 * 4 + 3], 0);
    }

    #[test]
    fn bilinear_flake_renders_smooth_subpixel_falloff_without_premul_violation() {
        let mut step_mask = [0u8; super::SPRITE_SIZE * super::SPRITE_SIZE];
        for y in 0..super::SPRITE_SIZE {
            for x in (super::SPRITE_SIZE / 2)..super::SPRITE_SIZE {
                step_mask[y * super::SPRITE_SIZE + x] = 255;
            }
        }
        let mid = crate::sprites::sample_sprite_bilinear(&step_mask, 0.5, 0.5);
        assert!(
            (120..=136).contains(&mid),
            "expected bilinear midpoint ~128 across sharp step edge, got {mid}"
        );

        let mut raster = SoftwareRasterizer::new();
        let screen = Rect::new(0, 0, 96, 96);
        let stride = 96 * 4;
        let mut bytes = vec![0u8; 96 * stride];

        let flakes = [
            Flake::basic(20.35, 20.7, 4.2, 0, 240),
            Flake::basic(50.35, 50.7, 4.8, 1, 240),
            Flake::basic(75.35, 25.7, 3.6, 2, 240),
            Flake::basic(25.35, 75.7, 3.2, 3, 240),
        ];

        raster.draw(
            Frame {
                flakes: &flakes,
                ..Frame::empty()
            },
            BgraTarget {
                screen,
                stride,
                bytes: &mut bytes,
            },
        );

        assert_premul_invariant(&bytes);
        for flake in &flakes {
            let cx = flake.x.floor() as usize;
            let cy = flake.y.floor() as usize;
            assert!(bytes[cy * stride + cx * 4 + 3] > 0);
        }

        // Subpixel sensitivity through SoftwareRasterizer::draw() itself:
        // At 1:1 sprite scale (radius = 16.0), nearest-neighbor is invariant to a +0.25 px shift,
        // whereas bilinear interpolation shifts the alpha x-centroid smoothly.
        let sub_screen = Rect::new(0, 0, 64, 64);
        let sub_stride = 64 * 4;
        let mut buf_a = vec![0u8; 64 * sub_stride];
        let mut buf_b = vec![0u8; 64 * sub_stride];
        raster.draw(
            Frame {
                flakes: &[Flake::basic(32.0, 32.0, 16.0, 1, 255)],
                ..Frame::empty()
            },
            BgraTarget {
                screen: sub_screen,
                stride: sub_stride,
                bytes: &mut buf_a,
            },
        );
        raster.draw(
            Frame {
                flakes: &[Flake::basic(32.25, 32.0, 16.0, 1, 255)],
                ..Frame::empty()
            },
            BgraTarget {
                screen: sub_screen,
                stride: sub_stride,
                bytes: &mut buf_b,
            },
        );
        assert_premul_invariant(&buf_a);
        assert_premul_invariant(&buf_b);
        assert_ne!(buf_a, buf_b);

        let alpha_x_centroid = |buf: &[u8]| -> f64 {
            let mut sum_w = 0.0f64;
            let mut sum_xw = 0.0f64;
            for y in 0..64 {
                for x in 0..64 {
                    let a = f64::from(buf[y * sub_stride + x * 4 + 3]);
                    sum_w += a;
                    sum_xw += (x as f64 + 0.5) * a;
                }
            }
            sum_xw / sum_w
        };
        let ca = alpha_x_centroid(&buf_a);
        let cb = alpha_x_centroid(&buf_b);
        assert!(
            cb > ca + 0.1 && cb < ca + 0.4,
            "expected +0.25px centroid shift via draw(), got ca={ca}, cb={cb}"
        );
    }

    #[test]
    fn extreme_signed_and_non_finite_primitives_do_not_overflow_or_panic() {
        let mut raster = SoftwareRasterizer::new();
        let screen = Rect::new(-1000, -1000, -968, -968);
        let stride = 32 * 4;
        let mut bytes = vec![0u8; 32 * stride];

        let contour = [18u8; 10];
        let drifts = [
            DriftSegment {
                owner: WindowId(1),
                x0: i32::MIN,
                y: i32::MIN,
                contour_start: 0,
                contour_len: u32::MAX,
            },
            DriftSegment {
                owner: WindowId(2),
                x0: i32::MAX - 10,
                y: i32::MAX,
                contour_start: 0,
                contour_len: 10,
            },
        ];
        let flakes = [
            Flake::basic(f32::NAN, 0.0, 4.0, 0, 255),
            Flake::basic(f32::INFINITY, f32::NEG_INFINITY, 4.0, 1, 255),
            Flake::basic(-984.0, -984.0, f32::INFINITY, 2, 255),
        ];

        raster.draw(
            Frame {
                flakes: &flakes,
                drifts: &drifts,
                drift_contour: &contour,
                ..Frame::empty()
            },
            BgraTarget {
                screen,
                stride,
                bytes: &mut bytes,
            },
        );
        assert!(bytes.iter().all(|&b| b == 0));
    }

    #[test]
    fn large_finite_flake_radius_renders_visible_pixels() {
        let mut raster = SoftwareRasterizer::new();
        let screen = Rect::new(0, 0, 64, 64);
        let stride = 64 * 4;
        let mut bytes = vec![0u8; 64 * stride];

        // Flake centered outside [0, 64) at x=180 with radius=256 only overlaps [0, 64)
        // when the 256px radius is preserved rather than clamped to 128px.
        let flake = Flake::basic(180.0, 32.0, 256.0, 0, 255);
        raster.draw(
            Frame {
                flakes: &[flake],
                ..Frame::empty()
            },
            BgraTarget {
                screen,
                stride,
                bytes: &mut bytes,
            },
        );

        assert_premul_invariant(&bytes);
        assert!(
            bytes.as_chunks::<4>().0.iter().any(|px| px[3] > 0),
            "expected radius-256 flake overlapping target edge to render non-zero alpha"
        );
    }

    #[test]
    fn composite_frame_renders_all_layers_without_premul_violation() {
        use wf_core::{
            CascadeClump, DepthLayer, Facing, FallingShard, Icicle, SnowmanPose, SnowmanState,
            SnowplowPose, SnowplowState,
        };

        let mut raster = SoftwareRasterizer::new();
        let screen = Rect::new(0, 0, 320, 240);
        let stride = 320 * 4;
        let mut bytes = vec![0u8; 240 * stride];

        let contour = [10u8; 80];
        let drifts = [DriftSegment {
            owner: WindowId(1),
            x0: 40,
            y: 60,
            contour_start: 0,
            contour_len: 80,
        }];
        let icicles = [Icicle {
            owner: WindowId(1),
            x: 60.0,
            root_y: 120,
            length: 24.0,
            root_width: 6.0,
            alpha: 220,
            glint_phase_rad: 0.4,
        }];
        let shards = [FallingShard {
            x: 100.0,
            y: 150.0,
            length: 10.0,
            width: 3.0,
            angle_rad: 0.3,
            alpha: 210,
        }];
        let clumps = [CascadeClump {
            x: 150.0,
            y: 100.0,
            radius: 7.0,
            angle_rad: 0.5,
            stretch: 1.2,
            alpha: 230,
            sprite: 2,
        }];
        let snowplows = [SnowplowState {
            x: 200.0,
            baseline_y: 220.0,
            facing: Facing::Right,
            pose: SnowplowPose::Plowing,
            tread_phase: 0.5,
            beacon_phase: 1.0,
            clip_x0: i32::MIN,
            clip_x1: i32::MAX,
            ui_scale: 0.0,
        }];
        let snowmen = [SnowmanState {
            x: 270.0,
            baseline_y: 220.0,
            facing: Facing::Left,
            pose: SnowmanPose::Idle,
            visible_tiers: 3,
            tier_radii: [10.0, 7.5, 5.2],
            melt: 0.0,
            sway_phase: 0.2,
            scarf_color: 0,
            hat_style: 1,
            ui_scale: 0.0,
            ..SnowmanState::default()
        }];
        let flakes = [
            Flake {
                x: 20.0,
                y: 20.0,
                radius: 3.0,
                sprite: 0,
                alpha: 180,
                depth: DepthLayer::Far,
                rotation_rad: 0.4,
                flutter_phase_rad: 0.0,
            },
            Flake {
                x: 250.0,
                y: 40.0,
                radius: 6.0,
                sprite: 4,
                alpha: 245,
                depth: DepthLayer::Near,
                rotation_rad: 0.8,
                flutter_phase_rad: 0.2,
            },
        ];

        raster.draw(
            Frame {
                flakes: &flakes,
                drifts: &drifts,
                drift_contour: &contour,
                clumps: &clumps,
                icicles: &icicles,
                shards: &shards,
                snowplows: &snowplows,
                snowmen: &snowmen,
                ..Frame::empty()
            },
            BgraTarget {
                screen,
                stride,
                bytes: &mut bytes,
            },
        );

        assert_premul_invariant(&bytes);
        // Drift, icicle, clump, snowplow, and snowman regions all have non-zero pixels.
        assert!(bytes[55 * stride + 80 * 4 + 3] > 0);
        assert!(bytes[126 * stride + 60 * 4 + 3] > 0);
        assert!(bytes[100 * stride + 150 * 4 + 3] > 0);
        assert!(bytes[212 * stride + 200 * 4 + 3] > 0);
        assert!(bytes[210 * stride + 270 * 4 + 3] > 0);
    }

    #[test]
    fn draw_dirty_matches_full_draw_bit_for_bit_across_updates_and_idle() {
        use super::DirtyTracker;
        use wf_core::{
            CascadeClump, DepthLayer, Facing, FallingShard, Icicle, SnowmanPose, SnowmanState,
            SnowplowPose, SnowplowState,
        };

        let mut raster = SoftwareRasterizer::new();
        let mut dirty = DirtyTracker::default();

        let screen = Rect::new(-160, -120, 0, 0); // 160x120
        let width = screen.width() as usize;
        let height = screen.height() as usize;
        let stride = width * 4 + 16; // explicit row padding
        let mut dirty_bytes = vec![0x77u8; height * stride];
        let mut full_bytes = vec![0x77u8; height * stride];

        let contour_a = [12u8; 44];
        let drifts_a = [DriftSegment {
            owner: WindowId(1),
            x0: -140,
            y: -70,
            contour_start: 0,
            contour_len: 44,
        }];
        let icicles_a = [Icicle {
            owner: WindowId(1),
            x: -120.0,
            root_y: -60,
            length: 20.0,
            root_width: 5.5,
            alpha: 215,
            glint_phase_rad: 0.7,
        }];
        let shards_a = [FallingShard {
            x: -95.0,
            y: -50.0,
            length: 9.0,
            width: 3.0,
            angle_rad: 0.8,
            alpha: 220,
        }];
        let clumps_a = [CascadeClump {
            x: -70.0,
            y: -85.0,
            radius: 6.0,
            angle_rad: 0.9,
            stretch: 1.8,
            alpha: 225,
            sprite: 3,
        }];
        let plows_a = [SnowplowState {
            x: -110.0,
            baseline_y: -14.0,
            facing: Facing::Right,
            pose: SnowplowPose::Plowing,
            tread_phase: 0.3,
            beacon_phase: 1.1,
            clip_x0: i32::MIN,
            clip_x1: i32::MAX,
            ui_scale: 0.0,
        }];
        let snowmen_a = [SnowmanState {
            x: -40.0,
            baseline_y: -14.0,
            facing: Facing::Left,
            pose: SnowmanPose::Idle,
            visible_tiers: 3,
            tier_radii: [9.0, 6.5, 4.5],
            melt: 0.0,
            sway_phase: 0.5,
            scarf_color: 2,
            hat_style: 1,
            ui_scale: 0.0,
            ..SnowmanState::default()
        }];
        let flakes_a = [Flake {
            x: -25.0,
            y: -95.0,
            radius: 4.5,
            sprite: 1,
            alpha: 210,
            depth: DepthLayer::Near,
            rotation_rad: 0.6,
            flutter_phase_rad: 0.1,
        }];
        let frame_a = Frame {
            flakes: &flakes_a,
            drifts: &drifts_a,
            drift_contour: &contour_a,
            clumps: &clumps_a,
            icicles: &icicles_a,
            shards: &shards_a,
            snowplows: &plows_a,
            snowmen: &snowmen_a,
            ..Frame::empty()
        };

        // Frame 1: populated initial draw -> full screen dirty rect.
        let r1 = raster.draw_dirty(
            frame_a,
            BgraTarget {
                screen,
                stride,
                bytes: &mut dirty_bytes,
            },
            &mut dirty,
        );
        raster.draw(
            frame_a,
            BgraTarget {
                screen,
                stride,
                bytes: &mut full_bytes,
            },
        );
        assert_eq!(r1, Some(screen));
        assert_eq!(dirty_bytes, full_bytes);

        // Frame 2: moved primitives (including snowplow facing Left and snowman hat_style 0).
        let contour_b = [8u8; 36];
        let drifts_b = [DriftSegment {
            owner: WindowId(2),
            x0: -60,
            y: -55,
            contour_start: 0,
            contour_len: 36,
        }];
        let icicles_b = [Icicle {
            owner: WindowId(2),
            x: -35.0,
            root_y: -95,
            length: 16.0,
            root_width: 4.5,
            alpha: 200,
            glint_phase_rad: 1.9,
        }];
        let shards_b = [FallingShard {
            x: -145.0,
            y: -25.0,
            length: 7.0,
            width: 2.5,
            angle_rad: -0.6,
            alpha: 195,
        }];
        let clumps_b = [CascadeClump {
            x: -130.0,
            y: -45.0,
            radius: 5.0,
            angle_rad: -0.4,
            stretch: 1.4,
            alpha: 210,
            sprite: 5,
        }];
        let plows_b = [SnowplowState {
            x: -45.0,
            baseline_y: -14.0,
            facing: Facing::Left,
            pose: SnowplowPose::Entering,
            tread_phase: 1.4,
            beacon_phase: 2.3,
            clip_x0: i32::MIN,
            clip_x1: i32::MAX,
            ui_scale: 0.0,
        }];
        let snowmen_b = [SnowmanState {
            x: -100.0,
            baseline_y: -14.0,
            facing: Facing::Right,
            pose: SnowmanPose::Melting,
            visible_tiers: 3,
            tier_radii: [8.0, 6.0, 4.2],
            melt: 0.2,
            sway_phase: 1.1,
            scarf_color: 4,
            hat_style: 0,
            ui_scale: 0.0,
            ..SnowmanState::default()
        }];
        let flakes_b = [Flake::basic(-15.0, -30.0, 3.5, 2, 230)];
        let frame_b = Frame {
            flakes: &flakes_b,
            drifts: &drifts_b,
            drift_contour: &contour_b,
            clumps: &clumps_b,
            icicles: &icicles_b,
            shards: &shards_b,
            snowplows: &plows_b,
            snowmen: &snowmen_b,
            ..Frame::empty()
        };

        let r2 = raster.draw_dirty(
            frame_b,
            BgraTarget {
                screen,
                stride,
                bytes: &mut dirty_bytes,
            },
            &mut dirty,
        );
        raster.draw(
            frame_b,
            BgraTarget {
                screen,
                stride,
                bytes: &mut full_bytes,
            },
        );
        assert!(r2.is_some());
        assert_eq!(dirty_bytes, full_bytes);

        // Frame 3: empty frame clears previous dirty bounds.
        let r3 = raster.draw_dirty(
            Frame::empty(),
            BgraTarget {
                screen,
                stride,
                bytes: &mut dirty_bytes,
            },
            &mut dirty,
        );
        raster.draw(
            Frame::empty(),
            BgraTarget {
                screen,
                stride,
                bytes: &mut full_bytes,
            },
        );
        assert!(r3.is_some());
        assert_eq!(dirty_bytes, full_bytes);

        // Frame 4: idle second empty frame returns None and skips writes.
        let r4 = raster.draw_dirty(
            Frame::empty(),
            BgraTarget {
                screen,
                stride,
                bytes: &mut dirty_bytes,
            },
            &mut dirty,
        );
        assert_eq!(r4, None);
        assert_eq!(dirty_bytes, full_bytes);

        // Verify independently that an idle second empty draw does not touch buffer bytes.
        let mut idle_bytes = dirty_bytes.clone();
        idle_bytes[0] = 0x5A;
        let r4_skip = raster.draw_dirty(
            Frame::empty(),
            BgraTarget {
                screen,
                stride,
                bytes: &mut idle_bytes,
            },
            &mut dirty,
        );
        assert_eq!(r4_skip, None);
        assert_eq!(idle_bytes[0], 0x5A);

        // Frame 5: repopulated frame on the same screen.
        let r5 = raster.draw_dirty(
            frame_a,
            BgraTarget {
                screen,
                stride,
                bytes: &mut dirty_bytes,
            },
            &mut dirty,
        );
        raster.draw(
            frame_a,
            BgraTarget {
                screen,
                stride,
                bytes: &mut full_bytes,
            },
        );
        assert!(r5.is_some());
        assert_eq!(dirty_bytes, full_bytes);

        // Verify padding bytes stayed 0x77 across all frames.
        for y in 0..height {
            let pad_start = y * stride + width * 4;
            assert!(
                dirty_bytes[pad_start..pad_start + 16]
                    .iter()
                    .all(|&b| b == 0x77)
            );
        }

        // Frame 6: resized target.screen triggers full clear and matches full draw.
        let resized_screen = Rect::new(-160, -120, 32, 20); // 192x140
        let resized_w = resized_screen.width() as usize;
        let resized_h = resized_screen.height() as usize;
        let resized_stride = resized_w * 4 + 16;
        let mut resized_dirty = vec![0x77u8; resized_h * resized_stride];
        let mut resized_full = vec![0x77u8; resized_h * resized_stride];

        let r6 = raster.draw_dirty(
            frame_b,
            BgraTarget {
                screen: resized_screen,
                stride: resized_stride,
                bytes: &mut resized_dirty,
            },
            &mut dirty,
        );
        raster.draw(
            frame_b,
            BgraTarget {
                screen: resized_screen,
                stride: resized_stride,
                bytes: &mut resized_full,
            },
        );
        assert_eq!(r6, Some(resized_screen));
        assert_eq!(resized_dirty, resized_full);

        // Verify invalidate() forces full-screen clear on next draw_dirty.
        dirty.invalidate();
        let r7 = raster.draw_dirty(
            Frame::empty(),
            BgraTarget {
                screen: resized_screen,
                stride: resized_stride,
                bytes: &mut resized_dirty,
            },
            &mut dirty,
        );
        assert_eq!(r7, Some(resized_screen));

        // Verify invalid target returns None without mutating buffer or dirty tracker.
        let prev_dirty = dirty.clone();
        let mut tiny = [0xAAu8; 4];
        let invalid_res = raster.draw_dirty(
            frame_a,
            BgraTarget {
                screen: Rect::new(0, 0, 1, 2),
                stride: usize::MAX / 2 + 1,
                bytes: &mut tiny,
            },
            &mut dirty,
        );
        assert_eq!(invalid_res, None);
        assert_eq!(tiny, [0xAA; 4]);
        assert_eq!(dirty, prev_dirty);
    }

    #[test]
    fn draw_tracked_skips_consecutive_empty_frames_until_invalidated_or_populated() {
        let mut raster = SoftwareRasterizer::new();
        let screen = Rect::new(0, 0, 32, 32);
        let stride = 32 * 4;
        let mut bytes = vec![0xFFu8; 32 * stride];
        let mut dirty = wf_core::DirtyRegionState::default();

        assert!(raster.draw_tracked(
            Frame::empty(),
            BgraTarget {
                screen,
                stride,
                bytes: &mut bytes,
            },
            &mut dirty,
        ));
        assert!(bytes.iter().all(|&b| b == 0));

        assert!(!raster.draw_tracked(
            Frame::empty(),
            BgraTarget {
                screen,
                stride,
                bytes: &mut bytes,
            },
            &mut dirty,
        ));

        dirty.invalidate();
        assert!(raster.draw_tracked(
            Frame::empty(),
            BgraTarget {
                screen,
                stride,
                bytes: &mut bytes,
            },
            &mut dirty,
        ));

        assert!(!raster.draw_tracked(
            Frame::empty(),
            BgraTarget {
                screen,
                stride,
                bytes: &mut bytes,
            },
            &mut dirty,
        ));

        let flakes = [Flake::basic(16.0, 16.0, 3.0, 0, 255)];
        assert!(raster.draw_tracked(
            Frame {
                flakes: &flakes,
                ..Frame::empty()
            },
            BgraTarget {
                screen,
                stride,
                bytes: &mut bytes,
            },
            &mut dirty,
        ));
        assert!(bytes[16 * stride + 16 * 4 + 3] > 0);
    }

    #[test]
    fn all_winter_themes_render_valid_premul_frames_and_distinct_output() {
        use wf_core::{
            CascadeClump, DepthLayer, Facing, FallingShard, Icicle, SnowmanPose, SnowmanState,
            SnowplowPose, SnowplowState, WinterTheme,
        };

        let mut raster = SoftwareRasterizer::new();
        let screen = Rect::new(0, 0, 256, 192);
        let stride = 256 * 4;

        let contour = [11u8; 64];
        let drifts = [DriftSegment {
            owner: WindowId(1),
            x0: 40,
            y: 80,
            contour_start: 0,
            contour_len: 64,
        }];
        let icicles = [Icicle {
            owner: WindowId(1),
            x: 80.0,
            root_y: 84,
            length: 24.0,
            root_width: 7.0,
            alpha: 230,
            glint_phase_rad: 1.1,
        }];
        let shards = [FallingShard {
            x: 120.0,
            y: 110.0,
            length: 10.0,
            width: 3.0,
            angle_rad: 0.4,
            alpha: 200,
        }];
        let clumps = [CascadeClump {
            x: 150.0,
            y: 95.0,
            radius: 6.0,
            angle_rad: 0.3,
            stretch: 1.3,
            alpha: 220,
            sprite: 2,
        }];
        let snowplows = [SnowplowState {
            x: 90.0,
            baseline_y: 180.0,
            facing: Facing::Right,
            pose: SnowplowPose::Plowing,
            tread_phase: 0.6,
            beacon_phase: 0.8,
            clip_x0: i32::MIN,
            clip_x1: i32::MAX,
            ui_scale: 0.0,
        }];
        let snowmen = [SnowmanState {
            x: 190.0,
            baseline_y: 180.0,
            facing: Facing::Left,
            pose: SnowmanPose::Idle,
            visible_tiers: 3,
            tier_radii: [9.0, 6.5, 4.5],
            melt: 0.0,
            sway_phase: 0.3,
            scarf_color: 1,
            hat_style: 1,
            ui_scale: 0.0,
            ..SnowmanState::default()
        }];
        let flakes = [
            Flake {
                x: 60.0,
                y: 45.0,
                radius: 5.0,
                sprite: 1,
                alpha: 240,
                depth: DepthLayer::Near,
                rotation_rad: 0.3,
                flutter_phase_rad: 0.0,
            },
            Flake {
                x: 140.0,
                y: 50.0,
                radius: 4.0,
                sprite: 3,
                alpha: 220,
                depth: wf_core::DepthLayer::Mid,
                rotation_rad: 0.7,
                flutter_phase_rad: 0.1,
            },
        ];

        let mut renders = Vec::with_capacity(WinterTheme::ALL.len());
        for theme in WinterTheme::ALL {
            let mut bytes = vec![0u8; 192 * stride];
            raster.draw(
                Frame {
                    flakes: &flakes,
                    drifts: &drifts,
                    drift_contour: &contour,
                    drift_overhangs: &[],
                    clumps: &clumps,
                    icicles: &icicles,
                    shards: &shards,
                    snowplows: &snowplows,
                    snowmen: &snowmen,
                    snowballs: &[],
                    theme,
                    frost_vignette: 0.5,
                    ui_scale: 1.5,
                    wind: 0.0,
                },
                BgraTarget {
                    screen,
                    stride,
                    bytes: &mut bytes,
                },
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
                    "themes {:?} and {:?} must render distinct frames",
                    WinterTheme::ALL[i],
                    WinterTheme::ALL[j]
                );
            }
        }
    }

    #[test]
    fn draw_dirty_matches_draw_bit_for_bit_with_frost_vignette_scaled_toys_and_themes() {
        use super::DirtyTracker;
        use wf_core::{
            DepthLayer, Facing, Icicle, SnowmanPose, SnowmanState, SnowplowPose, SnowplowState,
            WinterTheme,
        };

        let mut raster = SoftwareRasterizer::new();
        let mut dirty = DirtyTracker::default();
        let screen = Rect::new(-240, -180, 0, 0); // 240x180
        let width = screen.width() as usize;
        let height = screen.height() as usize;
        let stride = width * 4 + 12;
        let mut dirty_bytes = vec![0x6Au8; height * stride];
        let mut full_bytes = vec![0x6Au8; height * stride];

        let contour = [10u8; 50];
        let drifts = [DriftSegment {
            owner: WindowId(3),
            x0: -200,
            y: -110,
            contour_start: 0,
            contour_len: 50,
        }];
        let icicles = [Icicle {
            owner: WindowId(3),
            x: -170.0,
            root_y: -100,
            length: 18.0,
            root_width: 5.0,
            alpha: 225,
            glint_phase_rad: 0.9,
        }];
        let snowplows = [SnowplowState {
            x: -140.0,
            baseline_y: -16.0,
            facing: Facing::Right,
            pose: SnowplowPose::Plowing,
            tread_phase: 0.5,
            beacon_phase: 1.2,
            clip_x0: i32::MIN,
            clip_x1: i32::MAX,
            ui_scale: 0.0,
        }];
        let snowmen = [SnowmanState {
            x: -70.0,
            baseline_y: -16.0,
            facing: Facing::Left,
            pose: SnowmanPose::Idle,
            visible_tiers: 3,
            tier_radii: [9.0, 6.5, 4.5],
            melt: 0.0,
            sway_phase: 0.4,
            scarf_color: 2,
            hat_style: 0,
            ui_scale: 0.0,
            ..SnowmanState::default()
        }];
        let flakes = [Flake {
            x: -110.0,
            y: -140.0,
            radius: 4.5,
            sprite: 1,
            alpha: 235,
            depth: DepthLayer::Near,
            rotation_rad: 0.5,
            flutter_phase_rad: 0.0,
        }];

        for (idx, &theme) in WinterTheme::ALL.iter().enumerate() {
            let ui_scale = if idx.is_multiple_of(2) { 1.5 } else { 1.75 };
            let frame = Frame {
                flakes: &flakes,
                drifts: &drifts,
                drift_contour: &contour,
                icicles: &icicles,
                snowplows: &snowplows,
                snowmen: &snowmen,
                theme,
                frost_vignette: 0.4,
                ui_scale,
                ..Frame::empty()
            };

            let changed = raster.draw_dirty(
                frame,
                BgraTarget {
                    screen,
                    stride,
                    bytes: &mut dirty_bytes,
                },
                &mut dirty,
            );
            raster.draw(
                frame,
                BgraTarget {
                    screen,
                    stride,
                    bytes: &mut full_bytes,
                },
            );
            assert!(changed.is_some());
            assert_eq!(
                dirty_bytes, full_bytes,
                "draw_dirty mismatch for theme={theme:?}, ui_scale={ui_scale}"
            );
        }

        // Transition back to empty frame (no corner frost) clears everything bit-for-bit.
        let cleared = raster.draw_dirty(
            Frame::empty(),
            BgraTarget {
                screen,
                stride,
                bytes: &mut dirty_bytes,
            },
            &mut dirty,
        );
        raster.draw(
            Frame::empty(),
            BgraTarget {
                screen,
                stride,
                bytes: &mut full_bytes,
            },
        );
        assert!(cleared.is_some());
        assert_eq!(dirty_bytes, full_bytes);

        // Padding stays untouched.
        for y in 0..height {
            let pad_start = y * stride + width * 4;
            assert!(
                dirty_bytes[pad_start..pad_start + 12]
                    .iter()
                    .all(|&b| b == 0x6A)
            );
        }
    }

    #[test]
    fn draw_dirty_with_corner_frost_and_small_flake_keeps_last_bounds_compact_and_desert_untouched()
    {
        use super::DirtyTracker;

        let mut raster = SoftwareRasterizer::new();
        let mut dirty = DirtyTracker::default();
        let screen = Rect::new(0, 0, 640, 360);
        let width = screen.width() as usize;
        let height = screen.height() as usize;
        let stride = width * 4;

        let mut dirty_bytes = vec![0u8; height * stride];
        let mut full_bytes = vec![0u8; height * stride];

        let flake_a = [Flake::basic(320.0, 180.0, 4.0, 1, 230)];
        let frame_a = Frame {
            flakes: &flake_a,
            frost_vignette: 0.30,
            ui_scale: 1.0,
            ..Frame::empty()
        };

        let _ = raster.draw_dirty(
            frame_a,
            BgraTarget {
                screen,
                stride,
                bytes: &mut dirty_bytes,
            },
            &mut dirty,
        );
        raster.draw(
            frame_a,
            BgraTarget {
                screen,
                stride,
                bytes: &mut full_bytes,
            },
        );
        assert_eq!(dirty_bytes, full_bytes);

        let bounds_a = dirty.last_bounds.expect("flake must set dynamic bounds");
        assert!(
            bounds_a.width() <= 16 && bounds_a.height() <= 16,
            "expected compact last_bounds for single small flake, got {bounds_a:?}"
        );
        assert!(dirty.last_frost_rects.iter().all(|r| !r.is_empty()));

        // Seed a sentinel pixel in the quiet desert well outside last_bounds and last_frost_rects.
        // Frame 2 moves the flake slightly without clearing the desert sentinel.
        let desert_x = 220usize;
        let desert_y = 180usize;
        assert!(!bounds_a.contains(desert_x as i32, desert_y as i32));
        assert!(
            !dirty
                .last_frost_rects
                .iter()
                .any(|r| r.contains(desert_x as i32, desert_y as i32))
        );
        let desert_off = desert_y * stride + desert_x * 4;
        let mut probe_bytes = dirty_bytes.clone();
        probe_bytes[desert_off..desert_off + 4].copy_from_slice(&[11, 22, 33, 44]);

        let flake_b = [Flake::basic(326.0, 184.0, 4.0, 1, 230)];
        let frame_b = Frame {
            flakes: &flake_b,
            frost_vignette: 0.30,
            ui_scale: 1.0,
            ..Frame::empty()
        };

        let mut dirty_probe = dirty.clone();
        let _ = raster.draw_dirty(
            frame_b,
            BgraTarget {
                screen,
                stride,
                bytes: &mut probe_bytes,
            },
            &mut dirty_probe,
        );
        assert_eq!(
            &probe_bytes[desert_off..desert_off + 4],
            &[11, 22, 33, 44],
            "draw_dirty must not clear or overwrite center desert pixels outside last_bounds + last_frost_rects"
        );

        let _ = raster.draw_dirty(
            frame_b,
            BgraTarget {
                screen,
                stride,
                bytes: &mut dirty_bytes,
            },
            &mut dirty,
        );
        raster.draw(
            frame_b,
            BgraTarget {
                screen,
                stride,
                bytes: &mut full_bytes,
            },
        );
        assert_eq!(dirty_bytes, full_bytes);
        let bounds_b = dirty.last_bounds.expect("flake must set dynamic bounds");
        assert!(bounds_b.width() <= 16 && bounds_b.height() <= 16);
    }

    #[test]
    fn visible_flakes_render_subtle_cool_micro_shadow_while_preserving_premul() {
        use wf_core::DepthLayer;

        let mut raster = SoftwareRasterizer::new();
        let screen = Rect::new(0, 0, 32, 32);
        let stride = 32 * 4;
        let mut far_bytes = vec![0u8; 32 * stride];
        let mut micro_bytes = vec![0u8; 32 * stride];

        // Use sprite 0 (soft orb) at integer center (16, 16) with radius 2.5 -> bounds [13.5, 18.5).
        // Shadow shifts (+1, +1) into row/col 18/19 outside orb span; sub-1.2 radius omits shadow.
        let far_flake = Flake {
            x: 16.0,
            y: 16.0,
            radius: 2.5,
            sprite: 0,
            alpha: 255,
            depth: DepthLayer::Far,
            rotation_rad: 0.0,
            flutter_phase_rad: 0.0,
        };
        let sub_threshold_flake = Flake {
            radius: 0.9,
            ..far_flake
        };

        raster.draw(
            Frame {
                flakes: &[far_flake],
                ..Frame::empty()
            },
            BgraTarget {
                screen,
                stride,
                bytes: &mut far_bytes,
            },
        );
        raster.draw(
            Frame {
                flakes: &[sub_threshold_flake],
                ..Frame::empty()
            },
            BgraTarget {
                screen,
                stride,
                bytes: &mut micro_bytes,
            },
        );

        assert_premul_invariant(&far_bytes);
        assert_premul_invariant(&micro_bytes);

        // Pixel (17, 18) is outside the [13.5, 18.5) orb vertical span, touched only by (+1,+1) shadow from (16, 17).
        let shadow_off = 18 * stride + 17 * 4;
        let far_px = &far_bytes[shadow_off..shadow_off + 4];
        let micro_px = &micro_bytes[shadow_off..shadow_off + 4];
        assert!(far_px[3] > 0 && far_px[0] >= far_px[2]);
        assert_eq!(micro_px[3], 0);
    }

    #[test]
    fn far_flakes_render_behind_drifts_while_near_flakes_render_in_front() {
        use wf_core::{DepthLayer, WinterTheme};

        let mut raster = SoftwareRasterizer::new();
        let screen = Rect::new(0, 0, 64, 48);
        let stride = 64 * 4;
        let heights = [14u8; 40];
        let drifts = [DriftSegment {
            owner: WindowId(33),
            x0: 10,
            y: 34,
            contour_start: 0,
            contour_len: heights.len() as u32,
        }];

        let mut drift_only = vec![0u8; 48 * stride];
        let mut with_far = vec![0u8; 48 * stride];
        let mut with_near = vec![0u8; 48 * stride];

        let base_frame = Frame {
            drifts: &drifts,
            drift_contour: &heights,
            theme: WinterTheme::HolidaySparkle,
            ..Frame::empty()
        };
        raster.draw(
            base_frame,
            BgraTarget {
                screen,
                stride,
                bytes: &mut drift_only,
            },
        );

        let far_flake = [Flake {
            x: 30.0,
            y: 26.0,
            radius: 4.0,
            sprite: 1,
            alpha: 240,
            depth: DepthLayer::Far,
            rotation_rad: 0.0,
            flutter_phase_rad: 0.0,
        }];
        raster.draw(
            Frame {
                flakes: &far_flake,
                ..base_frame
            },
            BgraTarget {
                screen,
                stride,
                bytes: &mut with_far,
            },
        );

        let near_flake = [Flake {
            depth: DepthLayer::Near,
            ..far_flake[0]
        }];
        raster.draw(
            Frame {
                flakes: &near_flake,
                ..base_frame
            },
            BgraTarget {
                screen,
                stride,
                bytes: &mut with_near,
            },
        );

        assert_premul_invariant(&with_far);
        assert_premul_invariant(&with_near);

        let l1_diff = |a: &[u8], b: &[u8]| -> u64 {
            a.iter()
                .zip(b.iter())
                .map(|(&x, &y)| u64::from(x.abs_diff(y)))
                .sum()
        };
        let far_delta = l1_diff(&with_far, &drift_only);
        let near_delta = l1_diff(&with_near, &drift_only);
        assert!(
            near_delta > far_delta * 4,
            "expected Near flake over drift to stand out far more than Far flake occluded behind drift (near={near_delta}, far={far_delta})"
        );
    }

    #[test]
    fn mid_crystal_flutter_phase_modulates_shimmer_cleanly() {
        let mut raster = SoftwareRasterizer::new();
        let screen = Rect::new(0, 0, 24, 24);
        let stride = 24 * 4;
        let mut bright_bytes = vec![0u8; 24 * stride];
        let mut dim_bytes = vec![0u8; 24 * stride];

        let bright_flake = Flake {
            x: 12.0,
            y: 12.0,
            radius: 4.0,
            sprite: 1,
            alpha: 220,
            depth: wf_core::DepthLayer::Mid,
            rotation_rad: 0.0,
            flutter_phase_rad: 0.0,
        };
        let dim_flake = Flake {
            flutter_phase_rad: std::f32::consts::PI,
            ..bright_flake
        };

        raster.draw(
            Frame {
                flakes: &[bright_flake],
                ..Frame::empty()
            },
            BgraTarget {
                screen,
                stride,
                bytes: &mut bright_bytes,
            },
        );
        raster.draw(
            Frame {
                flakes: &[dim_flake],
                ..Frame::empty()
            },
            BgraTarget {
                screen,
                stride,
                bytes: &mut dim_bytes,
            },
        );

        assert_premul_invariant(&bright_bytes);
        assert_premul_invariant(&dim_bytes);

        let alpha_sum = |buf: &[u8]| -> u64 {
            buf.as_chunks::<4>()
                .0
                .iter()
                .map(|px| u64::from(px[3]))
                .sum()
        };
        assert!(alpha_sum(&bright_bytes) > alpha_sum(&dim_bytes));
    }

    #[test]
    fn ambient_flakes_remain_legible_when_composited_over_pure_white() {
        let screen = Rect::new(0, 0, 32, 32);
        let stride = 32 * 4;
        let mut bytes = vec![0u8; 32 * stride];
        let mut raster = SoftwareRasterizer::new();

        let flake = Flake {
            x: 16.0,
            y: 16.0,
            radius: 4.0,
            alpha: 220,
            depth: wf_core::DepthLayer::Mid,
            sprite: 1,
            rotation_rad: 0.0,
            flutter_phase_rad: 0.0,
        };
        raster.draw(
            Frame {
                flakes: &[flake],
                ..Frame::empty()
            },
            BgraTarget {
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
                let a = px[3];
                let bg = (255u16 * u16::from(255u8.saturating_sub(a)) + 127) / 255;
                r_pre.saturating_add(bg).min(255) as u8
            })
            .min()
            .unwrap_or(255);
        assert!(
            min_r_over_white < 225,
            "expected readable winter-slate shadow edge over pure #FFFFFF, got min_r={min_r_over_white}"
        );
    }

    #[test]
    fn ethereal_hero_dendrite_remains_legible_on_pure_white_and_luminous_on_dark() {
        use super::DirtyTracker;
        use wf_core::DepthLayer;

        let screen = Rect::new(0, 0, 64, 64);
        let stride = 64 * 4;
        let mut bytes = vec![0u8; 64 * stride];
        let mut dirty_bytes = vec![0u8; 64 * stride];
        let mut raster = SoftwareRasterizer::new();
        let mut dirty = DirtyTracker::default();

        let flake = Flake {
            x: 32.0,
            y: 32.0,
            radius: 22.0,
            alpha: 135,
            depth: DepthLayer::Mid,
            sprite: 4,
            rotation_rad: 0.35,
            flutter_phase_rad: 0.0,
        };
        let frame = Frame {
            flakes: &[flake],
            ..Frame::empty()
        };
        raster.draw(
            frame,
            BgraTarget {
                screen,
                stride,
                bytes: &mut bytes,
            },
        );
        let _ = raster.draw_dirty(
            frame,
            BgraTarget {
                screen,
                stride,
                bytes: &mut dirty_bytes,
            },
            &mut dirty,
        );
        assert_premul_invariant(&bytes);
        assert_eq!(dirty_bytes, bytes);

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
            min_r_over_white <= 232,
            "expected ethereal hero dendrite contrast over pure #FFFFFF, got min_r={min_r_over_white}"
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
            max_r_over_dark >= 120,
            "expected ethereal hero dendrite bright arms over dark #181C24, got max_r={max_r_over_dark}"
        );
    }

    #[test]
    fn all_sprites_and_small_far_flakes_have_light_mode_perimeter_contrast_and_bright_dark_cores() {
        use wf_core::DepthLayer;

        let screen = Rect::new(0, 0, 32, 32);
        let stride = 32 * 4;
        let mut bytes = vec![0u8; 32 * stride];
        let mut raster = SoftwareRasterizer::new();

        let min_r_over_bg = |buf: &[u8], bg_rgb: [u8; 3]| -> u8 {
            buf.as_chunks::<4>()
                .0
                .iter()
                .filter(|px| px[3] > 0)
                .map(|px| {
                    let r_pre = u16::from(px[2]);
                    let a = px[3];
                    let bg =
                        (u16::from(bg_rgb[0]) * u16::from(255u8.saturating_sub(a)) + 127) / 255;
                    r_pre.saturating_add(bg).min(255) as u8
                })
                .min()
                .unwrap_or(bg_rgb[0])
        };

        let max_luma_over_dark = |buf: &[u8]| -> u8 {
            buf.as_chunks::<4>()
                .0
                .iter()
                .filter(|px| px[3] > 0)
                .map(|px| {
                    let inv_a = 255.0 / f32::from(px[3]);
                    let b = (f32::from(px[0]) * inv_a).min(255.0);
                    let g = (f32::from(px[1]) * inv_a).min(255.0);
                    let r = (f32::from(px[2]) * inv_a).min(255.0);
                    (0.2126 * r + 0.7152 * g + 0.0722 * b)
                        .round()
                        .clamp(0.0, 255.0) as u8
                })
                .max()
                .unwrap_or(0)
        };

        for sprite in 0u8..8 {
            for (label, depth, radius, alpha) in [
                ("near", DepthLayer::Near, 5.5f32, 200u8),
                ("mid", DepthLayer::Mid, 3.5f32, 220u8),
                ("far", DepthLayer::Far, 1.0f32, 140u8),
            ] {
                bytes.fill(0);
                let flake = Flake {
                    x: 16.0,
                    y: 16.0,
                    radius,
                    alpha,
                    depth,
                    sprite,
                    rotation_rad: 0.0,
                    flutter_phase_rad: 0.0,
                };
                raster.draw(
                    Frame {
                        flakes: &[flake],
                        ..Frame::empty()
                    },
                    BgraTarget {
                        screen,
                        stride,
                        bytes: &mut bytes,
                    },
                );
                assert_premul_invariant(&bytes);

                let min_r = min_r_over_bg(&bytes, [255, 255, 255]);
                assert!(
                    min_r <= 218,
                    "sprite {sprite} ({label}, r={radius}, a={alpha}) lacks perimeter contrast over #FFFFFF: min_r={min_r}"
                );

                if depth != DepthLayer::Far {
                    let peak_luma = max_luma_over_dark(&bytes);
                    assert!(
                        peak_luma >= 238,
                        "sprite {sprite} ({label}) core too dim over dark background: luma={peak_luma}"
                    );
                }
            }
        }

        // Verify >= 90% of seeded Mid flakes across sprites, subpixel positions, and rotations
        // produce adjacent-pixel luma contrast >= 12 over both #FFFFFF and #F3F3F3.
        for &(bg_name, bg_luma) in &[("#FFFFFF", 255u8), ("#F3F3F3", 243u8)] {
            let mut legible_count = 0usize;
            for seed in 0..20usize {
                bytes.fill(0);
                let sub = ((seed % 5) as f32) * 0.2;
                let flake = Flake {
                    x: 16.0 + sub,
                    y: 16.0 + sub * 0.7,
                    radius: 3.0 + ((seed % 3) as f32) * 0.5,
                    alpha: 215,
                    depth: DepthLayer::Mid,
                    sprite: (seed % 8) as u8,
                    rotation_rad: (seed as f32) * 0.43,
                    flutter_phase_rad: (seed as f32) * 0.3,
                };
                raster.draw(
                    Frame {
                        flakes: &[flake],
                        ..Frame::empty()
                    },
                    BgraTarget {
                        screen,
                        stride,
                        bytes: &mut bytes,
                    },
                );

                let luma_at = |x: usize, y: usize| -> i16 {
                    let px = &bytes[y * stride + x * 4..y * stride + x * 4 + 4];
                    let inv = u16::from(255u8.saturating_sub(px[3]));
                    let bg = (u16::from(bg_luma) * inv + 127) / 255;
                    let b = u16::from(px[0]).saturating_add(bg).min(255) as f32;
                    let g = u16::from(px[1]).saturating_add(bg).min(255) as f32;
                    let r = u16::from(px[2]).saturating_add(bg).min(255) as f32;
                    (0.2126 * r + 0.7152 * g + 0.0722 * b).round() as i16
                };

                let mut max_delta = 0i16;
                for y in 0..32usize {
                    for x in 0..32usize {
                        let here = luma_at(x, y);
                        if x + 1 < 32 {
                            max_delta = max_delta.max((here - luma_at(x + 1, y)).abs());
                        }
                        if y + 1 < 32 {
                            max_delta = max_delta.max((here - luma_at(x, y + 1)).abs());
                        }
                    }
                }
                if max_delta >= 12 {
                    legible_count += 1;
                }
            }
            assert!(
                legible_count >= 18,
                "expected >= 90% of seeded Mid flakes to have >= 12 adjacent luma delta on {bg_name}, got {legible_count}/20"
            );
        }
    }

    #[test]
    fn draw_dirty_retains_static_frost_and_matches_draw_when_flake_crosses_corner_frost() {
        use super::DirtyTracker;
        use wf_core::{DepthLayer, WinterTheme};

        let mut raster = SoftwareRasterizer::new();
        let mut dirty = DirtyTracker::default();
        let screen = Rect::new(0, 0, 320, 180);
        let stride = 320 * 4 + 8;
        let mut dirty_bytes = vec![0u8; 180 * stride];
        let mut full_bytes = vec![0u8; 180 * stride];

        // Step flake into top-left corner frost, across tile seams, and outside corner frost.
        let positions = [
            Some((18.0_f32, 18.0_f32)),
            Some((62.0_f32, 24.0_f32)),
            Some((140.0_f32, 90.0_f32)),
            None,
        ];
        for pos in positions {
            let flakes = pos
                .map(|(x, y)| {
                    vec![Flake {
                        x,
                        y,
                        radius: 4.5,
                        sprite: 2,
                        alpha: 230,
                        depth: DepthLayer::Near,
                        rotation_rad: 0.4,
                        flutter_phase_rad: 0.2,
                    }]
                })
                .unwrap_or_default();
            let frame = Frame {
                flakes: &flakes,
                frost_vignette: 0.65,
                ui_scale: 1.5,
                theme: WinterTheme::ClassicFrost,
                ..Frame::empty()
            };
            let dirty_rect = raster.draw_dirty(
                frame,
                BgraTarget {
                    screen,
                    stride,
                    bytes: &mut dirty_bytes,
                },
                &mut dirty,
            );
            assert!(dirty_rect.is_some());

            full_bytes.fill(0);
            raster.draw(
                frame,
                BgraTarget {
                    screen,
                    stride,
                    bytes: &mut full_bytes,
                },
            );
            assert_eq!(dirty_bytes, full_bytes);
        }

        // Subsequent static-frost-only frame with zero dynamic primitives must skip cleanly.
        let static_only = Frame {
            frost_vignette: 0.65,
            ui_scale: 1.5,
            theme: WinterTheme::ClassicFrost,
            ..Frame::empty()
        };
        assert_eq!(
            raster.draw_dirty(
                static_only,
                BgraTarget {
                    screen,
                    stride,
                    bytes: &mut dirty_bytes,
                },
                &mut dirty,
            ),
            None
        );
        assert_eq!(dirty_bytes, full_bytes);
    }

    #[test]
    fn toys_use_per_toy_ui_scale_over_frame_ui_scale_on_mixed_dpi_targets() {
        use super::{DirtyTracker, toy};
        use wf_core::{Facing, SnowmanPose, SnowmanState, SnowplowPose, SnowplowState};

        let mut raster = SoftwareRasterizer::new();
        let screen = Rect::new(0, 0, 160, 120);
        let stride = 160 * 4;
        let plow = SnowplowState {
            x: 48.0,
            baseline_y: 100.0,
            facing: Facing::Right,
            pose: SnowplowPose::Plowing,
            tread_phase: 0.4,
            beacon_phase: 0.9,
            clip_x0: 10,
            clip_x1: 150,
            ui_scale: 1.0,
        };
        let snowman = SnowmanState {
            x: 112.0,
            baseline_y: 100.0,
            facing: Facing::Left,
            pose: SnowmanPose::Idle,
            visible_tiers: 3,
            tier_radii: [10.0, 7.5, 5.2],
            melt: 0.0,
            sway_phase: 0.2,
            scarf_color: 1,
            hat_style: 1,
            ui_scale: 1.0,
            ..SnowmanState::default()
        };

        let mut ref_bytes = vec![0u8; 120 * stride];
        let mut ref_target = BgraTarget {
            screen,
            stride,
            bytes: &mut ref_bytes,
        };
        toy::draw_snowplow_scaled(&plow, 1.0, &mut ref_target);
        toy::draw_snowman_scaled_with_wind(&snowman, 1.0, 0.0, &mut ref_target);

        let frame_on_2x_target = Frame {
            snowplows: &[plow],
            snowmen: &[snowman],
            ui_scale: 2.0,
            ..Frame::empty()
        };
        let mut draw_bytes = vec![0u8; 120 * stride];
        raster.draw(
            frame_on_2x_target,
            BgraTarget {
                screen,
                stride,
                bytes: &mut draw_bytes,
            },
        );
        assert_eq!(
            draw_bytes, ref_bytes,
            "expected per-toy 1.0x ui_scale to override Frame::ui_scale = 2.0"
        );

        let mut dirty_bytes = vec![0u8; 120 * stride];
        let mut dirty = DirtyTracker::default();
        let _ = raster.draw_dirty(
            frame_on_2x_target,
            BgraTarget {
                screen,
                stride,
                bytes: &mut dirty_bytes,
            },
            &mut dirty,
        );
        assert_eq!(dirty_bytes, ref_bytes);
    }

    #[test]
    fn cached_drift_strip_matches_stateless_draw_bit_for_bit() {
        use crate::drift;
        use wf_core::{DriftSegment, WinterTheme};

        let mut raster = SoftwareRasterizer::new();
        let screen = Rect::new(-40, 20, 220, 140);
        let stride = (screen.width() as usize) * 4;

        let base_heights = [
            4u8, 8, 12, 16, 18, 17, 15, 14, 16, 19, 20, 18, 15, 12, 10, 9, 11, 14, 16, 15, 12, 9,
            6, 3,
        ];
        let mut mutated_heights = base_heights;
        mutated_heights[10] = 22;

        let drift = DriftSegment {
            owner: WindowId(42),
            x0: 10,
            y: 65,
            contour_start: 0,
            contour_len: base_heights.len() as u32,
        };
        let overhang_clip_drift = DriftSegment {
            owner: WindowId(7),
            x0: -50, // clipped at screen.left
            y: 19,   // 1px above screen.top so overhang drop checks base_y < 0 parity
            contour_start: 0,
            contour_len: base_heights.len() as u32,
        };

        for theme in WinterTheme::ALL {
            for overhang_drop in [0u8, 4u8] {
                for &(seg, h_slice) in &[
                    (&drift, &base_heights[..]),
                    (&drift, &base_heights[..]), // exact cache hit
                    (&drift, &mutated_heights[..]),
                    (&overhang_clip_drift, &base_heights[..]),
                ] {
                    let mut cached_bytes = vec![0u8; (screen.height() as usize) * stride];
                    let mut cached_target = BgraTarget {
                        screen,
                        stride,
                        bytes: &mut cached_bytes,
                    };
                    raster.draw_cached_drift_strip(
                        seg,
                        h_slice,
                        overhang_drop,
                        theme,
                        &mut cached_target,
                        None,
                    );

                    let mut direct_bytes = vec![0u8; (screen.height() as usize) * stride];
                    let mut direct_target = BgraTarget {
                        screen,
                        stride,
                        bytes: &mut direct_bytes,
                    };
                    let mut scratch = Vec::new();
                    drift::draw_sculpted_drift_with_scratch(
                        seg,
                        h_slice,
                        theme,
                        &mut direct_target,
                        &mut scratch,
                    );
                    drift::draw_drift_bezel_overhang_clamped(
                        seg,
                        h_slice,
                        theme,
                        overhang_drop,
                        &mut direct_target,
                    );

                    assert_eq!(
                        cached_bytes, direct_bytes,
                        "mismatch for theme={theme:?}, drop={overhang_drop}, drift={seg:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn cached_drift_strip_matches_stateless_draw_bit_for_bit_over_populated_target() {
        use crate::drift;
        use wf_core::{DriftSegment, WinterTheme};

        let mut raster = SoftwareRasterizer::new();
        let screen = Rect::new(0, 0, 128, 96);
        let stride = (screen.width() as usize) * 4;
        let base_heights = [16u8; 24];
        let seg = DriftSegment {
            owner: WindowId(42),
            x0: 16,
            y: 48,
            contour_start: 0,
            contour_len: base_heights.len() as u32,
        };

        // Seed populated premultiplied BGRA target including [32, 28, 21, 96] across columns 4..8,
        // plus varied non-zero frost/flake background across the whole strip.
        let mut seed_bg = vec![0u8; (screen.height() as usize) * stride];
        for y in 0..screen.height() as usize {
            for x in 0..screen.width() as usize {
                let off = y * stride + x * 4;
                if (48..54).contains(&y) && (20..28).contains(&x) {
                    seed_bg[off..off + 4].copy_from_slice(&[32, 28, 21, 96]);
                } else {
                    let a = (((x * 3 + y * 5) % 140) + 1) as u8;
                    seed_bg[off] = (a / 2).min(a);
                    seed_bg[off + 1] = ((u16::from(a) * 2 / 3) as u8).min(a);
                    seed_bg[off + 2] = (a / 3).min(a);
                    seed_bg[off + 3] = a;
                }
            }
        }

        for theme in WinterTheme::ALL {
            for _pass in 0..2 {
                let mut cached_bytes = seed_bg.clone();
                let mut cached_target = BgraTarget {
                    screen,
                    stride,
                    bytes: &mut cached_bytes,
                };
                raster.draw_cached_drift_strip(
                    &seg,
                    &base_heights,
                    4,
                    theme,
                    &mut cached_target,
                    None,
                );

                let mut direct_bytes = seed_bg.clone();
                let mut direct_target = BgraTarget {
                    screen,
                    stride,
                    bytes: &mut direct_bytes,
                };
                let mut scratch = Vec::new();
                drift::draw_sculpted_drift_with_scratch(
                    &seg,
                    &base_heights,
                    theme,
                    &mut direct_target,
                    &mut scratch,
                );
                drift::draw_drift_bezel_overhang_clamped(
                    &seg,
                    &base_heights,
                    theme,
                    4,
                    &mut direct_target,
                );

                assert_eq!(
                    cached_bytes, direct_bytes,
                    "populated-target chunked overhang mismatch for theme={theme:?}"
                );
            }
        }
    }

    #[test]
    fn draw_dirty_stationary_drift_retention_matches_full_draw_bit_for_bit() {
        use wf_core::{DriftSegment, Flake, Icicle, WinterTheme};

        let mut dirty_raster = SoftwareRasterizer::new();
        let mut full_raster = SoftwareRasterizer::new();
        let mut tracker = DirtyTracker::default();
        let screen = Rect::new(-320, 0, 320, 180);
        let stride = (screen.width() as usize) * 4;

        let mut h_a = vec![14u8; 320];
        h_a[20..40].fill(20);
        let h_b = vec![12u8; 96];
        let mut contour = Vec::new();
        let c0_start = contour.len() as u32;
        contour.extend_from_slice(&h_a);
        let c1_start = contour.len() as u32;
        contour.extend_from_slice(&h_b);

        let drifts = [
            DriftSegment {
                owner: WindowId(1),
                x0: -300,
                y: 120,
                contour_start: c0_start,
                contour_len: h_a.len() as u32,
            },
            DriftSegment {
                owner: WindowId(2),
                x0: -40,
                y: 118,
                contour_start: c1_start,
                contour_len: h_b.len() as u32,
            },
        ];
        let icicles = [Icicle {
            owner: WindowId(1),
            x: -200.0,
            root_y: 128,
            length: 18.0,
            root_width: 4.5,
            alpha: 190,
            glint_phase_rad: 0.3,
        }];

        let mut dirty_buf = vec![0u8; (screen.height() as usize) * stride];
        let mut full_buf = vec![0u8; (screen.height() as usize) * stride];

        // Sequence:
        // 0: initial layout_changed frame with stationary drifts only
        // 1: exact same drift-only frame -> returns None, untouched pixels
        // 2: flake + icicle appear over stationary drift
        // 3: flake moves across drift onto another tile -> old tile restored, new tile composited
        // 4: flake leaves screen completely, local chunk 0 mutates on Drift 0 while Drift 1 stays cached
        // 5: frost_vignette changes
        // 6: theme switches to CozyHearth
        let flake_a = [Flake::basic(-120.0, 112.0, 4.0, 1, 230)];
        let flake_b = [Flake::basic(10.0, 114.0, 4.0, 2, 230)];

        for step in 0..7 {
            if step == 4 {
                contour[18] = 22;
                contour[19] = 24;
            }
            let active_icicles: &[Icicle] = if step >= 2 { &icicles } else { &[] };
            let flakes: &[Flake] = match step {
                2 => &flake_a,
                3 => &flake_b,
                _ => &[],
            };
            let frost_vignette = if step >= 5 { 0.45 } else { 0.2 };
            let theme = if step >= 6 {
                WinterTheme::CozyHearth
            } else {
                WinterTheme::ClassicFrost
            };
            let frame = Frame {
                flakes,
                drifts: &drifts,
                drift_contour: &contour,
                drift_overhangs: &[4, 3],
                icicles: active_icicles,
                theme,
                frost_vignette,
                ui_scale: 1.5,
                ..Frame::empty()
            };

            let changed = dirty_raster.draw_dirty(
                frame,
                BgraTarget {
                    screen,
                    stride,
                    bytes: &mut dirty_buf,
                },
                &mut tracker,
            );
            if step == 1 {
                assert_eq!(
                    changed, None,
                    "identical frame must skip rendering completely"
                );
            } else {
                assert!(changed.is_some());
            }

            full_raster.draw(
                frame,
                BgraTarget {
                    screen,
                    stride,
                    bytes: &mut full_buf,
                },
            );
            assert_eq!(
                dirty_buf, full_buf,
                "stationary drift retention diverged from full draw on step {step}"
            );
        }

        // Warm capacity stability check: moving a flake 60 frames must not grow tile scratch/cache Vecs.
        let cap_tile = dirty_raster.tile_mask_scratch.capacity();
        let cap_hashes = dirty_raster.curr_drift_hashes_scratch.capacity();
        let cap_redraw = dirty_raster.redraw_mask_scratch.capacity();
        for f in 0..60 {
            let mv = [Flake::basic(-250.0 + (f as f32) * 8.0, 112.0, 3.5, 0, 220)];
            let frame = Frame {
                flakes: &mv,
                drifts: &drifts,
                drift_contour: &contour,
                drift_overhangs: &[4, 3],
                icicles: &icicles,
                theme: WinterTheme::CozyHearth,
                frost_vignette: 0.45,
                ui_scale: 1.5,
                ..Frame::empty()
            };
            let _ = dirty_raster.draw_dirty(
                frame,
                BgraTarget {
                    screen,
                    stride,
                    bytes: &mut dirty_buf,
                },
                &mut tracker,
            );
        }
        assert_eq!(dirty_raster.tile_mask_scratch.capacity(), cap_tile);
        assert_eq!(
            dirty_raster.curr_drift_hashes_scratch.capacity(),
            cap_hashes
        );
        assert_eq!(dirty_raster.redraw_mask_scratch.capacity(), cap_redraw);
    }

    #[test]
    fn drift_chunk_cache_handles_50_window_scene_bit_identically() {
        use wf_core::{DriftSegment, WinterTheme};

        let screen = Rect::new(0, 0, 1920, 1080);
        let stride = (screen.width() as usize) * 4;
        let mut contour = Vec::new();
        let mut drifts = Vec::new();
        let mut overhangs = Vec::new();
        for i in 0..50usize {
            let col = (i % 10) as i32;
            let row = (i / 10) as i32;
            let x0 = 20 + col * 185;
            let y = 120 + row * 190;
            let start = contour.len() as u32;
            let len = 140usize;
            for c in 0..len {
                contour.push(8 + (((c + i * 3) % 11) as u8));
            }
            drifts.push(DriftSegment {
                owner: WindowId(200 + i as u64),
                x0,
                y,
                contour_start: start,
                contour_len: len as u32,
            });
            overhangs.push(4);
        }
        let frame = Frame {
            drifts: &drifts,
            drift_contour: &contour,
            drift_overhangs: &overhangs,
            theme: WinterTheme::ArcticAurora,
            ui_scale: 1.0,
            ..Frame::empty()
        };

        let mut full_raster = SoftwareRasterizer::new();
        let mut dirty_raster = SoftwareRasterizer::new();
        let mut dirty = DirtyTracker::default();
        let mut full_bytes = vec![0u8; (screen.height() as usize) * stride];
        let mut dirty_bytes = vec![0u8; (screen.height() as usize) * stride];

        full_raster.draw(
            frame,
            BgraTarget {
                screen,
                stride,
                bytes: &mut full_bytes,
            },
        );
        let _ = dirty_raster.draw_dirty(
            frame,
            BgraTarget {
                screen,
                stride,
                bytes: &mut dirty_bytes,
            },
            &mut dirty,
        );
        assert_eq!(dirty_bytes, full_bytes);
        assert!(dirty_raster.drift_chunk_cache.entries.len() <= DRIFT_CACHE_MAX_ENTRIES);
    }

    #[test]
    fn cached_drift_body_matches_direct_at_4k_baseline_1800_witness() {
        use crate::drift;
        use wf_core::{DriftSegment, WinterTheme};

        let mut heights = vec![20u8; 256];
        let mid_patch = [20u8, 29, 28, 27, 27, 28, 36, 34, 29, 10, 29, 31, 25, 35, 22];
        heights[121..136].copy_from_slice(&mid_patch);
        heights[160] = 44;

        let seg = DriftSegment {
            owner: WindowId(1800),
            x0: 100,
            y: 1800,
            contour_start: 0,
            contour_len: heights.len() as u32,
        };
        let screen = Rect::new(0, 0, 420, 1820);
        let stride = (screen.width() as usize) * 4;

        let mut cached_bytes = vec![0u8; (screen.height() as usize) * stride];
        let mut cached_target = BgraTarget {
            screen,
            stride,
            bytes: &mut cached_bytes,
        };
        let mut raster = SoftwareRasterizer::new();
        raster.draw_cached_drift_strip(
            &seg,
            &heights,
            4,
            WinterTheme::ClassicFrost,
            &mut cached_target,
            None,
        );

        let mut direct_bytes = vec![0u8; (screen.height() as usize) * stride];
        let mut direct_target = BgraTarget {
            screen,
            stride,
            bytes: &mut direct_bytes,
        };
        let mut scratch = Vec::new();
        drift::draw_sculpted_drift_with_scratch(
            &seg,
            &heights,
            WinterTheme::ClassicFrost,
            &mut direct_target,
            &mut scratch,
        );
        drift::draw_drift_bezel_overhang_clamped(
            &seg,
            &heights,
            WinterTheme::ClassicFrost,
            4,
            &mut direct_target,
        );

        let body_row = (seg.y - 1) as usize * stride;
        assert!(
            direct_bytes[body_row..body_row + stride]
                .as_chunks::<4>()
                .0
                .iter()
                .any(|pixel| pixel[3] > 0)
        );
        assert_eq!(cached_bytes, direct_bytes);
    }

    #[test]
    fn div255_round_x2_matches_scalar_for_all_inputs() {
        use super::{div255_round, div255_round_x2};

        for inv_a in 0u16..=255 {
            for a in 0u8..=255 {
                let b = a.wrapping_mul(17).wrapping_add(inv_a as u8);
                let (got_a, got_b) = div255_round_x2(a, b, inv_a);
                assert_eq!(got_a, div255_round(u16::from(a) * inv_a));
                assert_eq!(got_b, div255_round(u16::from(b) * inv_a));
            }
        }
    }

    #[test]
    fn unrotated_flake_fast_path_matches_general_bilinear_bit_for_bit() {
        use crate::sprites::{
            SPRITE_COUNT, SPRITE_SIZE, build_sprites, precompute_unrotated_row_v,
            sample_sprite_bilinear_fp16, sample_unrotated_col_v,
        };

        let sprites = build_sprites();
        for sprite in &sprites[..SPRITE_COUNT] {
            for y_sub in -20i32..=(SPRITE_SIZE as i32 * 4 + 20) {
                let sy_fp = y_sub * 16_384; // steps of 0.25 texels including border -1 and 32
                let mut row_v = [0u32; SPRITE_SIZE + 2];
                let valid = precompute_unrotated_row_v(sprite, sy_fp, &mut row_v);
                for x_sub in -20i32..=(SPRITE_SIZE as i32 * 4 + 20) {
                    let sx_fp = x_sub * 16_384;
                    let expected = sample_sprite_bilinear_fp16(sprite, sx_fp, sy_fp);
                    let got = if valid {
                        sample_unrotated_col_v(&row_v, sx_fp)
                    } else {
                        0
                    };
                    assert_eq!(got, expected, "mismatch at sx_fp={sx_fp}, sy_fp={sy_fp}");
                }
            }
        }
    }

    #[test]
    fn draw_dirty_compositor_transitions_match_cold_draw_and_direct_reference() {
        use crate::{drift, frost, icicle};
        use wf_core::{DepthLayer, DriftSegment, Flake, Icicle, WinterTheme};

        let mut dirty_raster = SoftwareRasterizer::new();
        let mut tracker = DirtyTracker::default();
        // Unaligned negative origin forcing partial 1px edge tiles on both X and Y.
        let screen = Rect::new(-173, -29, 319, 171);
        let width = screen.width() as usize;
        let height = screen.height() as usize;
        let stride = width * 4;

        let mut dirty_buf = vec![0u8; height * stride];
        let mut prev_dirty_buf = dirty_buf.clone();

        // Drift heights straddling chunk boundary 127/128 and tile boundary 31/32.
        let mut h_front = vec![14u8; 200];
        let h_back = vec![16u8; 200];

        for step in 0..8usize {
            if step == 1 {
                // Mutate directly across chunk boundary 127/128 and tile boundary 31/32.
                h_front[126] = 22;
                h_front[127] = 24;
                h_front[128] = 23;
                h_front[129] = 19;
            }
            let mut contour = Vec::new();
            let front_start = contour.len() as u32;
            contour.extend_from_slice(&h_front);
            let back_start = contour.len() as u32;
            contour.extend_from_slice(&h_back);

            let seg_front = DriftSegment {
                owner: WindowId(10),
                x0: -140,
                y: 80,
                contour_start: front_start,
                contour_len: h_front.len() as u32,
            };
            let seg_back = DriftSegment {
                owner: WindowId(20),
                x0: -60,
                y: 76,
                contour_start: back_start,
                contour_len: h_back.len() as u32,
            };

            let drifts: Vec<DriftSegment> = match step {
                0..=2 => vec![seg_back, seg_front],
                3 => vec![seg_front, seg_back], // z-order swap
                _ => vec![seg_front],           // back drift removed completely
            };
            let overhangs: Vec<u8> = vec![4; drifts.len()];

            let far_flakes = match step {
                0..=5 => vec![Flake {
                    depth: DepthLayer::Far,
                    ..Flake::basic(-95.0 + (step as f32) * 19.0, 68.0, 2.5, 0, 175)
                }],
                _ => vec![],
            };
            let icicles = match step {
                0..=6 => vec![Icicle {
                    owner: WindowId(10),
                    x: -100.0,
                    root_y: 82,
                    length: 20.0,
                    root_width: 5.0,
                    alpha: 195,
                    glint_phase_rad: 0.25 * step as f32,
                }],
                _ => vec![], // removed on step 7
            };

            let frost_vignette = match step {
                4 => 0.0, // frost disabled
                _ => 0.35,
            };
            let ui_scale = if step >= 5 { 2.0 } else { 1.0 };
            let theme = if step >= 6 {
                WinterTheme::HolidaySparkle
            } else {
                WinterTheme::ClassicFrost
            };

            let frame = Frame {
                flakes: &far_flakes,
                drifts: &drifts,
                drift_contour: &contour,
                drift_overhangs: &overhangs,
                icicles: &icicles,
                theme,
                frost_vignette,
                ui_scale,
                ..Frame::empty()
            };

            prev_dirty_buf.copy_from_slice(&dirty_buf);
            let changed = dirty_raster.draw_dirty(
                frame,
                BgraTarget {
                    screen,
                    stride,
                    bytes: &mut dirty_buf,
                },
                &mut tracker,
            );

            // 1) Compare against cold fresh full draw().
            let mut cold_raster = SoftwareRasterizer::new();
            let mut cold_buf = vec![0u8; height * stride];
            cold_raster.draw(
                frame,
                BgraTarget {
                    screen,
                    stride,
                    bytes: &mut cold_buf,
                },
            );
            assert_eq!(
                dirty_buf, cold_buf,
                "cold draw parity failed on step {step}"
            );

            // 2) Compare against uncached direct drift reference (bypassing DriftChunkCache).
            let mut direct_buf = vec![0u8; height * stride];
            {
                let mut direct_target = BgraTarget {
                    screen,
                    stride,
                    bytes: &mut direct_buf,
                };
                if frost_vignette > 0.005 {
                    frost::draw_corner_frost(&mut direct_target, frost_vignette, ui_scale, theme);
                }
                for fl in &far_flakes {
                    cold_raster.draw_flake(fl, theme, &mut direct_target);
                }
                for ic in &icicles {
                    icicle::draw_icicle_with_theme(ic, theme, &mut direct_target);
                }
                let mut smooth_scratch = Vec::new();
                for (i, d) in drifts.iter().enumerate() {
                    let hs = frame.drift_heights(d).expect("drift heights");
                    drift::draw_sculpted_drift_with_scratch(
                        d,
                        hs,
                        theme,
                        &mut direct_target,
                        &mut smooth_scratch,
                    );
                    let ov = if hs.len() >= drift::OVERHANG_MIN_SEGMENT_LEN && d.y >= screen.top {
                        overhangs[i].min(drift::OVERHANG_MAX_DROP as u8)
                    } else {
                        0
                    };
                    drift::draw_drift_bezel_overhang_clamped(d, hs, theme, ov, &mut direct_target);
                }
            }
            if dirty_buf != direct_buf {
                for py in 0..height {
                    for px in 0..width {
                        let off = py * stride + px * 4;
                        if dirty_buf[off..off + 4] != direct_buf[off..off + 4] {
                            let wx = screen.left + px as i32;
                            let wy = screen.top + py as i32;
                            panic!(
                                "uncached direct reference parity failed on step {step} at local ({px}, {py}) world ({wx}, {wy}): dirty={:?} direct={:?}",
                                &dirty_buf[off..off + 4],
                                &direct_buf[off..off + 4],
                            );
                        }
                    }
                }
            }

            // 3) Every pixel that changed relative to prev_dirty_buf must lie strictly within changed rect.
            let changed_rect = changed.expect("transition frame must report changed rect");
            for py in 0..height {
                for px in 0..width {
                    let off = py * stride + px * 4;
                    if dirty_buf[off..off + 4] != prev_dirty_buf[off..off + 4] {
                        let wx = screen.left + px as i32;
                        let wy = screen.top + py as i32;
                        assert!(
                            changed_rect.contains(wx, wy),
                            "modified pixel ({wx}, {wy}) fell outside returned changed rect {changed_rect:?} on step {step}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn draw_dirty_matches_full_draw_for_leaning_snowman_and_bouncing_snowballs() {
        use super::DirtyTracker;
        use wf_core::{Facing, SnowballState, SnowmanPose, SnowmanState};

        let mut raster = SoftwareRasterizer::new();
        let mut dirty = DirtyTracker::default();
        let screen = Rect::new(-200, -160, 0, 0); // 200x160
        let width = screen.width() as usize;
        let height = screen.height() as usize;
        let stride = width * 4 + 8;
        let mut dirty_bytes = vec![0x5Au8; height * stride];
        let mut full_bytes = vec![0x5Au8; height * stride];

        let snowmen_1 = [SnowmanState {
            x: -100.0,
            baseline_y: -16.0,
            facing: Facing::Right,
            pose: SnowmanPose::Idle,
            visible_tiers: 3,
            tier_radii: [13.0, 9.8, 6.8],
            melt: 0.0,
            sway_phase: 0.5,
            scarf_color: 2,
            hat_style: 1,
            ui_scale: 1.5,
            lean_rad: 0.52,
            squash: 0.16,
            wave_phase: 1.1,
            wave_strength: 1.0,
            look_x: -0.75,
            tier_offsets_y: [0.0, 6.0, 14.0],
        }];
        let balls_1 = [
            SnowballState {
                x: -60.0,
                y: -52.0,
                radius: 7.0,
                baseline_y: -16.0,
                alpha: 245,
                spin_rad: 0.8,
                squash: 0.0,
                clip_x0: -190,
                clip_x1: -10,
                ui_scale: 1.5,
            },
            SnowballState {
                x: -140.0,
                y: -25.0,
                radius: 6.0,
                baseline_y: -16.0,
                alpha: 230,
                spin_rad: 2.1,
                squash: 0.22,
                clip_x0: -190,
                clip_x1: -10,
                ui_scale: 1.5,
            },
        ];

        let snowmen_2 = [SnowmanState {
            lean_rad: -0.35,
            squash: -0.1,
            wave_phase: 2.4,
            look_x: 0.65,
            tier_offsets_y: [0.0, 0.0, 0.0],
            ..snowmen_1[0]
        }];
        let balls_2 = [SnowballState {
            x: -42.0,
            y: -26.5,
            spin_rad: 1.9,
            squash: 0.18,
            ..balls_1[0]
        }];

        let frames = [
            Frame {
                snowmen: &snowmen_1,
                snowballs: &balls_1,
                ui_scale: 1.5,
                ..Frame::empty()
            },
            Frame {
                snowmen: &snowmen_2,
                snowballs: &balls_2,
                ui_scale: 1.5,
                ..Frame::empty()
            },
            Frame {
                ui_scale: 1.5,
                ..Frame::empty()
            },
        ];

        for (step, &frame) in frames.iter().enumerate() {
            let _ = raster.draw_dirty(
                frame,
                BgraTarget {
                    screen,
                    stride,
                    bytes: &mut dirty_bytes,
                },
                &mut dirty,
            );
            raster.draw(
                frame,
                BgraTarget {
                    screen,
                    stride,
                    bytes: &mut full_bytes,
                },
            );
            assert_eq!(
                dirty_bytes, full_bytes,
                "dirty vs full parity failed on step {step}"
            );
        }
    }
}
