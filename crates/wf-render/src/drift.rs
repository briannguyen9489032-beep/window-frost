//! Sculpted 3D snow-drift rasterizer with subpixel crest anti-aliasing.

use std::sync::OnceLock;

use crate::blend_premul_bgra;
use wf_core::{BgraTarget, DriftSegment, WinterTheme};

const COLOR_CREST: [f64; 3] = [255.0, 255.0, 255.0]; // #FFFFFF
const COLOR_UPPER: [f64; 3] = [253.0, 254.0, 255.0]; // #FDFEFFF
const COLOR_LOWER: [f64; 3] = [194.0, 212.0, 232.0]; // #C2D4E8
const COLOR_BASE: [f64; 3] = [146.0, 166.0, 192.0]; // #92A6C0
const COLOR_RIM: [f64; 3] = [184.0, 202.0, 220.0]; // #B8CADC

/// Minimum drift segment width in columns required to render a bezel overhang lip.
pub const OVERHANG_MIN_SEGMENT_LEN: usize = 14;
/// Minimum crest column height in pixels required to render a bezel overhang lip.
pub const OVERHANG_MIN_HEIGHT: u8 = 8;
/// Maximum vertical drop in pixels rendered below `drift.y` by [`draw_drift_bezel_overhang_with_theme`].
pub const OVERHANG_MAX_DROP: i64 = 6;

struct DriftPalette {
    crest: [f64; 3],
    upper: [f64; 3],
    lower: [f64; 3],
    base: [f64; 3],
    rim: [f64; 3],
    sparkle_a: [f64; 3],
    sparkle_b: [f64; 3],
}

#[inline]
fn drift_palette(theme: WinterTheme) -> DriftPalette {
    match theme {
        WinterTheme::ClassicFrost => DriftPalette {
            crest: COLOR_CREST,
            upper: COLOR_UPPER,
            lower: COLOR_LOWER,
            base: COLOR_BASE,
            rim: COLOR_RIM,
            sparkle_a: COLOR_CREST,
            sparkle_b: COLOR_CREST,
        },
        WinterTheme::ArcticAurora => DriftPalette {
            crest: [248.0, 255.0, 253.0],
            upper: [232.0, 252.0, 248.0],
            lower: [142.0, 214.0, 208.0],
            base: [92.0, 168.0, 168.0],
            rim: [132.0, 206.0, 204.0],
            sparkle_a: [216.0, 255.0, 245.0],
            sparkle_b: [236.0, 255.0, 250.0],
        },
        WinterTheme::MoonlitSilver => DriftPalette {
            crest: [252.0, 253.0, 255.0],
            upper: [238.0, 242.0, 252.0],
            lower: [168.0, 184.0, 216.0],
            base: [116.0, 136.0, 176.0],
            rim: [162.0, 178.0, 210.0],
            sparkle_a: [245.0, 248.0, 255.0],
            sparkle_b: [255.0, 255.0, 255.0],
        },
        WinterTheme::CozyHearth => DriftPalette {
            crest: [255.0, 252.0, 246.0],
            upper: [255.0, 246.0, 232.0],
            lower: [214.0, 190.0, 164.0],
            base: [166.0, 138.0, 114.0],
            rim: [204.0, 182.0, 158.0],
            sparkle_a: [255.0, 244.0, 214.0],
            sparkle_b: [255.0, 250.0, 235.0],
        },
        WinterTheme::HolidaySparkle => DriftPalette {
            crest: COLOR_CREST,
            upper: [244.0, 248.0, 255.0],
            lower: [180.0, 202.0, 236.0],
            base: [128.0, 158.0, 202.0],
            rim: [168.0, 192.0, 226.0],
            sparkle_a: [255.0, 228.0, 148.0],
            sparkle_b: [255.0, 192.0, 214.0],
        },
    }
}

#[inline]
fn lerp_rgb_f32(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

#[inline]
fn to_f32_rgb(c: [f64; 3]) -> [f32; 3] {
    [c[0] as f32, c[1] as f32, c[2] as f32]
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
fn smoothstep_f32(t: f32) -> f32 {
    let c = t.clamp(0.0, 1.0);
    c * c * (3.0 - 2.0 * c)
}

#[inline]
fn grain_hash_signed(owner_id: u64, gx: i64, gy: i64) -> f32 {
    let mut z = owner_id.wrapping_mul(0xD6E8_FEB8_6659_FD93)
        ^ (gx as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (gy as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    let unit = ((z & 0xFFFF) as f32) / 65_535.0;
    unit * 2.0 - 1.0
}

#[inline]
fn sample_grid_noise(owner_id: u64, x: i64, y: i64, cell: i64) -> f32 {
    let gx = x.div_euclid(cell);
    let gy = y.div_euclid(cell);
    let fx = x.rem_euclid(cell) as f32 / (cell as f32);
    let fy = y.rem_euclid(cell) as f32 / (cell as f32);
    let sx = smoothstep_f32(fx);
    let sy = smoothstep_f32(fy);

    let v00 = grain_hash_signed(owner_id, gx, gy);
    let v10 = grain_hash_signed(owner_id, gx + 1, gy);
    let v01 = grain_hash_signed(owner_id, gx, gy + 1);
    let v11 = grain_hash_signed(owner_id, gx + 1, gy + 1);
    let top = v00 + (v10 - v00) * sx;
    let bot = v01 + (v11 - v01) * sx;
    top + (bot - top) * sy
}

const SMOOTHSTEP_MOD5: [f32; 5] = [0.0, 0.104, 0.352, 0.648, 0.896];
static BODY_CURVE_LUT: OnceLock<[f32; 257]> = OnceLock::new();

#[inline]
fn body_curve_lut() -> &'static [f32; 257] {
    BODY_CURVE_LUT.get_or_init(|| {
        let mut lut = [0.0_f32; 257];
        for (i, slot) in lut.iter_mut().enumerate() {
            let t = (i as f32) / 256.0;
            *slot = smoothstep_f32(t.powf(1.42));
        }
        lut
    })
}

#[inline]
fn body_curve_smoothstep(raw_body_t: f32) -> f32 {
    let t = raw_body_t.clamp(0.0, 1.0) * 256.0;
    let idx = (t as usize).min(255);
    let frac = t - (idx as f32);
    let lut = body_curve_lut();
    lut[idx] + (lut[idx + 1] - lut[idx]) * frac
}

#[derive(Clone, Copy)]
struct ColumnSnowGrain {
    owner_broad: u64,
    owner_fine: u64,
    gx5: i64,
    rx5_nonzero: bool,
    sx5: f32,
    gx2: i64,
    x_odd: bool,
}

impl ColumnSnowGrain {
    #[inline]
    fn new(owner_id: u64, col_idx: usize) -> Self {
        let rx5 = col_idx % 5;
        Self {
            owner_broad: owner_id,
            owner_fine: owner_id ^ 0x9E37_79B9_7F4A_7C15,
            gx5: (col_idx / 5) as i64,
            rx5_nonzero: rx5 != 0,
            sx5: SMOOTHSTEP_MOD5[rx5],
            gx2: (col_idx >> 1) as i64,
            x_odd: (col_idx & 1) != 0,
        }
    }

    #[inline]
    fn sample(&self, dist_from_base: u64) -> f32 {
        let gy5 = (dist_from_base / 5) as i64;
        let ry5 = (dist_from_base % 5) as usize;
        let v00 = grain_hash_signed(self.owner_broad, self.gx5, gy5);
        let top5 = if self.rx5_nonzero {
            let v10 = grain_hash_signed(self.owner_broad, self.gx5 + 1, gy5);
            v00 + (v10 - v00) * self.sx5
        } else {
            v00
        };
        let broad = if ry5 != 0 {
            let v01 = grain_hash_signed(self.owner_broad, self.gx5, gy5 + 1);
            let bot5 = if self.rx5_nonzero {
                let v11 = grain_hash_signed(self.owner_broad, self.gx5 + 1, gy5 + 1);
                v01 + (v11 - v01) * self.sx5
            } else {
                v01
            };
            top5 + (bot5 - top5) * SMOOTHSTEP_MOD5[ry5]
        } else {
            top5
        };

        let gy2 = (dist_from_base >> 1) as i64;
        let f00 = grain_hash_signed(self.owner_fine, self.gx2, gy2);
        let top2 = if self.x_odd {
            let f10 = grain_hash_signed(self.owner_fine, self.gx2 + 1, gy2);
            f00 + (f10 - f00) * 0.5
        } else {
            f00
        };
        let fine = if (dist_from_base & 1) != 0 {
            let f01 = grain_hash_signed(self.owner_fine, self.gx2, gy2 + 1);
            let bot2 = if self.x_odd {
                let f11 = grain_hash_signed(self.owner_fine, self.gx2 + 1, gy2 + 1);
                f01 + (f11 - f01) * 0.5
            } else {
                f01
            };
            top2 + (bot2 - top2) * 0.5
        } else {
            top2
        };

        (0.65 * broad + 0.35 * fine).clamp(-1.0, 1.0)
    }
}

#[inline]
fn snow_grain_value(owner_id: u64, x: i64, y: i64) -> f32 {
    let broad = sample_grid_noise(owner_id, x, y, 5);
    let fine = sample_grid_noise(owner_id ^ 0x9E37_79B9_7F4A_7C15, x, y, 2);
    (0.65 * broad + 0.35 * fine).clamp(-1.0, 1.0)
}

#[inline]
fn apply_snow_grain(rgb: [f32; 3], grain: f32, strength: f32) -> [f32; 3] {
    if grain >= 0.0 {
        [
            rgb[0] + grain * strength * 0.55,
            rgb[1] + grain * strength * 0.45,
            rgb[2] + grain * strength * 0.30,
        ]
    } else {
        [
            rgb[0] + grain * strength * 0.90,
            rgb[1] + grain * strength * 0.65,
            rgb[2] + grain * strength * 0.25,
        ]
    }
}

#[inline]
fn crystal_sparkle(owner_id: u64, col_idx: u64, dist_from_base: u64) -> Option<(u8, bool)> {
    let mut z = owner_id.wrapping_mul(0xD6E8_FEB8_6659_FD93)
        ^ col_idx.wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ dist_from_base.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    if (z & 0x3F) < 4 {
        let alpha = if (z & 1) == 0 { 252 } else { 255 };
        let variant = ((z >> 6) & 1) == 0;
        Some((alpha, variant))
    } else {
        None
    }
}

fn validate_target(target: &BgraTarget<'_>) -> Option<(i64, i64)> {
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
    Some((
        i64::from(target.screen.width()),
        i64::from(target.screen.height()),
    ))
}

/// Renders a sculpted 3D snow drift strictly within `[y - heights[i], y)` clipped to `target.screen`
/// using [`WinterTheme::ClassicFrost`].
///
/// Smooths each column with a 15-tap pillow kernel clamped `<= heights[i]`, anti-aliases the top
/// crest with a delicate frosted rim, applies a 4-stop winter shading gradient down to the grounded
/// base rows, and adds subtle deterministic crystal glints on thicker crests (`heights[i] >= 6`).
pub fn draw_sculpted_drift(drift: &DriftSegment, heights: &[u8], target: &mut BgraTarget<'_>) {
    draw_sculpted_drift_with_theme(drift, heights, WinterTheme::ClassicFrost, target);
}

/// Renders a sculpted 3D snow drift strictly within `[y - heights[i], y)` clipped to `target.screen`
/// with theme-matched shading and crystal sparkles.
pub fn draw_sculpted_drift_with_theme(
    drift: &DriftSegment,
    heights: &[u8],
    theme: WinterTheme,
    target: &mut BgraTarget<'_>,
) {
    let mut smooth_scratch = Vec::new();
    draw_sculpted_drift_with_scratch(drift, heights, theme, target, &mut smooth_scratch);
}

/// Renders a sculpted 3D snow drift reusing caller-owned `smooth_scratch` storage across frames
/// and computing lighting slope from smoothed neighbor columns to prevent staircase striping.
pub(crate) fn draw_sculpted_drift_with_scratch(
    drift: &DriftSegment,
    heights: &[u8],
    theme: WinterTheme,
    target: &mut BgraTarget<'_>,
    smooth_scratch: &mut Vec<f32>,
) {
    if heights.is_empty() {
        return;
    }
    let Some((target_w, target_h)) = validate_target(target) else {
        return;
    };

    let screen_left = i64::from(target.screen.left);
    let screen_top = i64::from(target.screen.top);

    let seg_x0 = i64::from(drift.x0);
    let seg_x1 = seg_x0.saturating_add(heights.len() as i64);
    let local_x0 = (seg_x0 - screen_left).clamp(0, target_w) as i32;
    let local_x1 = (seg_x1 - screen_left).clamp(0, target_w) as i32;
    if local_x1 <= local_x0 {
        return;
    }

    let base_y = i64::from(drift.y) - screen_top;
    if base_y <= 0 || base_y - 255 >= target_h {
        return;
    }

    let col_start = (i64::from(local_x0) + screen_left - seg_x0) as usize;
    let col_end = (i64::from(local_x1) + screen_left - seg_x0) as usize;
    let pad_start = col_start.saturating_sub(3);
    let pad_end = (col_end + 3).min(heights.len());
    smooth_scratch.clear();
    smooth_scratch.reserve(pad_end - pad_start);
    for col_idx in pad_start..pad_end {
        smooth_scratch.push(wf_core::sculpted_drift_crest_height(heights, col_idx));
    }
    let scratch_len = smooth_scratch.len();

    let palette = drift_palette(theme);
    let crest = to_f32_rgb(palette.crest);
    let upper = to_f32_rgb(palette.upper);
    let lower = to_f32_rgb(palette.lower);
    let base = to_f32_rgb(palette.base);
    let rim = to_f32_rgb(palette.rim);
    let sparkle_a_rgb = to_f32_rgb(palette.sparkle_a);
    let sparkle_b_rgb = to_f32_rgb(palette.sparkle_b);
    let owner_phase = ((drift.owner.0.wrapping_mul(2_654_435_761) & 0xFFFF) as f32) * 0.01;
    // Upper-left-front skylight vector for 2.5D snow pillow normal shading.
    const LIGHT_X: f32 = -0.34;
    const LIGHT_Y: f32 = -0.78;
    const LIGHT_Z: f32 = 0.525;

    for lx in local_x0..local_x1 {
        let world_x = i64::from(lx) + screen_left;
        let col_idx = (world_x - seg_x0) as usize;
        let raw_h = heights[col_idx];
        if raw_h == 0 {
            continue;
        }

        let s_idx = col_idx - pad_start;
        let smooth_h = smooth_scratch[s_idx];
        if smooth_h <= 0.0 {
            continue;
        }
        let s_left = smooth_scratch[s_idx.saturating_sub(3)];
        let s_right = smooth_scratch[(s_idx + 3).min(scratch_len - 1)];
        let slope = (s_right - s_left) * (1.0 / 6.0);
        let slope_lit = (slope / 1.1).clamp(-1.0, 1.0);
        let mound_nx = 0.07 * ((col_idx as f32) * 0.065 + owner_phase).cos();
        let nx_macro = (-slope * 0.58 + mound_nx).clamp(-0.68, 0.68);

        let min_allowed_y = base_y - i64::from(raw_h);
        let first_y = (base_y - (smooth_h.ceil() as i64)).max(min_allowed_y);
        let y_start = first_y.clamp(0, target_h) as i32;
        let y_end = base_y.clamp(0, target_h) as i32;
        if y_end <= y_start {
            continue;
        }

        let col_x_byte = (lx as usize) * 4;
        let body_span = (smooth_h - 2.0).max(1.0);
        let inv_body_span = 1.0 / body_span;
        let inv_smooth_h = 1.0 / smooth_h.max(1.0);
        let contact1_base = if smooth_h >= 3.0 {
            1.0
        } else {
            ((smooth_h - 1.0) * 0.5).clamp(0.15, 1.0)
        };
        let contact2_base = if smooth_h >= 3.5 {
            0.44
        } else {
            0.44 * ((smooth_h - 2.0) / 1.5).clamp(0.0, 1.0)
        };
        let col_grain = ColumnSnowGrain::new(drift.owner.0, col_idx);

        for ly in y_start..y_end {
            let ly_i64 = i64::from(ly);
            let dist_from_base = base_y - ly_i64;
            let row_bot_rel = (dist_from_base - 1) as f32;
            let cov = (smooth_h - row_bot_rel).clamp(0.0, 1.0);
            if cov <= 0.0 {
                continue;
            }

            let depth_from_crest = (smooth_h - (row_bot_rel + 0.5)).max(0.0);
            let v = (depth_from_crest * inv_smooth_h).clamp(0.0, 1.0);
            let ny_macro = -0.78 * (1.0 - v * 1.15) + 0.48 * v;

            if depth_from_crest >= 1.95 && dist_from_base >= 4 && cov >= 0.999 {
                let raw_body_t = ((depth_from_crest - 1.5) * inv_body_span).clamp(0.0, 1.0);
                let body_t = body_curve_smoothstep(raw_body_t);
                let (grain_fade, g_cur, dg_dy) = if raw_h >= 6 && depth_from_crest < 8.4 {
                    let g0 = col_grain.sample(dist_from_base as u64);
                    let g1 = col_grain.sample(dist_from_base as u64 + 1);
                    let gf = 1.0 - smoothstep_f32((depth_from_crest - 1.2) / 7.2);
                    (gf, g0, (g0 - g1) * 0.36 * gf)
                } else {
                    (0.0, 0.0, 0.0)
                };
                let nx = nx_macro + g_cur * 0.14 * grain_fade;
                let ny = ny_macro + dg_dy;
                let nz = (1.0 - nx * nx - ny * ny).max(0.16).sqrt();
                let raw_ndotl = nx * LIGHT_X + ny * LIGHT_Y + nz * LIGHT_Z;
                let ndotl = raw_ndotl.clamp(0.0, 1.0);
                let sss = ((raw_ndotl + 0.52) / 1.52).clamp(0.0, 1.0);
                let shade_t = (body_t * 0.74 + (1.0 - sss) * 0.34).clamp(0.0, 1.0);

                let mut rgb = lerp_rgb_f32(upper, lower, shade_t);
                let lit_lift = (ndotl - 0.52).max(0.0) * 0.36;
                if lit_lift > 0.0 {
                    rgb = lerp_rgb_f32(rgb, crest, lit_lift);
                }
                if slope_lit > 0.0 {
                    rgb = lerp_rgb_f32(rgb, crest, slope_lit * 0.14);
                } else if slope_lit < 0.0 {
                    rgb = lerp_rgb_f32(rgb, lower, (-slope_lit) * 0.16);
                }
                if grain_fade > 0.0 {
                    rgb = apply_snow_grain(rgb, g_cur, 7.5 * grain_fade);
                }
                let r = rgb[0].round().clamp(0.0, 255.0) as u8;
                let g = rgb[1].round().clamp(0.0, 255.0) as u8;
                let b = rgb[2].round().clamp(0.0, 255.0) as u8;
                let offset = (ly as usize) * target.stride + col_x_byte;
                blend_premul_bgra(&mut target.bytes[offset..offset + 4], b, g, r, 248);
                continue;
            }

            let crest_t = smoothstep_f32((depth_from_crest - 0.5) / 1.4);
            let raw_body_t = ((depth_from_crest - 1.5) * inv_body_span).clamp(0.0, 1.0);
            let body_t = body_curve_smoothstep(raw_body_t);
            let has_grain = raw_h >= 6 && (depth_from_crest < 8.4 || dist_from_base <= 3);
            let (grain_fade, g_cur, dg_dy) = if has_grain {
                let g0 = col_grain.sample(dist_from_base as u64);
                let g1 = col_grain.sample(dist_from_base as u64 + 1);
                let gf = if depth_from_crest < 8.4 {
                    1.0 - smoothstep_f32((depth_from_crest - 1.2) / 7.2)
                } else {
                    0.45
                };
                (gf, g0, (g0 - g1) * 0.36 * gf)
            } else {
                (0.0, 0.0, 0.0)
            };
            let nx = nx_macro + g_cur * 0.14 * grain_fade;
            let ny = ny_macro + dg_dy;
            let nz = (1.0 - nx * nx - ny * ny).max(0.16).sqrt();
            let raw_ndotl = nx * LIGHT_X + ny * LIGHT_Y + nz * LIGHT_Z;
            let ndotl = raw_ndotl.clamp(0.0, 1.0);
            let sss = ((raw_ndotl + 0.52) / 1.52).clamp(0.0, 1.0);
            let shade_t = (body_t * 0.74 + (1.0 - sss) * 0.34).clamp(0.0, 1.0);

            let body_rgb = lerp_rgb_f32(upper, lower, shade_t);
            let mut rgb = lerp_rgb_f32(crest, body_rgb, crest_t);
            if depth_from_crest < 0.72 {
                let rim_strength = (1.0 - depth_from_crest / 0.72).clamp(0.0, 1.0) * 0.72;
                rgb = lerp_rgb_f32(rgb, rim, rim_strength);
            }

            let raw_contact = if dist_from_base == 1 {
                contact1_base
            } else if dist_from_base == 2 {
                contact2_base
            } else if dist_from_base == 3 && smooth_h >= 6.0 {
                0.14
            } else {
                0.0
            };
            let thickness_fade = ((smooth_h - 1.5) / 5.5).clamp(0.35, 1.0);
            let contact_weight = raw_contact * thickness_fade;
            let lit_lift = (ndotl - 0.52).max(0.0) * 0.32 * (1.0 - contact_weight * 0.7);
            if lit_lift > 0.0 && depth_from_crest >= 0.72 {
                rgb = lerp_rgb_f32(rgb, crest, lit_lift);
            }
            if slope_lit > 0.0 {
                rgb = lerp_rgb_f32(rgb, crest, slope_lit * 0.14 * (1.0 - contact_weight * 0.7));
            } else if slope_lit < 0.0 {
                rgb = lerp_rgb_f32(
                    rgb,
                    lower,
                    (-slope_lit) * 0.16 * (1.0 - contact_weight * 0.5),
                );
            }
            if contact_weight > 0.0 {
                rgb = lerp_rgb_f32(rgb, base, contact_weight);
            }
            if has_grain {
                let crest_amp = if depth_from_crest < 8.4 {
                    7.0 * grain_fade
                } else {
                    0.0
                };
                let base_amp = if dist_from_base <= 3 { 4.2 } else { 0.0 };
                rgb = apply_snow_grain(rgb, g_cur, crest_amp.max(base_amp));
            }

            let mut base_alpha = if depth_from_crest < 1.0 {
                236.0_f32
            } else if dist_from_base == 1 {
                244.0_f32
            } else {
                248.0_f32
            };

            if raw_h >= 6
                && depth_from_crest <= 1.8
                && cov >= 0.55
                && let Some((sparkle_a, variant)) =
                    crystal_sparkle(drift.owner.0, col_idx as u64, dist_from_base as u64)
            {
                let glint_target = if variant {
                    sparkle_a_rgb
                } else {
                    sparkle_b_rgb
                };
                let glint_strength = (0.55 + 0.45 * ndotl).clamp(0.45, 1.0);
                rgb = lerp_rgb_f32(rgb, glint_target, glint_strength);
                base_alpha = f32::from(sparkle_a);
            }

            let alpha = (base_alpha * cov).round().clamp(0.0, 255.0) as u8;
            if alpha == 0 {
                continue;
            }

            let r = rgb[0].round().clamp(0.0, 255.0) as u8;
            let g = rgb[1].round().clamp(0.0, 255.0) as u8;
            let b = rgb[2].round().clamp(0.0, 255.0) as u8;

            let offset = (ly as usize) * target.stride + col_x_byte;
            blend_premul_bgra(&mut target.bytes[offset..offset + 4], b, g, r, alpha);
        }
    }
}

/// Renders a softly scalloped snow overhang lip and subtle bezel contact shadow draping
/// strictly within `[y, y + OVERHANG_MAX_DROP)` below thick snowbanks.
pub fn draw_drift_bezel_overhang_with_theme(
    drift: &DriftSegment,
    heights: &[u8],
    theme: WinterTheme,
    target: &mut BgraTarget<'_>,
) {
    draw_drift_bezel_overhang_clamped(drift, heights, theme, OVERHANG_MAX_DROP as u8, target);
}

/// Renders a softly scalloped snow overhang lip clamped vertically to `max_drop` pixels below
/// `drift.y` (avoiding higher-z foreground overlaps and vertically stacked monitor seams).
pub fn draw_drift_bezel_overhang_clamped(
    drift: &DriftSegment,
    heights: &[u8],
    theme: WinterTheme,
    max_drop: u8,
    target: &mut BgraTarget<'_>,
) {
    let drop_limit = i64::from(max_drop).min(OVERHANG_MAX_DROP);
    if drop_limit <= 0 || heights.len() < OVERHANG_MIN_SEGMENT_LEN {
        return;
    }
    let Some((target_w, target_h)) = validate_target(target) else {
        return;
    };

    let screen_left = i64::from(target.screen.left);
    let screen_top = i64::from(target.screen.top);

    let seg_x0 = i64::from(drift.x0);
    let seg_x1 = seg_x0.saturating_add(heights.len() as i64);
    let local_x0 = (seg_x0 - screen_left).clamp(0, target_w) as i32;
    let local_x1 = (seg_x1 - screen_left).clamp(0, target_w) as i32;
    if local_x1 <= local_x0 {
        return;
    }

    let base_y = i64::from(drift.y) - screen_top;
    // Require base_y >= 0 so bottom-edge ledges from an upper monitor never bleed across vertical seams.
    if base_y < 0 || base_y >= target_h {
        return;
    }

    let palette = drift_palette(theme);
    let shadow_rgb = if matches!(theme, WinterTheme::ClassicFrost) {
        [34.0, 40.0, 48.0]
    } else {
        let base_lum =
            0.2126 * palette.base[0] + 0.7152 * palette.base[1] + 0.0722 * palette.base[2];
        let scaled = [
            palette.base[0] * 0.28,
            palette.base[1] * 0.28,
            palette.base[2] * 0.28,
        ];
        let gray = base_lum * 0.24;
        lerp_rgb(scaled, [gray, gray, gray], 0.65)
    };
    let owner_phase = (drift.owner.0.wrapping_mul(2_654_435_761) & 0xFFFF) as f64 * 0.01;
    let last_col = heights.len() - 1;
    let max_lip_drop = ((drop_limit as f64) - 2.2).clamp(0.4, 2.8);

    for lx in local_x0..local_x1 {
        let world_x = i64::from(lx) + screen_left;
        let col_idx = (world_x - seg_x0) as usize;
        let raw_h = heights[col_idx];
        if raw_h < OVERHANG_MIN_HEIGHT {
            continue;
        }

        let end_dist = col_idx.min(last_col - col_idx) as f64;
        let mut edge_fade = (end_dist / 4.0).clamp(0.0, 1.0);
        for delta in 1usize..=3 {
            let left_h = col_idx.checked_sub(delta).map_or(0, |idx| heights[idx]);
            let right_h = if col_idx + delta <= last_col {
                heights[col_idx + delta]
            } else {
                0
            };
            if left_h.min(right_h) < 4 {
                edge_fade = edge_fade.min(f64::from(delta as u32 - 1) / 3.0);
            }
        }
        if edge_fade <= 0.0 {
            continue;
        }

        let x_f = col_idx as f64;
        let scallop = (0.54
            + 0.23 * (x_f * 0.055 + owner_phase).sin()
            + 0.14 * (x_f * 0.105 - owner_phase * 1.7).cos()
            + 0.09 * (x_f * 0.21 + owner_phase * 2.3).sin())
        .clamp(0.05, 1.0);
        let height_factor = ((f64::from(raw_h) - 6.0) / 10.0).clamp(0.0, 1.0);
        let drop_f = ((0.65 + 2.15 * scallop) * height_factor * edge_fade).clamp(0.0, max_lip_drop);
        let shadow_reach = (1.3 + 2.3 * height_factor)
            .min((drop_limit as f64) - drop_f + 0.4)
            .max(0.0);
        if drop_f <= 0.0 && shadow_reach <= 0.0 {
            continue;
        }

        let col_x_byte = (lx as usize) * 4;
        for dy_off in 0..drop_limit {
            let ly = base_y + dy_off;
            if ly < 0 || ly >= target_h {
                continue;
            }
            let row_top = dy_off as f64;
            let lip_cov = (drop_f - row_top).clamp(0.0, 1.0);
            let offset = (ly as usize) * target.stride + col_x_byte;

            // Precompose shadow and lip over transparent black before a single source-over
            // blend onto `target` so direct and cached overhang paths match bit-for-bit.
            let mut px = [0u8; 4];
            if lip_cov < 1.0 && shadow_reach > 0.0 {
                let row_mid = row_top + 0.5;
                let shadow_dist = (row_mid - drop_f).max(0.0);
                if shadow_dist < shadow_reach {
                    let norm = 1.0 - shadow_dist / shadow_reach;
                    let penumbra = norm * norm;
                    let crevice = if shadow_dist < 1.0 {
                        0.32 * (1.0 - shadow_dist)
                    } else {
                        0.0
                    };
                    let shadow_cov = (1.0 - lip_cov) * (penumbra + crevice).min(1.0);
                    let shadow_a = (88.0 * shadow_cov * height_factor * edge_fade)
                        .round()
                        .clamp(0.0, 255.0) as u8;
                    if shadow_a > 0 {
                        let sr = shadow_rgb[0].round().clamp(0.0, 255.0) as u8;
                        let sg = shadow_rgb[1].round().clamp(0.0, 255.0) as u8;
                        let sb = shadow_rgb[2].round().clamp(0.0, 255.0) as u8;
                        blend_premul_bgra(&mut px, sb, sg, sr, shadow_a);
                    }
                }
            }

            if lip_cov > 0.0 {
                let t = ((row_top + 0.5) / drop_f.max(0.5)).clamp(0.0, 1.0);
                let base_lip = if t < 0.45 {
                    lerp_rgb(palette.crest, palette.upper, t / 0.45)
                } else {
                    lerp_rgb(palette.upper, palette.lower, (t - 0.45) / 0.55)
                };
                let grain =
                    f64::from(snow_grain_value(drift.owner.0, col_idx as i64, -dy_off - 1)) * 5.0;
                let lip_rgb = [
                    base_lip[0] + grain * 0.6,
                    base_lip[1] + grain * 0.45,
                    base_lip[2] + grain * 0.25,
                ];
                let lip_a = ((236.0 - 40.0 * t) * lip_cov).round().clamp(0.0, 255.0) as u8;
                if lip_a > 0 {
                    let lr = lip_rgb[0].round().clamp(0.0, 255.0) as u8;
                    let lg = lip_rgb[1].round().clamp(0.0, 255.0) as u8;
                    let lb = lip_rgb[2].round().clamp(0.0, 255.0) as u8;
                    blend_premul_bgra(&mut px, lb, lg, lr, lip_a);
                }
            }

            if px[3] > 0 {
                crate::blend_premul_src_over_bgra(
                    &mut target.bytes[offset..offset + 4],
                    px[0],
                    px[1],
                    px[2],
                    px[3],
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::draw_sculpted_drift;
    use wf_core::{BgraTarget, DriftSegment, Rect, WindowId};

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
    fn sculpted_drift_respects_strict_zero_alpha_outside_occlusion_bounds() {
        let screen = Rect::new(0, 0, 120, 80);
        let stride = 120 * 4;
        let mut bytes = vec![0u8; 80 * stride];

        // Simulate foreground-clamped contour: zeros on left, height 1 in middle, height 10 on right.
        let mut heights = vec![0u8; 20];
        heights.extend(std::iter::repeat_n(1u8, 30));
        heights.extend(std::iter::repeat_n(10u8, 30));
        heights.extend(std::iter::repeat_n(0u8, 10));

        let drift = DriftSegment {
            owner: WindowId(1),
            x0: 15,
            y: 60,
            contour_start: 0,
            contour_len: heights.len() as u32,
        };

        draw_sculpted_drift(
            &drift,
            &heights,
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut bytes,
            },
        );

        assert_premul_invariant(&bytes);

        // Verify every column strictly paints zero alpha outside [y - heights[i], y).
        for y in 0..80i32 {
            for x in 0..120i32 {
                let a = bytes[(y as usize) * stride + (x as usize) * 4 + 3];
                let allowed = if x >= drift.x0 && x < drift.x0 + heights.len() as i32 {
                    let h = i32::from(heights[(x - drift.x0) as usize]);
                    h > 0 && y >= drift.y - h && y < drift.y
                } else {
                    false
                };
                if !allowed {
                    assert_eq!(a, 0, "unexpected non-zero alpha {a} at ({x}, {y})");
                }
            }
        }

        // Middle 1px strip and right 10px pillow are visibly drawn.
        assert!(bytes[59 * stride + 45 * 4 + 3] > 0);
        assert!(bytes[55 * stride + 80 * 4 + 3] > 0);
    }

    #[test]
    fn subpixel_smoothing_softens_step_crest_without_exceeding_raw_height() {
        let screen = Rect::new(0, 0, 32, 32);
        let stride = 32 * 4;
        let mut bytes = vec![0u8; 32 * stride];

        // Step from 2 -> 6 -> 6: column i=1 has raw=6, smoothed = 0.2*2 + 0.6*6 + 0.2*6 = 5.2.
        let heights = [2u8, 6, 6];
        let drift = DriftSegment {
            owner: WindowId(2),
            x0: 10,
            y: 20,
            contour_start: 0,
            contour_len: heights.len() as u32,
        };

        draw_sculpted_drift(
            &drift,
            &heights,
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut bytes,
            },
        );

        assert_premul_invariant(&bytes);
        // Column x=11 has raw_h=6 -> [14, 20) allowed, smoothed=5.2 -> top row 14 has soft fractional alpha.
        let top_a = bytes[14 * stride + 11 * 4 + 3];
        let body_a = bytes[16 * stride + 11 * 4 + 3];
        assert!(
            top_a > 0 && top_a < body_a,
            "expected anti-aliased fractional top crest alpha (top={top_a}, body={body_a})"
        );
        // Row 13 above raw_h=6 remains strictly transparent.
        assert_eq!(bytes[13 * stride + 11 * 4 + 3], 0);
    }

    #[test]
    fn shading_transitions_from_white_crest_to_cool_winter_blue_base() {
        let screen = Rect::new(0, 0, 48, 48);
        let stride = 48 * 4;
        let mut bytes = vec![0u8; 48 * stride];

        let heights = [14u8; 24];
        let drift = DriftSegment {
            owner: WindowId(3),
            x0: 12,
            y: 36,
            contour_start: 0,
            contour_len: heights.len() as u32,
        };

        draw_sculpted_drift(
            &drift,
            &heights,
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut bytes,
            },
        );

        assert_premul_invariant(&bytes);
        let x = 20usize;
        let crest = &bytes[22 * stride + x * 4..22 * stride + x * 4 + 4];
        let base = &bytes[35 * stride + x * 4..35 * stride + x * 4 + 4];
        // Unpremultiply or compare red channel directly: crest is bright neutral white, base is cooler blue (b > g > r).
        assert!(
            crest[2] > base[2],
            "expected crest red ({}) > base red ({})",
            crest[2],
            base[2]
        );
        assert!(
            base[0] > base[1] && base[1] > base[2],
            "expected cool winter-blue base (B={} > G={} > R={})",
            base[0],
            base[1],
            base[2]
        );
    }

    #[test]
    fn extreme_bounds_and_row_padding_remain_safe() {
        let screen = Rect::new(-500, -500, -468, -468); // 32x32
        let stride = 32 * 4 + 16;
        let mut bytes = vec![0x5Au8; 32 * stride];
        for y in 0..32 {
            let start = y * stride;
            bytes[start..start + 32 * 4].fill(0);
        }

        let heights = [12u8; 20];
        let clipped = DriftSegment {
            owner: WindowId(4),
            x0: -510,
            y: -492,
            contour_start: 0,
            contour_len: heights.len() as u32,
        };
        let extreme_min = DriftSegment {
            owner: WindowId(5),
            x0: i32::MIN,
            y: i32::MIN,
            contour_start: 0,
            contour_len: heights.len() as u32,
        };
        let extreme_max = DriftSegment {
            owner: WindowId(6),
            x0: i32::MAX - 5,
            y: i32::MAX,
            contour_start: 0,
            contour_len: heights.len() as u32,
        };

        for seg in [&clipped, &extreme_min, &extreme_max] {
            draw_sculpted_drift(
                seg,
                &heights,
                &mut BgraTarget {
                    screen,
                    stride,
                    bytes: &mut bytes,
                },
            );
        }

        for y in 0..32 {
            let pad_start = y * stride + 32 * 4;
            assert!(bytes[pad_start..pad_start + 16].iter().all(|&b| b == 0x5A));
            assert_premul_invariant(&bytes[y * stride..pad_start]);
        }

        // Invalid undersized buffer fails closed without panic.
        let mut tiny = [0xEEu8; 8];
        draw_sculpted_drift(
            &clipped,
            &heights,
            &mut BgraTarget {
                screen: Rect::new(0, 0, 8, 8),
                stride: 32,
                bytes: &mut tiny,
            },
        );
        assert_eq!(tiny, [0xEE; 8]);
    }

    #[test]
    fn thicker_crests_produce_deterministic_sparkle_highlights() {
        let screen = Rect::new(0, 0, 128, 32);
        let stride = 128 * 4;
        let thick_heights = [10u8; 128];
        let thin_heights = [4u8; 128];

        let drift_thick = DriftSegment {
            owner: WindowId(7),
            x0: 0,
            y: 24,
            contour_start: 0,
            contour_len: thick_heights.len() as u32,
        };
        let drift_thin = DriftSegment {
            contour_len: thin_heights.len() as u32,
            ..drift_thick
        };

        let mut thick_a = vec![0u8; 32 * stride];
        let mut thick_b = vec![0u8; 32 * stride];
        let mut thin = vec![0u8; 32 * stride];

        draw_sculpted_drift(
            &drift_thick,
            &thick_heights,
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut thick_a,
            },
        );
        draw_sculpted_drift(
            &drift_thick,
            &thick_heights,
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut thick_b,
            },
        );
        draw_sculpted_drift(
            &drift_thin,
            &thin_heights,
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut thin,
            },
        );

        assert_eq!(thick_a, thick_b);
        assert_premul_invariant(&thick_a);
        assert_premul_invariant(&thin);

        let thick_crest_sparkles = (0..128)
            .filter(|&x| thick_a[14 * stride + x * 4 + 3] >= 252)
            .count();
        let thin_crest_sparkles = (0..128)
            .filter(|&x| thin[20 * stride + x * 4 + 3] >= 252)
            .count();

        assert!(
            thick_crest_sparkles > 0,
            "expected deterministic sparkle glints on thick drift crest"
        );
        assert_eq!(
            thin_crest_sparkles, 0,
            "thin drift crest (h < 6) must not trigger sparkle highlights"
        );
    }

    #[test]
    fn all_winter_themes_tint_drift_and_preserve_premul() {
        use super::draw_sculpted_drift_with_theme;
        use wf_core::WinterTheme;

        let screen = Rect::new(0, 0, 96, 32);
        let stride = 96 * 4;
        let heights = [12u8; 80];
        let drift = DriftSegment {
            owner: WindowId(8),
            x0: 8,
            y: 24,
            contour_start: 0,
            contour_len: heights.len() as u32,
        };

        let mut renders = Vec::with_capacity(WinterTheme::ALL.len());
        for theme in WinterTheme::ALL {
            let mut bytes = vec![0u8; 32 * stride];
            draw_sculpted_drift_with_theme(
                &drift,
                &heights,
                theme,
                &mut BgraTarget {
                    screen,
                    stride,
                    bytes: &mut bytes,
                },
            );
            assert_premul_invariant(&bytes);
            assert!(bytes[23 * stride + 40 * 4 + 3] > 0);
            renders.push(bytes);
        }

        for i in 0..renders.len() {
            for j in (i + 1)..renders.len() {
                assert_ne!(
                    renders[i],
                    renders[j],
                    "drift themes {:?} and {:?} must be visually distinct",
                    WinterTheme::ALL[i],
                    WinterTheme::ALL[j]
                );
            }
        }
    }

    #[test]
    fn drift_sparkles_stay_anchored_when_window_translates() {
        let screen = Rect::new(0, 0, 96, 64);
        let stride = 96 * 4;
        let heights = [12u8; 40];

        let drift_a = DriftSegment {
            owner: WindowId(17),
            x0: 10,
            y: 30,
            contour_start: 0,
            contour_len: heights.len() as u32,
        };
        let drift_b = DriftSegment {
            x0: 27,
            y: 41,
            ..drift_a
        };

        let mut buf_a = vec![0u8; 64 * stride];
        let mut buf_b = vec![0u8; 64 * stride];

        draw_sculpted_drift(
            &drift_a,
            &heights,
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut buf_a,
            },
        );
        draw_sculpted_drift(
            &drift_b,
            &heights,
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut buf_b,
            },
        );

        for dy in 0..12usize {
            for dx in 0..40usize {
                let off_a = (18 + dy) * stride + (10 + dx) * 4;
                let off_b = (29 + dy) * stride + (27 + dx) * 4;
                assert_eq!(
                    buf_a[off_a..off_a + 4],
                    buf_b[off_b..off_b + 4],
                    "drift pixel mismatch after translation at local ({dx}, {dy})"
                );
            }
        }
    }

    #[test]
    fn bezel_overhang_drapes_thick_banks_and_respects_bounds_and_premul() {
        use super::{
            OVERHANG_MAX_DROP, OVERHANG_MIN_HEIGHT, OVERHANG_MIN_SEGMENT_LEN,
            draw_drift_bezel_overhang_with_theme,
        };
        use wf_core::WinterTheme;

        let screen = Rect::new(0, 0, 80, 48);
        let stride = 80 * 4;

        let thick_heights = vec![OVERHANG_MIN_HEIGHT + 4; OVERHANG_MIN_SEGMENT_LEN + 20];
        let drift = DriftSegment {
            owner: WindowId(21),
            x0: 12,
            y: 24,
            contour_start: 0,
            contour_len: thick_heights.len() as u32,
        };
        let mut thick_buf = vec![0u8; 48 * stride];
        draw_drift_bezel_overhang_with_theme(
            &drift,
            &thick_heights,
            WinterTheme::ClassicFrost,
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut thick_buf,
            },
        );
        assert_premul_invariant(&thick_buf);

        let mut overhang_pixels = 0usize;
        for y in 0..48i32 {
            for x in 0..80i32 {
                let a = thick_buf[(y as usize) * stride + (x as usize) * 4 + 3];
                if y >= drift.y && y < drift.y + OVERHANG_MAX_DROP as i32 {
                    if a > 0 {
                        overhang_pixels += 1;
                    }
                } else {
                    assert_eq!(a, 0, "unexpected overhang alpha outside drop at ({x}, {y})");
                }
            }
        }
        assert!(overhang_pixels > 0, "expected visible bezel overhang lip");

        let narrow_heights = [12u8; OVERHANG_MIN_SEGMENT_LEN - 1];
        let thin_heights = [OVERHANG_MIN_HEIGHT - 1; OVERHANG_MIN_SEGMENT_LEN + 10];
        for (h_slice, label) in [(&narrow_heights[..], "narrow"), (&thin_heights[..], "thin")] {
            let mut buf = vec![0u8; 48 * stride];
            draw_drift_bezel_overhang_with_theme(
                &DriftSegment {
                    contour_len: h_slice.len() as u32,
                    ..drift
                },
                h_slice,
                WinterTheme::ClassicFrost,
                &mut BgraTarget {
                    screen,
                    stride,
                    bytes: &mut buf,
                },
            );
            assert!(
                buf.iter().all(|&b| b == 0),
                "expected zero overhang writes for {label} segment"
            );
        }
    }

    #[test]
    fn overhang_never_bleeds_across_vertical_monitor_seam() {
        use super::{
            OVERHANG_MIN_HEIGHT, OVERHANG_MIN_SEGMENT_LEN, draw_drift_bezel_overhang_with_theme,
        };
        use wf_core::WinterTheme;

        let upper_bottom_heights = [OVERHANG_MIN_HEIGHT + 4; OVERHANG_MIN_SEGMENT_LEN + 20];
        let drift = DriftSegment {
            owner: WindowId(99),
            x0: 10,
            y: 1079, // bottom ledge of upper [0, 0, 1920, 1080] monitor
            contour_start: 0,
            contour_len: upper_bottom_heights.len() as u32,
        };
        let lower_monitor = Rect::new(0, 1080, 120, 1160);
        let stride = 120 * 4;
        let mut lower_buf = vec![0u8; 80 * stride];
        draw_drift_bezel_overhang_with_theme(
            &drift,
            &upper_bottom_heights,
            WinterTheme::ClassicFrost,
            &mut BgraTarget {
                screen: lower_monitor,
                stride,
                bytes: &mut lower_buf,
            },
        );
        assert!(
            lower_buf.iter().all(|&b| b == 0),
            "upper monitor bottom ledge overhang must not paint into lower stacked monitor"
        );
    }

    #[test]
    fn sculpted_drift_and_overhang_remain_legible_on_white_and_win11_light_titlebar() {
        use super::{
            OVERHANG_MAX_DROP, draw_drift_bezel_overhang_with_theme, draw_sculpted_drift_with_theme,
        };
        use wf_core::WinterTheme;

        let screen = Rect::new(0, 0, 80, 48);
        let stride = 80 * 4;
        let heights = vec![12u8; 48];
        let drift = DriftSegment {
            owner: WindowId(31),
            x0: 16,
            y: 28,
            contour_start: 0,
            contour_len: heights.len() as u32,
        };

        let mut overlay = vec![0u8; 48 * stride];
        draw_sculpted_drift_with_theme(
            &drift,
            &heights,
            WinterTheme::ClassicFrost,
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut overlay,
            },
        );
        draw_drift_bezel_overhang_with_theme(
            &drift,
            &heights,
            WinterTheme::ClassicFrost,
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut overlay,
            },
        );
        assert_premul_invariant(&overlay);

        let composite_red = |x: i32, y: i32, bg: u8| -> u8 {
            let off = (y as usize) * stride + (x as usize) * 4;
            let r_premul = overlay[off + 2];
            let a = overlay[off + 3];
            let bg_contrib = (u16::from(bg) * u16::from(255u8.saturating_sub(a)) + 127) / 255;
            u16::from(r_premul).saturating_add(bg_contrib).min(255) as u8
        };

        let sample_x = 40;
        let crest_r_white = composite_red(sample_x, drift.y - 12, 255);
        assert!(
            crest_r_white < 242,
            "expected frosted upper rim contrast on #FFFFFF, got R={crest_r_white}"
        );

        let body_r_titlebar = composite_red(sample_x, drift.y - 4, 243);
        assert!(
            body_r_titlebar < 220,
            "expected lower bank contrast on #F3F3F3 titlebar, got R={body_r_titlebar}"
        );

        let base_r_titlebar = composite_red(sample_x, drift.y - 1, 243);
        assert!(
            base_r_titlebar < 160,
            "expected grounded base contact row on #F3F3F3 titlebar, got R={base_r_titlebar}"
        );

        let min_overhang_r_titlebar = (drift.y..drift.y + OVERHANG_MAX_DROP as i32)
            .map(|y| composite_red(sample_x, y, 243))
            .min()
            .unwrap_or(255);
        assert!(
            min_overhang_r_titlebar < 238,
            "expected legible overhang/shadow contrast on #F3F3F3 titlebar, got min R={min_overhang_r_titlebar}"
        );
    }

    #[test]
    fn constant_staircase_ramp_has_smooth_horizontal_luminance_without_barcode_stripes() {
        use super::draw_sculpted_drift_with_theme;
        use wf_core::WinterTheme;

        let screen = Rect::new(0, 0, 60, 40);
        let stride = 60 * 4;
        let heights: Vec<u8> = (0..60).map(|i| 10 + (i / 3) as u8).collect();
        let drift = DriftSegment {
            owner: WindowId(77),
            x0: 0,
            y: 36,
            contour_start: 0,
            contour_len: heights.len() as u32,
        };
        let mut overlay = vec![0u8; 40 * stride];
        draw_sculpted_drift_with_theme(
            &drift,
            &heights,
            WinterTheme::ClassicFrost,
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut overlay,
            },
        );
        assert_premul_invariant(&overlay);

        let y = (drift.y - 6) as usize;
        let lumas: Vec<i16> = (12..48usize)
            .map(|x| {
                let off = y * stride + x * 4;
                let b = f32::from(overlay[off]);
                let g = f32::from(overlay[off + 1]);
                let r = f32::from(overlay[off + 2]);
                (0.2126 * r + 0.7152 * g + 0.0722 * b).round() as i16
            })
            .collect();

        let max_adj_delta = lumas
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .max()
            .unwrap_or(0);
        assert!(
            max_adj_delta <= 3,
            "expected smooth staircase luminance without vertical barcode stripes, max_adj_delta={max_adj_delta}, lumas={lumas:?}"
        );

        let mut prev_nonzero_sign: i16 = 0;
        let mut reversals = 0usize;
        for w in lumas.windows(2) {
            let s = (w[1] - w[0]).signum();
            if s != 0 {
                if prev_nonzero_sign != 0 && s != prev_nonzero_sign {
                    reversals += 1;
                }
                prev_nonzero_sign = s;
            }
        }
        assert!(
            reversals <= 2,
            "expected zero sawtooth staircase sign-flipping across interior columns, reversals={reversals}, lumas={lumas:?}"
        );
    }

    #[test]
    fn tall_window_corner_drift_rounds_open_shoulders_without_exceeding_raw_height() {
        use super::draw_sculpted_drift_with_theme;
        use wf_core::WinterTheme;

        let screen = Rect::new(0, 0, 80, 48);
        let stride = 80 * 4;
        let heights = [24u8; 48];
        let drift = DriftSegment {
            owner: WindowId(88),
            x0: 16,
            y: 44,
            contour_start: 0,
            contour_len: heights.len() as u32,
        };
        let mut overlay = vec![0u8; 48 * stride];
        draw_sculpted_drift_with_theme(
            &drift,
            &heights,
            WinterTheme::ClassicFrost,
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut overlay,
            },
        );
        assert_premul_invariant(&overlay);

        // Strictly zero alpha above raw height = 24 (rows 0..20) and below baseline y = 44.
        for y in 0..20 {
            for x in 16..64 {
                assert_eq!(overlay[y * stride + x * 4 + 3], 0);
            }
        }

        let top_painted_row = |x: usize| -> usize {
            (0..44usize)
                .find(|&y| overlay[y * stride + x * 4 + 3] > 0)
                .unwrap_or(44)
        };
        // Corners (x=16, x=63) round down visibly lower than the interior crest (x=40).
        let left_corner_top = top_painted_row(16);
        let center_top = top_painted_row(40);
        let right_corner_top = top_painted_row(63);
        assert!(
            left_corner_top >= center_top + 6 && right_corner_top >= center_top + 6,
            "expected rounded snowbank corners lower than interior crest: left={left_corner_top}, center={center_top}, right={right_corner_top}"
        );
    }

    #[test]
    fn sunlit_upper_snowbank_has_anchored_powdery_snow_grain() {
        use super::draw_sculpted_drift_with_theme;
        use wf_core::WinterTheme;

        let screen = Rect::new(0, 0, 96, 48);
        let stride = 96 * 4;
        let heights = [16u8; 40];
        let drift_a = DriftSegment {
            owner: WindowId(123),
            x0: 12,
            y: 36,
            contour_start: 0,
            contour_len: heights.len() as u32,
        };
        let drift_b = DriftSegment {
            x0: 31,
            y: 42,
            ..drift_a
        };

        let mut buf_a = vec![0u8; 48 * stride];
        let mut buf_b = vec![0u8; 48 * stride];
        draw_sculpted_drift_with_theme(
            &drift_a,
            &heights,
            WinterTheme::ClassicFrost,
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut buf_a,
            },
        );
        draw_sculpted_drift_with_theme(
            &drift_b,
            &heights,
            WinterTheme::ClassicFrost,
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut buf_b,
            },
        );
        assert_premul_invariant(&buf_a);
        assert_premul_invariant(&buf_b);

        // Sunlit interior band (depth ~ 3px below crest) shows genuine granular texture across X
        // while staying bit-identical when the host window translates.
        let mut min_r = u8::MAX;
        let mut max_r = 0u8;
        let row_offset_from_top = 3usize;
        for dx in 6..34usize {
            let off_a = (20 + row_offset_from_top) * stride + (12 + dx) * 4;
            let off_b = (26 + row_offset_from_top) * stride + (31 + dx) * 4;
            assert_eq!(buf_a[off_a..off_a + 4], buf_b[off_b..off_b + 4]);
            let r = buf_a[off_a + 2];
            min_r = min_r.min(r);
            max_r = max_r.max(r);
        }
        assert!(
            max_r - min_r >= 4,
            "expected powdery snow-grain luminance variation across sunlit crown, got {min_r}..={max_r}"
        );
    }

    #[test]
    fn column_snow_grain_matches_reference_snow_grain_value() {
        use super::{ColumnSnowGrain, snow_grain_value};

        for owner in [0u64, 1, 123, 0xDEAD_BEEF_CAFE_BABEu64] {
            for x in 0..32usize {
                let col_grain = ColumnSnowGrain::new(owner, x);
                for y in 1..32u64 {
                    let got = col_grain.sample(y);
                    let expected = snow_grain_value(owner, x as i64, y as i64);
                    assert!(
                        (got - expected).abs() < 1e-5,
                        "grain mismatch owner={owner:#x} x={x} y={y}: got={got}, expected={expected}"
                    );
                }
            }
        }
    }

    #[test]
    fn body_curve_lut_matches_powf_within_tolerance() {
        use super::{body_curve_smoothstep, smoothstep_f32};

        for i in 0..=1000 {
            let t = (i as f32) / 1000.0;
            let got = body_curve_smoothstep(t);
            let expected = smoothstep_f32(t.powf(1.42));
            assert!(
                (got - expected).abs() < 5e-5,
                "LUT mismatch at t={t}: got={got}, expected={expected}"
            );
        }
    }

    #[test]
    fn thick_mound_casts_deeper_neutral_contact_shadow_than_thin_ledge_and_preserves_25d_normals() {
        use super::{
            OVERHANG_MAX_DROP, draw_drift_bezel_overhang_with_theme, draw_sculpted_drift_with_theme,
        };
        use wf_core::WinterTheme;

        let screen = Rect::new(0, 0, 128, 64);
        let stride = 128 * 4;

        let mut thin_buf = vec![0u8; 64 * stride];
        let mut thick_buf = vec![0u8; 64 * stride];
        let thin_h = [8u8; 64];
        let thick_h = [18u8; 64];
        let drift = DriftSegment {
            owner: WindowId(91),
            x0: 32,
            y: 36,
            contour_start: 0,
            contour_len: 64,
        };

        draw_drift_bezel_overhang_with_theme(
            &drift,
            &thin_h,
            WinterTheme::ClassicFrost,
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut thin_buf,
            },
        );
        draw_drift_bezel_overhang_with_theme(
            &drift,
            &thick_h,
            WinterTheme::ClassicFrost,
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut thick_buf,
            },
        );
        assert_premul_invariant(&thin_buf);
        assert_premul_invariant(&thick_buf);

        let shadow_alpha_sum = |buf: &[u8]| -> u32 {
            (drift.y as usize..drift.y as usize + OVERHANG_MAX_DROP as usize)
                .flat_map(|y| (48..80usize).map(move |x| u32::from(buf[y * stride + x * 4 + 3])))
                .sum()
        };
        assert!(
            shadow_alpha_sum(&thick_buf) > shadow_alpha_sum(&thin_buf),
            "expected thick snowbank to cast a richer contact shadow than thin bank"
        );
        for x in 0..128 {
            assert_eq!(
                thick_buf[(drift.y as usize + OVERHANG_MAX_DROP as usize) * stride + x * 4 + 3],
                0
            );
        }

        // Mound with positive left-facing slope vs negative right-facing slope.
        let mut slope_buf = vec![0u8; 64 * stride];
        let mound: Vec<u8> = (0..64)
            .map(|i| {
                let d = (i as f32 - 31.5) / 24.0;
                (18.0 - 8.0 * d * d).round().clamp(8.0, 18.0) as u8
            })
            .collect();
        draw_sculpted_drift_with_theme(
            &drift,
            &mound,
            WinterTheme::ClassicFrost,
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut slope_buf,
            },
        );
        assert_premul_invariant(&slope_buf);
        let luma_at = |x: usize, y: usize| -> f32 {
            let off = y * stride + x * 4;
            0.2126 * f32::from(slope_buf[off + 2])
                + 0.7152 * f32::from(slope_buf[off + 1])
                + 0.0722 * f32::from(slope_buf[off])
        };
        let left_lit = luma_at(44, (drift.y - 4) as usize);
        let right_lit = luma_at(83, (drift.y - 4) as usize);
        assert!(
            left_lit > right_lit,
            "expected upper-left skylight to brighten left slope ({left_lit}) more than right slope ({right_lit})"
        );
    }
}
