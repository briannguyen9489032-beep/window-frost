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
        let target_w = target.screen.width();
        let target_h = target.screen.height();

        let local_x0 = (drift.x0 - target.screen.left).max(0);
        let local_x1 = (drift.x1 - target.screen.left).min(target_w);
        if local_x1 <= local_x0 {
            return;
        }

        let base_y = drift.y - target.screen.top;
        let max_h = i32::from(drift.height);
        let span_len = (drift.x1 - drift.x0) as f32;

        for lx in local_x0..local_x1 {
            let world_x = lx + target.screen.left;
            let u = ((world_x - drift.x0) as f32 + 0.5) / span_len;
            // Taper ends gently over up to 5 px while keeping wide spans flat-topped.
            let edge_px = ((world_x - drift.x0).min(drift.x1 - 1 - world_x) + 1) as f32;
            let shoulder = (edge_px / 5.0).clamp(0.35, 1.0);
            let col_h = (((max_h as f32) * shoulder).ceil() as i32).min(max_h);

            let y_start = (base_y - col_h).max(0);
            let y_end = base_y.min(target_h);
            if y_end <= y_start {
                continue;
            }

            let top_y = base_y - col_h;
            for ly in y_start..y_end {
                let row_from_top = (ly - top_y) as f32;
                let frac = (row_from_top / (col_h.max(1) as f32)).clamp(0.0, 1.0);
                // Crisp frosty top crest fading slightly into cool ice-blue near the window edge.
                let edge_fade = if ly == top_y { 215 } else { 242 };
                let alpha = ((edge_fade as f32) * (1.0 - 0.12 * frac)).round() as u8;
                let r = (242.0 + 13.0 * (1.0 - frac)).round() as u8;
                let g = (247.0 + 8.0 * (1.0 - frac)).round() as u8;
                let b = 255u8;
                let _ = u;

                let offset = (ly as usize) * target.stride + (lx as usize) * 4;
                blend_premul_bgra(&mut target.bytes[offset..offset + 4], b, g, r, alpha);
            }
        }
    }

    fn draw_flake(&self, flake: &Flake, target: &mut BgraTarget<'_>) {
        if flake.alpha == 0 || flake.radius <= 0.0 {
            return;
        }
        let target_w = target.screen.width();
        let target_h = target.screen.height();

        let local_cx = flake.x - target.screen.left as f32;
        let local_cy = flake.y - target.screen.top as f32;
        let r = flake.radius.max(0.5);

        let x0 = (local_cx - r).floor() as i32;
        let y0 = (local_cy - r).floor() as i32;
        let x1 = (local_cx + r).ceil() as i32;
        let y1 = (local_cy + r).ceil() as i32;

        let cx0 = x0.max(0);
        let cy0 = y0.max(0);
        let cx1 = x1.min(target_w);
        let cy1 = y1.min(target_h);
        if cx1 <= cx0 || cy1 <= cy0 {
            return;
        }

        let sprite = &self.sprites[(flake.sprite as usize) % SPRITE_COUNT];
        let inv_diam = 1.0 / (2.0 * r);

        for ly in cy0..cy1 {
            let v = ((ly as f32 + 0.5) - (local_cy - r)) * inv_diam;
            if !(0.0..1.0).contains(&v) {
                continue;
            }
            let sy = ((v * SPRITE_SIZE as f32) as usize).min(SPRITE_SIZE - 1);
            let row_offset = (ly as usize) * target.stride;

            for lx in cx0..cx1 {
                let u = ((lx as f32 + 0.5) - (local_cx - r)) * inv_diam;
                if !(0.0..1.0).contains(&u) {
                    continue;
                }
                let sx = ((u * SPRITE_SIZE as f32) as usize).min(SPRITE_SIZE - 1);
                let mask_alpha = sprite[sy * SPRITE_SIZE + sx];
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
}
