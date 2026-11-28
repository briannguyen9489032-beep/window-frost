//! Pure-Rust premultiplied BGRA software rasterizer for Window Frost.

mod sprites;

use sprites::{SPRITE_COUNT, SPRITE_SIZE, SpriteMask, build_sprites};
use wf_core::{BgraTarget, DriftSegment, Flake, Frame, Rasterizer};

/// Software rasterizer producing premultiplied BGRA pixels for layered windows.
#[derive(Debug, Clone)]
pub struct SoftwareRasterizer {
    sprites: [SpriteMask; SPRITE_COUNT],
}

impl Default for SoftwareRasterizer {
    fn default() -> Self {
        Self::new()
    }
}

impl SoftwareRasterizer {
    /// Creates a new rasterizer with precomputed procedural snowflake sprites.
    pub fn new() -> Self {
        Self {
            sprites: build_sprites(),
        }
    }

    fn draw_drift(&self, drift: &DriftSegment, target: &mut BgraTarget<'_>) {
        if drift.height == 0 || drift.x1 <= drift.x0 {
            return;
        }
        let target_w = i64::from(target.screen.width());
        let target_h = i64::from(target.screen.height());
        let screen_left = i64::from(target.screen.left);
        let screen_top = i64::from(target.screen.top);

        let local_x0 = (i64::from(drift.x0) - screen_left).clamp(0, target_w) as i32;
        let local_x1 = (i64::from(drift.x1) - screen_left).clamp(0, target_w) as i32;
        if local_x1 <= local_x0 {
            return;
        }

        let base_y = i64::from(drift.y) - screen_top;
        let col_h = i64::from(drift.height);
        let top_y = base_y - col_h;
        let y_start = top_y.clamp(0, target_h) as i32;
        let y_end = base_y.clamp(0, target_h) as i32;
        if y_end <= y_start {
            return;
        }

        for ly in y_start..y_end {
            let row_from_top = (i64::from(ly) - top_y) as f32;
            let frac = if col_h <= 1 {
                0.0
            } else {
                (row_from_top / ((col_h - 1) as f32)).clamp(0.0, 1.0)
            };

            let (r, g, b, alpha) = if i64::from(ly) == top_y {
                (255u8, 255u8, 255u8, 208u8)
            } else {
                let r = (255.0 - 31.0 * frac).round() as u8;
                let g = (255.0 - 18.0 * frac).round() as u8;
                let b = 255u8;
                let alpha = (246.0 - 14.0 * frac).round() as u8;
                (r, g, b, alpha)
            };

            let row_offset = (ly as usize) * target.stride;
            for lx in local_x0..local_x1 {
                let offset = row_offset + (lx as usize) * 4;
                blend_premul_bgra(&mut target.bytes[offset..offset + 4], b, g, r, alpha);
            }
        }
    }

    fn draw_flake(&self, flake: &Flake, target: &mut BgraTarget<'_>) {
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

        let cx0 = (local_cx - r).floor().clamp(0.0, f64::from(target_w)) as i32;
        let cy0 = (local_cy - r).floor().clamp(0.0, f64::from(target_h)) as i32;
        let cx1 = (local_cx + r).ceil().clamp(0.0, f64::from(target_w)) as i32;
        let cy1 = (local_cy + r).ceil().clamp(0.0, f64::from(target_h)) as i32;
        if cx1 <= cx0 || cy1 <= cy0 {
            return;
        }

        let sprite = &self.sprites[(flake.sprite as usize) % SPRITE_COUNT];
        let inv_diam = 1.0 / (2.0 * r);

        for ly in cy0..cy1 {
            let v = ((f64::from(ly) + 0.5) - (local_cy - r)) * inv_diam;
            if !(0.0..1.0).contains(&v) {
                continue;
            }
            let row_offset = (ly as usize) * target.stride;

            for lx in cx0..cx1 {
                let u = ((f64::from(lx) + 0.5) - (local_cx - r)) * inv_diam;
                if !(0.0..1.0).contains(&u) {
                    continue;
                }
                let mask_alpha = sample_sprite_bilinear(sprite, u as f32, v as f32);
                if mask_alpha == 0 {
                    continue;
                }

                let src_a = ((u16::from(mask_alpha) * u16::from(flake.alpha) + 127) / 255) as u8;
                if src_a == 0 {
                    continue;
                }

                let offset = row_offset + (lx as usize) * 4;
                blend_premul_bgra(&mut target.bytes[offset..offset + 4], 255, 250, 245, src_a);
            }
        }
    }
}

#[inline]
fn sample_sprite_bilinear(sprite: &SpriteMask, u: f32, v: f32) -> u8 {
    let sx = u * (SPRITE_SIZE as f32) - 0.5;
    let sy = v * (SPRITE_SIZE as f32) - 0.5;
    let x0 = sx.floor() as isize;
    let y0 = sy.floor() as isize;
    let fx = sx - (x0 as f32);
    let fy = sy - (y0 as f32);

    let sample = |x: isize, y: isize| -> f32 {
        if x < 0 || y < 0 || x >= SPRITE_SIZE as isize || y >= SPRITE_SIZE as isize {
            0.0
        } else {
            f32::from(sprite[(y as usize) * SPRITE_SIZE + (x as usize)])
        }
    };

    let c00 = sample(x0, y0);
    let c10 = sample(x0 + 1, y0);
    let c01 = sample(x0, y0 + 1);
    let c11 = sample(x0 + 1, y0 + 1);

    let top = c00 + (c10 - c00) * fx;
    let bot = c01 + (c11 - c01) * fx;
    (top + (bot - top) * fy).clamp(0.0, 255.0).round() as u8
}

impl Rasterizer for SoftwareRasterizer {
    fn draw(&mut self, frame: Frame<'_>, mut target: BgraTarget<'_>) {
        if target.screen.is_empty() {
            return;
        }
        let width = target.screen.width() as usize;
        let height = target.screen.height() as usize;
        let Some(row_bytes) = width.checked_mul(4) else {
            return;
        };
        let Some(required_bytes) = height.checked_mul(target.stride) else {
            return;
        };
        if target.stride < row_bytes || target.bytes.len() < required_bytes {
            return;
        }

        // Clear only the active pixel rows inside the target slice.
        for y in 0..height {
            let start = y * target.stride;
            target.bytes[start..start + row_bytes].fill(0);
        }

        for drift in frame.drifts {
            self.draw_drift(drift, &mut target);
        }
        for flake in frame.flakes {
            self.draw_flake(flake, &mut target);
        }
    }
}

#[inline]
fn premul_channel(channel: u8, alpha: u8) -> u8 {
    ((u16::from(channel) * u16::from(alpha) + 127) / 255) as u8
}

#[inline]
fn blend_premul_bgra(dst: &mut [u8], src_b: u8, src_g: u8, src_r: u8, src_a: u8) {
    let pb = premul_channel(src_b, src_a);
    let pg = premul_channel(src_g, src_a);
    let pr = premul_channel(src_r, src_a);

    let inv_a = 255 - u16::from(src_a);
    let out_b = (u16::from(pb) + (u16::from(dst[0]) * inv_a + 127) / 255).min(255) as u8;
    let out_g = (u16::from(pg) + (u16::from(dst[1]) * inv_a + 127) / 255).min(255) as u8;
    let out_r = (u16::from(pr) + (u16::from(dst[2]) * inv_a + 127) / 255).min(255) as u8;
    let out_a = (u16::from(src_a) + (u16::from(dst[3]) * inv_a + 127) / 255).min(255) as u8;

    dst[0] = out_b.min(out_a);
    dst[1] = out_g.min(out_a);
    dst[2] = out_r.min(out_a);
    dst[3] = out_a;
}

#[cfg(test)]
mod tests {
    use super::SoftwareRasterizer;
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

        let flake = Flake {
            x: -1870.0, // local x = 50
            y: -50.0,   // local y = 50
            radius: 4.0,
            sprite: 0,
            alpha: 255,
        };
        raster.draw(
            Frame {
                flakes: &[flake],
                drifts: &[],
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

        let drifts = [DriftSegment {
            owner: WindowId(1),
            x0: 20,
            x1: 100,
            y: 80,
            height: 12,
        }];
        let flakes = [
            Flake {
                x: 60.0,
                y: 74.0,
                radius: 5.0,
                sprite: 1,
                alpha: 210,
            },
            Flake {
                x: 40.0,
                y: 30.0,
                radius: 3.5,
                sprite: 2,
                alpha: 180,
            },
        ];
        raster.draw(
            Frame {
                flakes: &flakes,
                drifts: &drifts,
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

        let drifts = [
            DriftSegment {
                owner: WindowId(1),
                x0: -20,
                x1: 10,
                y: 6,
                height: 12, // clips top and left
            },
            DriftSegment {
                owner: WindowId(2),
                x0: 500,
                x1: 600,
                y: 20,
                height: 10, // fully off-screen
            },
        ];
        let flakes = [
            Flake {
                x: -100.0,
                y: -100.0,
                radius: 5.0,
                sprite: 3,
                alpha: 255,
            },
            Flake {
                x: 31.5,
                y: 31.5,
                radius: 4.0,
                sprite: 1,
                alpha: 255,
            },
        ];

        raster.draw(
            Frame {
                flakes: &flakes,
                drifts: &drifts,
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
            Frame {
                flakes: &[],
                drifts: &[],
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
    fn invalid_buffer_size_and_stride_overflow_fail_closed() {
        let mut raster = SoftwareRasterizer::new();

        // Exact Codex repro: 1x2 target with stride = usize::MAX / 2 + 1 and 4-byte buffer.
        let mut tiny = [0xAAu8; 4];
        raster.draw(
            Frame {
                flakes: &[],
                drifts: &[],
            },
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
            Frame {
                flakes: &[],
                drifts: &[],
            },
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
            Frame {
                flakes: &[],
                drifts: &[],
            },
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
        let drifts = [
            DriftSegment {
                owner: WindowId(1),
                x0: 40,
                x1: 80,
                y: 60,
                height: 1,
            },
            DriftSegment {
                owner: WindowId(1),
                x0: 80,
                x1: 120,
                y: 60,
                height: 10,
            },
        ];

        raster.draw(
            Frame {
                flakes: &[],
                drifts: &drifts,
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
        let drifts: Vec<DriftSegment> = heights
            .iter()
            .enumerate()
            .map(|(i, &height)| DriftSegment {
                owner: WindowId(1),
                x0: 10 + i as i32,
                x1: 11 + i as i32,
                y: 20,
                height,
            })
            .collect();

        raster.draw(
            Frame {
                flakes: &[],
                drifts: &drifts,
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
        let mid = super::sample_sprite_bilinear(&step_mask, 0.5, 0.5);
        assert!(
            (120..=136).contains(&mid),
            "expected bilinear midpoint ~128 across sharp step edge, got {mid}"
        );

        let mut raster = SoftwareRasterizer::new();
        let screen = Rect::new(0, 0, 96, 96);
        let stride = 96 * 4;
        let mut bytes = vec![0u8; 96 * stride];

        let flakes = [
            Flake {
                x: 20.35,
                y: 20.7,
                radius: 4.2,
                sprite: 0,
                alpha: 240,
            },
            Flake {
                x: 50.35,
                y: 50.7,
                radius: 4.8,
                sprite: 1,
                alpha: 240,
            },
            Flake {
                x: 75.35,
                y: 25.7,
                radius: 3.6,
                sprite: 2,
                alpha: 240,
            },
            Flake {
                x: 25.35,
                y: 75.7,
                radius: 3.2,
                sprite: 3,
                alpha: 240,
            },
        ];

        raster.draw(
            Frame {
                flakes: &flakes,
                drifts: &[],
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
                flakes: &[Flake {
                    x: 32.0,
                    y: 32.0,
                    radius: 16.0,
                    sprite: 1,
                    alpha: 255,
                }],
                drifts: &[],
            },
            BgraTarget {
                screen: sub_screen,
                stride: sub_stride,
                bytes: &mut buf_a,
            },
        );
        raster.draw(
            Frame {
                flakes: &[Flake {
                    x: 32.25,
                    y: 32.0,
                    radius: 16.0,
                    sprite: 1,
                    alpha: 255,
                }],
                drifts: &[],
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

        let drifts = [
            DriftSegment {
                owner: WindowId(1),
                x0: i32::MIN,
                x1: i32::MAX,
                y: i32::MIN,
                height: 18,
            },
            DriftSegment {
                owner: WindowId(2),
                x0: i32::MAX - 10,
                x1: i32::MAX,
                y: i32::MAX,
                height: 18,
            },
        ];
        let flakes = [
            Flake {
                x: f32::NAN,
                y: 0.0,
                radius: 4.0,
                sprite: 0,
                alpha: 255,
            },
            Flake {
                x: f32::INFINITY,
                y: f32::NEG_INFINITY,
                radius: 4.0,
                sprite: 1,
                alpha: 255,
            },
            Flake {
                x: -984.0,
                y: -984.0,
                radius: f32::INFINITY,
                sprite: 2,
                alpha: 255,
            },
        ];

        raster.draw(
            Frame {
                flakes: &flakes,
                drifts: &drifts,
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
        let flake = Flake {
            x: 180.0,
            y: 32.0,
            radius: 256.0,
            sprite: 0,
            alpha: 255,
        };
        raster.draw(
            Frame {
                flakes: &[flake],
                drifts: &[],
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
}
