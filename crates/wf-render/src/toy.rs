//! Procedural miniature winter companions: taskbar snowplow and 3-tier snowman.

use wf_core::{
    BgraTarget, Facing, SnowballState, SnowmanPose, SnowmanState, SnowplowPose, SnowplowState,
};

use crate::blend_premul_bgra;

/// Clipped premultiplied-BGRA drawing surface over a validated [`BgraTarget`].
struct Canvas<'a, 'b> {
    target: &'a mut BgraTarget<'b>,
    w: i32,
    h: i32,
    screen_left: f64,
    screen_top: f64,
    min_px: Option<f64>,
    max_px: Option<f64>,
    max_py: Option<f64>,
}

impl<'a, 'b> Canvas<'a, 'b> {
    fn new(target: &'a mut BgraTarget<'b>) -> Option<Self> {
        if target.screen.is_empty() {
            return None;
        }
        let w = target.screen.width();
        let h = target.screen.height();
        let w_usize = usize::try_from(w).ok()?;
        let h_usize = usize::try_from(h).ok()?;
        let row_bytes = w_usize.checked_mul(4)?;
        let required_bytes = h_usize.checked_mul(target.stride)?;
        if target.stride < row_bytes || target.bytes.len() < required_bytes {
            return None;
        }
        let screen_left = f64::from(target.screen.left);
        let screen_top = f64::from(target.screen.top);
        Some(Self {
            target,
            w,
            h,
            screen_left,
            screen_top,
            min_px: None,
            max_px: None,
            max_py: None,
        })
    }

    #[inline]
    fn set_x_bounds(&mut self, min_px: f64, max_px: f64) {
        self.min_px = Some(min_px);
        self.max_px = Some(max_px);
    }

    #[inline]
    fn set_max_y(&mut self, max_py: f64) {
        self.max_py = Some(max_py);
    }

    #[inline]
    fn to_local(&self, sx: f64, sy: f64) -> (f64, f64) {
        (sx - self.screen_left, sy - self.screen_top)
    }

    #[inline]
    fn clip_box(&self, x0: f64, y0: f64, x1: f64, y1: f64) -> Option<(i32, i32, i32, i32)> {
        if !x0.is_finite() || !y0.is_finite() || !x1.is_finite() || !y1.is_finite() {
            return None;
        }
        let x0_clamped = match self.min_px {
            Some(min_px) => x0.max(min_px),
            None => x0,
        };
        let x1_clamped = match self.max_px {
            Some(max_px) => x1.min(max_px),
            None => x1,
        };
        let y1_clamped = match self.max_py {
            Some(max_py) => y1.min(max_py),
            None => y1,
        };
        let lx0 = x0_clamped.floor().clamp(0.0, f64::from(self.w)) as i32;
        let ly0 = y0.floor().clamp(0.0, f64::from(self.h)) as i32;
        let lx1 = x1_clamped.ceil().clamp(0.0, f64::from(self.w)) as i32;
        let ly1 = y1_clamped.ceil().clamp(0.0, f64::from(self.h)) as i32;
        if lx1 <= lx0 || ly1 <= ly0 {
            None
        } else {
            Some((lx0, ly0, lx1, ly1))
        }
    }

    #[inline]
    fn blend(&mut self, lx: i32, ly: i32, b: u8, g: u8, r: u8, a: u8) {
        if a == 0 || lx < 0 || ly < 0 || lx >= self.w || ly >= self.h {
            return;
        }
        let px_center = f64::from(lx) + 0.5;
        if let Some(min_px) = self.min_px
            && px_center < min_px
        {
            return;
        }
        if let Some(max_px) = self.max_px
            && px_center > max_px
        {
            return;
        }
        if let Some(max_py) = self.max_py
            && f64::from(ly) + 0.5 > max_py
        {
            return;
        }
        let offset = (ly as usize) * self.target.stride + (lx as usize) * 4;
        blend_premul_bgra(&mut self.target.bytes[offset..offset + 4], b, g, r, a);
    }

    fn fill_circle_aa(&mut self, cx: f64, cy: f64, radius: f64, rgb: [u8; 3], alpha: u8) {
        if radius <= 0.0 || alpha == 0 {
            return;
        }
        let Some((x0, y0, x1, y1)) = self.clip_box(
            cx - radius - 1.0,
            cy - radius - 1.0,
            cx + radius + 1.0,
            cy + radius + 1.0,
        ) else {
            return;
        };
        let a_f = f64::from(alpha);
        for ly in y0..y1 {
            let dy = (f64::from(ly) + 0.5) - cy;
            for lx in x0..x1 {
                let dx = (f64::from(lx) + 0.5) - cx;
                let dist = (dx * dx + dy * dy).sqrt();
                let cov = (radius - dist + 0.5).clamp(0.0, 1.0);
                let src_a = (cov * a_f).clamp(0.0, 255.0).round() as u8;
                self.blend(lx, ly, rgb[2], rgb[1], rgb[0], src_a);
            }
        }
    }

    fn fill_capsule_aa(
        &mut self,
        p0: [f64; 2],
        p1: [f64; 2],
        radius: f64,
        rgb: [u8; 3],
        alpha: u8,
    ) {
        if radius <= 0.0 || alpha == 0 {
            return;
        }
        let [ax, ay] = p0;
        let [bx, by] = p1;
        let min_x = ax.min(bx) - radius - 1.0;
        let min_y = ay.min(by) - radius - 1.0;
        let max_x = ax.max(bx) + radius + 1.0;
        let max_y = ay.max(by) + radius + 1.0;
        let Some((x0, y0, x1, y1)) = self.clip_box(min_x, min_y, max_x, max_y) else {
            return;
        };

        let abx = bx - ax;
        let aby = by - ay;
        let ab_len2 = abx * abx + aby * aby;
        let a_f = f64::from(alpha);

        for ly in y0..y1 {
            let py = f64::from(ly) + 0.5;
            for lx in x0..x1 {
                let px = f64::from(lx) + 0.5;
                let t = if ab_len2 <= 1e-9 {
                    0.0
                } else {
                    (((px - ax) * abx + (py - ay) * aby) / ab_len2).clamp(0.0, 1.0)
                };
                let dx = px - (ax + abx * t);
                let dy = py - (ay + aby * t);
                let dist = (dx * dx + dy * dy).sqrt();
                let cov = (radius - dist + 0.5).clamp(0.0, 1.0);
                let src_a = (cov * a_f).clamp(0.0, 255.0).round() as u8;
                self.blend(lx, ly, rgb[2], rgb[1], rgb[0], src_a);
            }
        }
    }
}

#[inline]
fn facing_sign(facing: Facing) -> f64 {
    match facing {
        Facing::Right => 1.0,
        Facing::Left => -1.0,
    }
}

#[inline]
fn snowplow_bounds(
    anchor_x: f64,
    anchor_y: f64,
    dir: f64,
    cx0: f64,
    cy0: f64,
    cx1: f64,
    cy1: f64,
) -> (f64, f64, f64, f64) {
    let sx_a = anchor_x + cx0 * dir;
    let sx_b = anchor_x + cx1 * dir;
    (
        sx_a.min(sx_b),
        anchor_y + cy0,
        sx_a.max(sx_b),
        anchor_y + cy1,
    )
}

#[inline]
fn rounded_box_sdf(px: f64, py: f64, cx0: f64, cy0: f64, cx1: f64, cy1: f64, r: f64) -> f64 {
    let hx = (cx1 - cx0) * 0.5;
    let hy = (cy1 - cy0) * 0.5;
    let rr = r.min(hx).min(hy).max(0.0);
    let dx = (px - (cx0 + hx)).abs() - (hx - rr);
    let dy = (py - (cy0 + hy)).abs() - (hy - rr);
    let ox = dx.max(0.0);
    let oy = dy.max(0.0);
    (ox * ox + oy * oy).sqrt() + dx.max(dy).min(0.0) - rr
}

/// Rasterizes the autonomous ~36x22 px miniature winter snowplow anchored at `(plow.x, plow.baseline_y)`
/// at `1.0x` scale.
///
/// Respects `plow.facing` horizontal orientation, animates rubber tread lugs via `plow.tread_phase`,
/// pulses the amber roof beacon via `plow.beacon_phase`, and renders a soft warm headlight cone.
pub fn draw_snowplow(plow: &SnowplowState, target: &mut BgraTarget<'_>) {
    draw_snowplow_scaled(plow, 1.0, target);
}

/// Rasterizes the miniature winter snowplow anchored at `(plow.x, plow.baseline_y)` scaled
/// around its anchor by `scale.clamp(0.75, 2.5)`, strictly skipping all pixels below `baseline_y`.
pub fn draw_snowplow_scaled(plow: &SnowplowState, scale: f32, target: &mut BgraTarget<'_>) {
    if !plow.x.is_finite()
        || !plow.baseline_y.is_finite()
        || !plow.tread_phase.is_finite()
        || !plow.beacon_phase.is_finite()
        || !scale.is_finite()
    {
        return;
    }
    let Some(mut canvas) = Canvas::new(target) else {
        return;
    };

    let scale = f64::from(scale).clamp(0.75, 2.5);
    let (anchor_x, anchor_y) = canvas.to_local(f64::from(plow.x), f64::from(plow.baseline_y));
    canvas.set_max_y(anchor_y);
    if plow.clip_x0 < plow.clip_x1 {
        let min_local_x = f64::from(plow.clip_x0) - canvas.screen_left;
        let max_local_x = f64::from(plow.clip_x1) - canvas.screen_left;
        canvas.set_x_bounds(min_local_x, max_local_x);
    }
    let dir = facing_sign(plow.facing);

    // Quick coarse cull before layer passes.
    let (bx0, by0, bx1, by1) = snowplow_bounds(
        anchor_x,
        anchor_y,
        dir,
        -18.0 * scale - 1.0,
        -29.0 * scale - 1.0,
        36.0 * scale + 1.0,
        0.0,
    );
    if canvas.clip_box(bx0, by0, bx1, by1).is_none() {
        return;
    }

    draw_plow_headlight_cone(&mut canvas, anchor_x, anchor_y, dir, scale);
    draw_ground_contact_shadow(
        &mut canvas,
        anchor_x + dir * (-2.7 * scale),
        anchor_y,
        11.0 * scale,
        1.5 * scale,
        64.0,
    );
    draw_plow_beacon(
        &mut canvas,
        anchor_x,
        anchor_y,
        dir,
        plow.beacon_phase,
        scale,
    );
    draw_plow_body_and_cab(&mut canvas, anchor_x, anchor_y, dir, scale);
    draw_plow_treads(
        &mut canvas,
        anchor_x,
        anchor_y,
        dir,
        plow.tread_phase,
        scale,
    );
    draw_plow_blade(&mut canvas, anchor_x, anchor_y, dir, plow.pose, scale);
}

fn draw_plow_headlight_cone(
    canvas: &mut Canvas<'_, '_>,
    anchor_x: f64,
    anchor_y: f64,
    dir: f64,
    scale: f64,
) {
    let (x0, y0, x1, y1) = snowplow_bounds(
        anchor_x,
        anchor_y,
        dir,
        10.0 * scale - 1.0,
        -16.0 * scale - 1.0,
        35.0 * scale + 1.0,
        0.0,
    );
    let Some((ix0, iy0, ix1, iy1)) = canvas.clip_box(x0, y0, x1, y1.min(anchor_y)) else {
        return;
    };

    let lamp_x = 10.4;
    let lamp_y = -9.4;
    let cone_len = 24.0;

    for ly in iy0..iy1 {
        let cy_phys = (f64::from(ly) + 0.5) - anchor_y;
        if cy_phys > 0.0 {
            continue;
        }
        let cy = cy_phys / scale;
        for lx in ix0..ix1 {
            let cx = (((f64::from(lx) + 0.5) - anchor_x) * dir) / scale;
            let dx = cx - lamp_x;
            if dx < -0.5 || dx > cone_len {
                continue;
            }
            let along = (dx / cone_len).clamp(0.0, 1.0);
            let half_spread = 1.6 + 6.4 * along;
            let center_y = lamp_y + 2.4 * along;
            let dy = (cy - center_y).abs();
            if dy >= half_spread {
                continue;
            }
            let radial = (1.0 - dy / half_spread).powf(1.5);
            let length_fade = (1.0 - along).powf(1.4);
            let entry = (dx + 0.5).clamp(0.0, 1.0);
            let src_a = (radial * length_fade * entry * 82.0)
                .clamp(0.0, 255.0)
                .round() as u8;
            canvas.blend(lx, ly, 148, 228, 255, src_a);
        }
    }
}

fn draw_plow_beacon(
    canvas: &mut Canvas<'_, '_>,
    anchor_x: f64,
    anchor_y: f64,
    dir: f64,
    beacon_phase: f32,
    scale: f64,
) {
    let pulse = 0.25 + 0.75 * (0.5 + 0.5 * f64::from(beacon_phase).sin());
    let bx = -1.5;
    let by = -20.0;

    // Soft outer amber halo.
    let halo_r = 6.5 + 2.0 * pulse;
    let (x0, y0, x1, y1) = snowplow_bounds(
        anchor_x,
        anchor_y,
        dir,
        (bx - halo_r) * scale - 1.0,
        (by - halo_r) * scale - 1.0,
        (bx + halo_r) * scale + 1.0,
        -17.5 * scale + 1.0,
    );
    if let Some((ix0, iy0, ix1, iy1)) = canvas.clip_box(x0, y0, x1, y1) {
        for ly in iy0..iy1 {
            let cy_phys = (f64::from(ly) + 0.5) - anchor_y;
            if cy_phys > 0.0 {
                continue;
            }
            let cy = cy_phys / scale;
            for lx in ix0..ix1 {
                let cx = (((f64::from(lx) + 0.5) - anchor_x) * dir) / scale;
                let dist = ((cx - bx).powi(2) + (cy - by).powi(2)).sqrt();
                if dist >= halo_r {
                    continue;
                }
                let falloff = (1.0 - dist / halo_r).powf(2.1);
                let src_a = (falloff * pulse * 96.0).clamp(0.0, 255.0).round() as u8;
                canvas.blend(lx, ly, 48, 178, 255, src_a);
            }
        }
    }

    // Solid amber beacon dome sitting on the cab roof.
    let (dx0, dy0, dx1, dy1) = snowplow_bounds(
        anchor_x,
        anchor_y,
        dir,
        -4.0 * scale - 1.0,
        -23.0 * scale - 1.0,
        1.0 * scale + 1.0,
        -18.0 * scale + 1.0,
    );
    if let Some((ix0, iy0, ix1, iy1)) = canvas.clip_box(dx0, dy0, dx1, dy1) {
        for ly in iy0..iy1 {
            let cy_phys = (f64::from(ly) + 0.5) - anchor_y;
            if cy_phys > 0.0 {
                continue;
            }
            let cy = cy_phys / scale;
            if cy > -18.3 {
                continue;
            }
            for lx in ix0..ix1 {
                let cx = (((f64::from(lx) + 0.5) - anchor_x) * dir) / scale;
                let dist = ((cx - bx).powi(2) + (cy - (-19.6)).powi(2)).sqrt();
                let cov = ((2.1 - dist) * scale + 0.5).clamp(0.0, 1.0);
                if cov <= 0.0 {
                    continue;
                }
                let core = (1.0 - dist / 2.1).clamp(0.0, 1.0) * pulse;
                let r = 255u8;
                let g = (165.0 + 78.0 * core).clamp(0.0, 255.0).round() as u8;
                let b = (36.0 + 130.0 * core).clamp(0.0, 255.0).round() as u8;
                let src_a = (cov * 250.0).clamp(0.0, 255.0).round() as u8;
                canvas.blend(lx, ly, b, g, r, src_a);
            }
        }
    }
}

fn draw_plow_body_and_cab(
    canvas: &mut Canvas<'_, '_>,
    anchor_x: f64,
    anchor_y: f64,
    dir: f64,
    scale: f64,
) {
    let (x0, y0, x1, y1) = snowplow_bounds(
        anchor_x,
        anchor_y,
        dir,
        -16.5 * scale - 1.0,
        -19.5 * scale - 1.0,
        12.5 * scale + 1.0,
        -3.5 * scale + 1.0,
    );
    let Some((ix0, iy0, ix1, iy1)) = canvas.clip_box(x0, y0, x1, y1) else {
        return;
    };

    for ly in iy0..iy1 {
        let cy_phys = (f64::from(ly) + 0.5) - anchor_y;
        if cy_phys > 0.0 {
            continue;
        }
        let cy = cy_phys / scale;
        for lx in ix0..ix1 {
            let cx = (((f64::from(lx) + 0.5) - anchor_x) * dir) / scale;

            // Rear exhaust pipe behind cab.
            let pipe_sdf = rounded_box_sdf(cx, cy, -15.2, -15.2, -13.1, -8.0, 0.7);
            if pipe_sdf * scale < 0.5 {
                let cov = (0.5 - pipe_sdf * scale).clamp(0.0, 1.0);
                let is_cap = cy < -14.0;
                let (r, g, b) = if is_cap {
                    (130, 138, 152)
                } else {
                    (68, 72, 82)
                };
                canvas.blend(lx, ly, b, g, r, (cov * 255.0).round() as u8);
            }

            // Main lower engine hood & chassis.
            let hood_sdf = rounded_box_sdf(cx, cy, -14.0, -11.4, 10.6, -4.4, 1.5);
            // Upper cab with slightly sloped windshield front.
            let cab_top_t = ((cy - (-18.5)) / 7.5).clamp(0.0, 1.0);
            let cab_right = 2.0 + 2.6 * cab_top_t;
            let cab_sdf = rounded_box_sdf(cx, cy, -11.6, -18.5, cab_right, -10.4, 1.4);

            let body_sdf = hood_sdf.min(cab_sdf);
            if body_sdf * scale < 0.5 {
                let cov = (0.5 - body_sdf * scale).clamp(0.0, 1.0);
                let v_t = ((cy - (-18.5)) / 14.1).clamp(0.0, 1.0);

                // Warm red/winter-orange gradient with roof trim & lower dark trim stripe.
                let (r, g, b) = if cy < -17.3 {
                    (250, 236, 218) // cozy frosted-cream cab roof trim
                } else if cy > -6.0 {
                    (92, 42, 38) // dark maroon lower bumper skirt
                } else {
                    let r = (244.0 - 42.0 * v_t).round() as u8;
                    let g = (104.0 - 46.0 * v_t).round() as u8;
                    let b = (48.0 - 14.0 * v_t).round() as u8;
                    (r, g, b)
                };
                canvas.blend(lx, ly, b, g, r, (cov * 255.0).round() as u8);
            }

            // Warm yellow cab window with thin dark frame & diagonal glass highlight.
            let win_right = 0.8 + 1.8 * ((cy - (-16.8)) / 4.8).clamp(0.0, 1.0);
            let win_sdf = rounded_box_sdf(cx, cy, -8.8, -16.8, win_right, -12.0, 0.8);
            if win_sdf * scale < 0.6 {
                let win_cov = (0.6 - win_sdf * scale).clamp(0.0, 1.0);
                if win_sdf > -0.65 {
                    canvas.blend(lx, ly, 36, 44, 82, (win_cov * 255.0).round() as u8);
                } else {
                    let wy = ((cy - (-16.8)) / 4.8).clamp(0.0, 1.0);
                    let streak =
                        (1.0 - ((cx - (-3.5) + (cy - (-14.5)) * 1.1).abs() / 1.4)).clamp(0.0, 1.0);
                    let r = 255u8;
                    let g = (232.0 - 38.0 * wy + 18.0 * streak)
                        .clamp(0.0, 255.0)
                        .round() as u8;
                    let b = (135.0 - 45.0 * wy + 75.0 * streak)
                        .clamp(0.0, 255.0)
                        .round() as u8;
                    canvas.blend(lx, ly, b, g, r, (win_cov * 255.0).round() as u8);
                }
            }

            // Front headlight lens dot.
            let lamp_d = ((cx - 10.3).powi(2) + (cy - (-9.4)).powi(2)).sqrt();
            if (lamp_d - 1.4) * scale < 0.5 {
                let cov = ((1.4 - lamp_d) * scale + 0.5).clamp(0.0, 1.0);
                canvas.blend(lx, ly, 200, 248, 255, (cov * 245.0).round() as u8);
            }
        }
    }
}

fn draw_plow_treads(
    canvas: &mut Canvas<'_, '_>,
    anchor_x: f64,
    anchor_y: f64,
    dir: f64,
    tread_phase: f32,
    scale: f64,
) {
    let left_ax = -10.2;
    let right_ax = 4.8;
    let track_r = 2.55;
    // Keep the physical bottom edge at -0.5 px so treads always rest flush on baseline_y.
    let mid_y = -0.5 / scale - track_r;
    let (x0, y0, x1, y1) = snowplow_bounds(
        anchor_x,
        anchor_y,
        dir,
        -14.0 * scale - 1.0,
        (mid_y - track_r) * scale - 1.5,
        9.0 * scale + 1.0,
        0.0,
    );
    let Some((ix0, iy0, ix1, iy1)) = canvas.clip_box(x0, y0, x1, y1.min(anchor_y)) else {
        return;
    };

    let phase_px = f64::from(tread_phase) * 2.2;
    let wheels = [-10.2_f64, -2.7, 4.8];

    for ly in iy0..iy1 {
        let cy_phys = (f64::from(ly) + 0.5) - anchor_y;
        if cy_phys > 0.0 {
            continue;
        }
        let cy = cy_phys / scale;
        for lx in ix0..ix1 {
            let cx = (((f64::from(lx) + 0.5) - anchor_x) * dir) / scale;
            let clamped_x = cx.clamp(left_ax, right_ax);
            let dist = ((cx - clamped_x).powi(2) + (cy - mid_y).powi(2)).sqrt();
            let cov = ((track_r - dist) * scale + 0.5).clamp(0.0, 1.0);
            if cov <= 0.0 {
                continue;
            }

            // Animated rubber tread lugs around the track perimeter.
            let mut r = 36u8;
            let mut g = 40u8;
            let mut b = 48u8;

            if dist > track_r - 1.25 {
                // Perimeter coordinate increases clockwise so `tread_phase` slides lugs visibly.
                let perim_pos = if cy >= mid_y {
                    (cx - left_ax) - phase_px
                } else {
                    (right_ax - cx) - phase_px + 20.0
                };
                let lug_wave = (perim_pos * std::f64::consts::PI / 2.2).sin();
                if lug_wave > 0.15 {
                    r = 68;
                    g = 74;
                    b = 88;
                } else {
                    r = 22;
                    g = 25;
                    b = 31;
                }
            } else {
                // Inner steel bogie wheels.
                for &wx in &wheels {
                    let wd = ((cx - wx).powi(2) + (cy - mid_y).powi(2)).sqrt();
                    if wd < 1.75 {
                        if wd < 0.7 {
                            r = 185;
                            g = 196;
                            b = 212;
                        } else {
                            r = 114;
                            g = 124;
                            b = 140;
                        }
                        break;
                    }
                }
            }

            canvas.blend(lx, ly, b, g, r, (cov * 255.0).round() as u8);
        }
    }
}

fn draw_plow_blade(
    canvas: &mut Canvas<'_, '_>,
    anchor_x: f64,
    anchor_y: f64,
    dir: f64,
    pose: SnowplowPose,
    scale: f64,
) {
    // Push-arm linkage connecting chassis to blade back.
    let arm_p0 = [anchor_x + 4.8 * scale * dir, anchor_y - 4.8 * scale];
    let arm_p1 = [anchor_x + 12.2 * scale * dir, anchor_y - 5.6 * scale];
    canvas.fill_capsule_aa(arm_p0, arm_p1, 1.1 * scale, [66, 74, 88], 255);

    let (x0, y0, x1, y1) = snowplow_bounds(
        anchor_x,
        anchor_y,
        dir,
        9.5 * scale - 1.0,
        -13.5 * scale - 1.0,
        24.0 * scale + 1.0,
        0.0,
    );
    let Some((ix0, iy0, ix1, iy1)) = canvas.clip_box(x0, y0, x1, y1.min(anchor_y)) else {
        return;
    };

    let top_y = -12.4;
    let bot_y = -0.5 / scale - 0.1;
    let height = (bot_y - top_y).max(1.0);

    for ly in iy0..iy1 {
        let cy_phys = (f64::from(ly) + 0.5) - anchor_y;
        if cy_phys > 0.0 {
            continue;
        }
        let cy = cy_phys / scale;
        let top_cov = ((cy - top_y) * scale + 0.5).clamp(0.0, 1.0);
        let bot_cov = ((bot_y - cy) * scale + 0.5).clamp(0.0, 1.0);
        let v_cov = top_cov * bot_cov;

        let t = ((cy - top_y) / height).clamp(0.0, 1.0);
        // C-shaped curved blade: curls slightly forward at top and bottom scoop lip.
        let front_x = 15.8 - 2.3 * (std::f64::consts::PI * t).sin() + 1.8 * t;
        let back_x = front_x - (2.6 + 0.6 * (1.0 - t));

        for lx in ix0..ix1 {
            let cx = (((f64::from(lx) + 0.5) - anchor_x) * dir) / scale;

            if v_cov > 0.0 {
                let left_cov = ((cx - back_x) * scale + 0.5).clamp(0.0, 1.0);
                let right_cov = ((front_x - cx) * scale + 0.5).clamp(0.0, 1.0);
                let cov = left_cov * right_cov * v_cov;
                if cov > 0.0 {
                    let dist_from_edge = (front_x - cx).max(0.0);
                    let is_scoop_lip = dist_from_edge < 1.25 || t > 0.87;
                    let is_plowing_snow =
                        pose == SnowplowPose::Plowing && t > 0.52 && dist_from_edge < 1.9;

                    let (r, g, b) = if is_plowing_snow || is_scoop_lip {
                        (244, 250, 255) // bright snow-scoop edge
                    } else {
                        let sheen = (-((t - 0.32) / 0.28).powi(2)).exp();
                        let r = (118.0 + 72.0 * sheen).round() as u8;
                        let g = (132.0 + 74.0 * sheen).round() as u8;
                        let b = (152.0 + 74.0 * sheen).round() as u8;
                        (r, g, b)
                    };
                    canvas.blend(lx, ly, b, g, r, (cov * 255.0).round() as u8);
                }
            }

            // Scooped snow curl mound pushed right in front of the blade during plowing.
            if pose == SnowplowPose::Plowing && cx >= front_x - 0.6 {
                let mound_dx = (cx - 18.6) / 3.1;
                let mound_dy = (cy - (bot_y - 2.0)) / 2.5;
                let mound_d = (mound_dx * mound_dx + mound_dy * mound_dy).sqrt();

                let crest_dx = (cx - 17.2) / 1.7;
                let crest_dy = (cy - (bot_y - 3.9)) / 1.5;
                let crest_d = (crest_dx * crest_dx + crest_dy * crest_dy).sqrt();

                let curl_cov = ((1.0 - mound_d.min(crest_d)) * 2.4 * scale + 0.5).clamp(0.0, 1.0);
                let edge_attach = ((cx - (front_x - 0.6)) * scale + 0.5).clamp(0.0, 1.0);
                let ground_clip = ((bot_y + 0.1 - cy) * scale + 0.5).clamp(0.0, 1.0);
                let snow_cov = curl_cov * edge_attach * ground_clip;
                if snow_cov > 0.0 {
                    let shade_t = ((cy - (bot_y - 5.2)) / 5.2).clamp(0.0, 1.0);
                    let r = (255.0 - 58.0 * shade_t).round() as u8;
                    let g = (255.0 - 34.0 * shade_t).round() as u8;
                    let b = (255.0 - 10.0 * shade_t).round() as u8;
                    canvas.blend(lx, ly, b, g, r, (snow_cov * 246.0).round() as u8);
                }
            }
        }
    }
}

#[inline]
fn scarf_palette(scarf_color: u8) -> ([u8; 3], [u8; 3]) {
    match scarf_color % 6 {
        0 => ([218, 56, 62], [246, 198, 108]), // cranberry red + warm gold stripe
        1 => ([46, 138, 86], [232, 242, 234]), // evergreen pine + frost stripe
        2 => ([52, 110, 198], [186, 224, 255]), // winter cobalt + ice-blue stripe
        3 => ([154, 66, 152], [240, 186, 232]), // mulberry plum + lilac stripe
        4 => ([232, 120, 42], [255, 224, 158]), // tangerine wool + cream stripe
        _ => ([38, 152, 162], [248, 240, 214]), // frost teal + warm ivory stripe
    }
}

/// Rasterizes the 3-tier miniature snowman anchored at `(snowman.x, snowman.baseline_y)`
/// at `1.0x` scale.
///
/// Renders `0..=3` visible tiers from `snowman.tier_radii`, applies vertical squash and fade from
/// `snowman.melt`, gentle sway from `snowman.sway_phase`, 3D spherical snow shading, winter scarf,
/// hat (`hat_style`), coal eyes & buttons, rosy winter blush cheeks, orange carrot nose, and
/// forked twig arms.
pub fn draw_snowman(snowman: &SnowmanState, target: &mut BgraTarget<'_>) {
    draw_snowman_scaled_with_wind(snowman, 1.0, 0.0, target);
}

/// Rasterizes the 3-tier miniature snowman anchored at `(snowman.x, snowman.baseline_y)` scaled
/// around its anchor by `scale.clamp(0.75, 2.5)`, strictly skipping all pixels below `baseline_y`.
pub fn draw_snowman_scaled(snowman: &SnowmanState, scale: f32, target: &mut BgraTarget<'_>) {
    draw_snowman_scaled_with_wind(snowman, scale, 0.0, target);
}

/// Rasterizes the 3-tier miniature snowman with display scale and downwind-oriented scarf flutter.
pub fn draw_snowman_scaled_with_wind(
    snowman: &SnowmanState,
    scale: f32,
    wind: f32,
    target: &mut BgraTarget<'_>,
) {
    if !snowman.x.is_finite()
        || !snowman.baseline_y.is_finite()
        || !snowman.melt.is_finite()
        || !snowman.sway_phase.is_finite()
        || !snowman.lean_rad.is_finite()
        || !snowman.squash.is_finite()
        || !snowman.wave_phase.is_finite()
        || !snowman.wave_strength.is_finite()
        || !snowman.look_x.is_finite()
        || !scale.is_finite()
        || snowman.tier_radii.iter().any(|r| !r.is_finite())
        || snowman.tier_offsets_y.iter().any(|o| !o.is_finite())
    {
        return;
    }

    let tiers = snowman.visible_tiers.min(3);
    if tiers == 0 {
        return;
    }

    let melt = f64::from(snowman.melt).clamp(0.0, 1.0);
    let alpha_scale = (1.0 - melt).powf(0.42);
    if alpha_scale <= 0.005 {
        return;
    }

    let Some(mut canvas) = Canvas::new(target) else {
        return;
    };

    let scale = f64::from(scale).clamp(0.75, 2.5);
    let (anchor_x, anchor_y) = canvas.to_local(f64::from(snowman.x), f64::from(snowman.baseline_y));
    canvas.set_max_y(anchor_y);
    let dir = facing_sign(snowman.facing);
    let sway = f64::from(snowman.sway_phase).sin();
    let lean_rad = f64::from(snowman.lean_rad).clamp(-0.65, 0.65);
    let lean_sin = lean_rad.sin();
    let squash = f64::from(snowman.squash).clamp(-0.25, 0.35);
    let wave_phase = f64::from(snowman.wave_phase);
    let wave_strength = f64::from(snowman.wave_strength).clamp(0.0, 1.0);
    let look_x = f64::from(snowman.look_x).clamp(-1.0, 1.0);

    let squash_y = (1.0 - 0.50 * melt) * (1.0 - squash);
    let spread_x = (1.0 + 0.12 * melt) * (1.0 + squash * 0.55);

    let r0 = f64::from(snowman.tier_radii[0]) * scale;
    let r1 = f64::from(snowman.tier_radii[1]) * scale;
    let r2 = f64::from(snowman.tier_radii[2]) * scale;
    if r0 <= 0.0 {
        return;
    }

    let off0 = f64::from(snowman.tier_offsets_y[0]).max(0.0) * scale;
    let off1 = f64::from(snowman.tier_offsets_y[1]).max(0.0) * scale;
    let off2 = f64::from(snowman.tier_offsets_y[2]).max(0.0) * scale;

    let rx0 = r0 * spread_x;
    let ry0 = r0 * squash_y;
    let pose_wobble = match snowman.pose {
        SnowmanPose::Rolling => (f64::from(snowman.sway_phase) * 3.0).sin() * 2.4 * scale,
        SnowmanPose::Stacking => (f64::from(snowman.sway_phase) * 2.5).sin() * 0.9 * scale,
        SnowmanPose::Idle | SnowmanPose::Melting => 0.0,
    };
    let cx0 = anchor_x + pose_wobble * 0.4 + lean_sin * ry0 * 0.25;
    let cy0_base = anchor_y - ry0 - 0.5;
    let cy0 = cy0_base - off0;

    // Ground contact shadow + Tier 0 base snowball strictly above baseline_y.
    let shadow_prox = (1.0 - off0 / (24.0 * scale)).clamp(0.15, 1.0);
    draw_ground_contact_shadow(
        &mut canvas,
        cx0,
        anchor_y,
        rx0 * 1.15 * shadow_prox.sqrt(),
        2.0 * scale,
        68.0 * alpha_scale * shadow_prox,
    );
    let dress_seed = (u64::from(snowman.scarf_color) << 8)
        | u64::from(snowman.hat_style)
        | (facing_sign(snowman.facing).to_bits() & 1);
    draw_shaded_snowball(
        &mut canvas,
        &SnowballDrawSpec {
            cx: cx0,
            cy: cy0,
            rx: rx0,
            ry: ry0,
            anchor_y,
            alpha_scale,
            seed: 0x5101 ^ dress_seed,
            spin_rad: 0.0,
        },
    );
    draw_base_snow_collar(
        &mut canvas,
        cx0,
        anchor_y,
        rx0 * (1.04 + 0.08 * shadow_prox),
        3.4 * scale * shadow_prox,
        alpha_scale * shadow_prox,
    );

    if tiers < 2 || r1 <= 0.0 {
        return;
    }

    let rx1 = r1 * spread_x;
    let ry1 = r1 * squash_y;
    let cy1_base = cy0_base - ry0 * 0.78 - ry1 * 0.78;
    let cy1 = cy1_base - off1;
    let cx1 = anchor_x
        + pose_wobble * 0.75
        + sway * (r1 * 0.09).min(1.5 * scale)
        + lean_sin * (anchor_y - cy1) * 0.52;

    let torso = SnowballGeom {
        cx: cx1,
        cy: cy1,
        rx: rx1,
        ry: ry1,
        dir,
        scale,
        alpha_scale,
    };

    if off1 < 6.0 * scale {
        let contact_fade = 1.0 - off1 / (6.0 * scale);
        draw_ground_contact_shadow(
            &mut canvas,
            cx1,
            (cy1 + ry1 * 0.92).min(anchor_y),
            rx1 * 0.96,
            3.2 * scale,
            52.0 * alpha_scale * contact_fade,
        );
    }

    // Twig arms behind/flanking torso once grown, then torso snowball and coal buttons.
    let torso_dressed = snowman.pose != SnowmanPose::Stacking || snowman.tier_radii[1] >= 6.4;
    if torso_dressed {
        draw_twig_arms(
            &mut canvas,
            &torso,
            wave_phase,
            wave_strength,
            lean_rad,
            squash,
        );
    }
    draw_shaded_snowball(
        &mut canvas,
        &SnowballDrawSpec {
            cx: cx1,
            cy: cy1,
            rx: rx1,
            ry: ry1,
            anchor_y,
            alpha_scale,
            seed: 0x5102 ^ dress_seed,
            spin_rad: 0.0,
        },
    );
    if torso_dressed {
        draw_coal_buttons(&mut canvas, &torso, look_x);
    }

    if tiers < 3 || r2 <= 0.0 {
        return;
    }

    let rx2 = r2 * spread_x;
    let ry2 = r2 * squash_y;
    let cy2_base = cy1_base - ry1 * 0.78 - ry2 * 0.78;
    let cy2 = cy2_base - off2;
    let cx2 = anchor_x
        + pose_wobble
        + sway * (r2 * 0.18).min(2.6 * scale)
        + lean_sin * (anchor_y - cy2) * 0.58;

    let neck_y = cy1 - ry1 * 0.76;
    let head = SnowballGeom {
        cx: cx2,
        cy: cy2,
        rx: rx2,
        ry: ry2,
        dir,
        scale,
        alpha_scale,
    };
    if off2 < 6.0 * scale {
        let contact_fade = 1.0 - off2 / (6.0 * scale);
        draw_ground_contact_shadow(
            &mut canvas,
            cx2,
            (cy2 + ry2 * 0.92).min(anchor_y),
            rx2 * 0.94,
            2.8 * scale,
            48.0 * alpha_scale * contact_fade,
        );
    }
    let head_dressed = snowman.pose != SnowmanPose::Stacking || snowman.tier_radii[2] >= 4.4;
    if head_dressed {
        draw_snowman_scarf(
            &mut canvas,
            &head,
            neck_y,
            snowman.scarf_color,
            snowman.sway_phase,
            wind,
            lean_rad,
        );
    }
    draw_shaded_snowball(
        &mut canvas,
        &SnowballDrawSpec {
            cx: cx2,
            cy: cy2,
            rx: rx2,
            ry: ry2,
            anchor_y,
            alpha_scale,
            seed: 0x5103 ^ dress_seed,
            spin_rad: 0.0,
        },
    );
    if head_dressed {
        draw_snowman_face(&mut canvas, &head, look_x);
        draw_snowman_hat(
            &mut canvas,
            &head,
            snowman.hat_style,
            snowman.scarf_color,
            lean_rad,
        );
    }
}

/// Rasterizes a loose physical snowball (with bounce squash, spin dimples, and proximity contact shadow)
/// strictly above `ball.baseline_y`.
pub fn draw_snowball_scaled(ball: &SnowballState, scale: f32, target: &mut BgraTarget<'_>) {
    if !ball.x.is_finite()
        || !ball.y.is_finite()
        || !ball.radius.is_finite()
        || !ball.baseline_y.is_finite()
        || !ball.spin_rad.is_finite()
        || !ball.squash.is_finite()
        || !scale.is_finite()
        || ball.alpha == 0
        || ball.radius <= 0.0
    {
        return;
    }
    let Some(mut canvas) = Canvas::new(target) else {
        return;
    };

    let scale = f64::from(scale).clamp(0.75, 2.5);
    let (cx, cy) = canvas.to_local(f64::from(ball.x), f64::from(ball.y));
    let anchor_y = f64::from(ball.baseline_y) - canvas.screen_top;
    canvas.set_max_y(anchor_y);
    if ball.clip_x0 < ball.clip_x1 {
        let min_local_x = f64::from(ball.clip_x0) - canvas.screen_left;
        let max_local_x = f64::from(ball.clip_x1) - canvas.screen_left;
        canvas.set_x_bounds(min_local_x, max_local_x);
    }

    let r = f64::from(ball.radius) * scale;
    let squash = f64::from(ball.squash).clamp(-0.20, 0.35);
    let rx = r * (1.0 + 0.55 * squash);
    let ry = r * (1.0 - squash);
    let alpha_scale = f64::from(ball.alpha) / 255.0;

    let height_above_ground = (anchor_y - (cy + ry)).max(0.0);
    let prox = (1.0 - height_above_ground / (36.0 * scale)).clamp(0.0, 1.0);
    if prox > 0.02 {
        draw_ground_contact_shadow(
            &mut canvas,
            cx,
            anchor_y,
            rx * (0.85 + 0.30 * prox),
            1.6 * scale,
            54.0 * alpha_scale * prox,
        );
    }

    draw_shaded_snowball(
        &mut canvas,
        &SnowballDrawSpec {
            cx,
            cy,
            rx,
            ry,
            anchor_y,
            alpha_scale,
            seed: u64::from(ball.radius.to_bits()),
            spin_rad: f64::from(ball.spin_rad),
        },
    );

    // Subtle orbiting snow-texture dimples so rolling/tossing spin reads crisply.
    let dimple_r = (r * 0.16).clamp(0.55 * scale, 1.5 * scale);
    let dimple_a = (68.0 * alpha_scale).clamp(0.0, 255.0).round() as u8;
    if dimple_a > 0 {
        let spin = f64::from(ball.spin_rad);
        for offset in [0.0_f64, 2.3_f64] {
            let ang = spin + offset;
            let dx = cx + ang.cos() * rx * 0.42;
            let dy = cy + ang.sin() * ry * 0.42;
            if dy + dimple_r <= anchor_y {
                canvas.fill_circle_aa(dx, dy, dimple_r, [170, 198, 228], dimple_a);
            }
        }
    }
}

struct SnowballGeom {
    cx: f64,
    cy: f64,
    rx: f64,
    ry: f64,
    dir: f64,
    scale: f64,
    alpha_scale: f64,
}

#[inline]
fn snowball_grid_hash(seed: u64, gx: i64, gy: i64) -> f32 {
    let mut z = seed
        ^ (gx as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (gy as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    ((z & 0xFFFF) as f32 / 65_535.0) * 2.0 - 1.0
}

#[inline]
fn snowball_value_noise(seed: u64, x: f32, y: f32) -> f32 {
    let gx = x.floor() as i64;
    let gy = y.floor() as i64;
    let fx = x - (gx as f32);
    let fy = y - (gy as f32);
    let sx = fx * fx * (3.0 - 2.0 * fx);
    let sy = fy * fy * (3.0 - 2.0 * fy);

    let v00 = snowball_grid_hash(seed, gx, gy);
    let v10 = snowball_grid_hash(seed, gx + 1, gy);
    let v01 = snowball_grid_hash(seed, gx, gy + 1);
    let v11 = snowball_grid_hash(seed, gx + 1, gy + 1);
    let top = v00 + (v10 - v00) * sx;
    let bot = v01 + (v11 - v01) * sx;
    top + (bot - top) * sy
}

#[inline]
fn snowball_phase_params(seed: u64) -> (f64, f64, f64) {
    let mut z = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xD6E8_FEB8_6659_FD93;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    let p1 = ((z & 0xFFFF) as f64 / 65_535.0) * std::f64::consts::TAU;
    let p2 = (((z >> 16) & 0xFFFF) as f64 / 65_535.0) * std::f64::consts::TAU;
    let p3 = (((z >> 32) & 0xFFFF) as f64 / 65_535.0) * std::f64::consts::TAU;
    (p1, p2, p3)
}

fn draw_base_snow_collar(
    canvas: &mut Canvas<'_, '_>,
    cx: f64,
    anchor_y: f64,
    half_w: f64,
    height: f64,
    alpha_scale: f64,
) {
    if half_w <= 0.5 || height <= 0.5 || alpha_scale <= 0.01 {
        return;
    }
    let Some((x0, y0, x1, y1)) = canvas.clip_box(
        cx - half_w - 1.0,
        anchor_y - height - 1.0,
        cx + half_w + 1.0,
        anchor_y,
    ) else {
        return;
    };
    for ly in y0..y1 {
        let py = f64::from(ly) + 0.5;
        if py > anchor_y {
            continue;
        }
        let h_from_base = (anchor_y - py) / height;
        if !(0.0..=1.0).contains(&h_from_base) {
            continue;
        }
        for lx in x0..x1 {
            let u = ((f64::from(lx) + 0.5) - cx).abs() / half_w;
            if u >= 1.0 {
                continue;
            }
            let dome = (1.0 - u * u).powf(1.25);
            if h_from_base > dome {
                continue;
            }
            let edge = ((dome - h_from_base) * 3.0).clamp(0.0, 1.0);
            let shade = (1.0 - h_from_base / dome.max(0.1)).clamp(0.0, 1.0);
            let a = (edge * 165.0 * alpha_scale).round().clamp(0.0, 255.0) as u8;
            let r = (252.0 - 42.0 * shade).round() as u8;
            let g = (254.0 - 26.0 * shade).round() as u8;
            let b = (255.0 - 10.0 * shade).round() as u8;
            canvas.blend(lx, ly, b, g, r, a);
        }
    }
}

struct SnowballDrawSpec {
    cx: f64,
    cy: f64,
    rx: f64,
    ry: f64,
    anchor_y: f64,
    alpha_scale: f64,
    seed: u64,
    spin_rad: f64,
}

fn draw_shaded_snowball(canvas: &mut Canvas<'_, '_>, spec: &SnowballDrawSpec) {
    let SnowballDrawSpec {
        cx,
        cy,
        rx,
        ry,
        anchor_y,
        alpha_scale,
        seed,
        spin_rad,
    } = *spec;
    let Some((x0, y0, x1, y1)) = canvas.clip_box(
        cx - rx * 1.05 - 1.5,
        cy - ry * 1.05 - 1.5,
        cx + rx * 1.05 + 1.5,
        (cy + ry * 1.05 + 1.5).min(anchor_y),
    ) else {
        return;
    };

    // Normalized top-left key light direction.
    let lx_dir = -0.52;
    let ly_dir = -0.62;
    let lz_dir = 0.587;
    let min_r = rx.min(ry).max(0.5);
    let inv_rx = 1.0 / rx;
    let inv_ry = 1.0 / ry;
    let outer_r = 1.038 + 0.55 / min_r;
    let outer_r2 = outer_r * outer_r;
    let inner_r = (0.955 - 0.55 / min_r).max(0.0);
    let inner_r2 = inner_r * inner_r;
    let (p1, p2, p3) = snowball_phase_params(seed);
    let (spin_sin, spin_cos) = if spin_rad.abs() > 1e-6 {
        spin_rad.sin_cos()
    } else {
        (0.0, 1.0)
    };
    let inv_rx_f32 = inv_rx as f32;
    let spin_cos_f32 = spin_cos as f32;
    let spin_sin_f32 = spin_sin as f32;
    let dsnx_dx = inv_rx_f32 * spin_cos_f32;
    let dsny_dx = -inv_rx_f32 * spin_sin_f32;
    let alpha_f32 = alpha_scale as f32;

    for ly in y0..y1 {
        let py = f64::from(ly) + 0.5;
        if py > anchor_y {
            continue;
        }
        let dy = py - cy;
        let ny = dy * inv_ry;
        let ny2 = ny * ny;
        let max_nx_sq = outer_r2 - ny2;
        if max_nx_sq <= 0.0 {
            continue;
        }
        let half_dx = max_nx_sq.sqrt() * rx + 1.0;
        let row_x0 = (cx - half_dx).floor().max(f64::from(x0)) as i32;
        let row_x1 = (cx + half_dx).ceil().min(f64::from(x1)) as i32;
        if row_x0 >= row_x1 {
            continue;
        }

        let ny_f32 = ny as f32;
        let nx_start_f32 = (((f64::from(row_x0) + 0.5) - cx) * inv_rx) as f32;
        let mut snx = nx_start_f32 * spin_cos_f32 + ny_f32 * spin_sin_f32;
        let mut sny = -nx_start_f32 * spin_sin_f32 + ny_f32 * spin_cos_f32;

        for lx in row_x0..row_x1 {
            let nx = ((f64::from(lx) + 0.5) - cx) * inv_rx;
            let r2 = nx * nx + ny2;
            if r2 < outer_r2 {
                let (cov, nz) = if r2 < inner_r2 {
                    (1.0, (1.0 - r2).max(0.0).sqrt())
                } else {
                    let radial = r2.sqrt();
                    let theta = ny.atan2(nx) - spin_rad;
                    let edge_bump = 0.022 * (theta * 5.0 + p1).sin()
                        + 0.015 * (theta * 9.0 - p2).cos()
                        + 0.009 * (theta * 13.0 + p3).sin();
                    let eff_r = (1.0 + edge_bump).clamp(0.955, 1.038);
                    let cov = ((eff_r - radial) * min_r + 0.5).clamp(0.0, 1.0);
                    let nz = (eff_r * eff_r - r2).max(0.0).sqrt();
                    (cov, nz)
                };

                if cov > 0.0 {
                    let base_ndotl =
                        (nx * lx_dir + ny * ly_dir + nz * lz_dir).clamp(0.0, 1.0) as f32;
                    let broad_bump = snowball_value_noise(seed, snx * 4.2 + 8.0, sny * 4.2 + 8.0);
                    let fine_grain = snowball_value_noise(
                        seed ^ 0x517C_C1B7_2722_0A95,
                        snx * 10.5 + 16.0,
                        sny * 10.5 + 16.0,
                    );
                    let grain = (broad_bump * 0.64 + fine_grain * 0.36).clamp(-1.0, 1.0);
                    let ndotl = (base_ndotl + grain * 0.16).clamp(0.0, 1.0);
                    let shade = (0.28 + 0.72 * ndotl).clamp(0.0, 1.0);
                    let nz_f32 = nz as f32;
                    let rim = if nz_f32 < 0.36 {
                        (0.36 - nz_f32) / 0.36
                    } else {
                        0.0
                    };
                    let sparkle = if ndotl > 0.60 && fine_grain > 0.70 {
                        14.0_f32
                    } else {
                        0.0_f32
                    };

                    let r = (206.0 + 49.0 * shade - 24.0 * rim + grain * 11.0 + sparkle)
                        .clamp(0.0, 255.0)
                        .round() as u8;
                    let g = (221.0 + 34.0 * shade - 17.0 * rim + grain * 8.5 + sparkle)
                        .clamp(0.0, 255.0)
                        .round() as u8;
                    let b = (241.0 + 14.0 * shade - 6.0 * rim + grain * 4.0 + sparkle * 0.5)
                        .clamp(0.0, 255.0)
                        .round() as u8;
                    let src_a = ((cov as f32) * alpha_f32 * 255.0).clamp(0.0, 255.0).round() as u8;
                    canvas.blend(lx, ly, b, g, r, src_a);
                }
            }

            snx += dsnx_dx;
            sny += dsny_dx;
        }
    }
}

fn draw_twig_arms(
    canvas: &mut Canvas<'_, '_>,
    torso: &SnowballGeom,
    wave_phase: f64,
    wave_strength: f64,
    lean_rad: f64,
    squash: f64,
) {
    let arm_a = (255.0 * torso.alpha_scale).clamp(0.0, 255.0).round() as u8;
    let arm_r = (0.11 * torso.rx).clamp(0.55 * torso.scale, 1.4 * torso.scale);
    let twig_r = (arm_r * 0.72).max(0.45 * torso.scale);
    let bark = [102, 66, 38];
    let bark_hi = [146, 102, 64];
    let hi_off = (arm_r * 0.28).max(0.25);
    let dx_rest = torso.rx * 1.10;
    let dy_rest = -torso.ry * 0.70;
    let arm_len = dx_rest.hypot(dy_rest).max(1.0);
    let base_angle = dy_rest.atan2(dx_rest);

    for side in [-1.0_f64, 1.0_f64] {
        let sx = torso.cx + side * torso.rx * 0.85;
        let sy = torso.cy - torso.ry * 0.12;
        let tilt = side * lean_rad * 0.35 - squash * 0.45;
        let (ex, ey) = if side * torso.dir > 0.0 && wave_strength > 0.001 {
            let wave_angle = base_angle - wave_strength * (0.48 + 0.42 * wave_phase.sin()) + tilt;
            (
                sx + side * arm_len * wave_angle.cos(),
                sy + arm_len * wave_angle.sin(),
            )
        } else {
            let rest_ex = torso.cx + side * torso.rx * 1.95;
            let rest_ey = torso.cy - torso.ry * 0.82;
            if tilt.abs() > 1e-6 {
                let rdx = rest_ex - sx;
                let rdy = rest_ey - sy;
                let (s, c) = (tilt * side).sin_cos();
                (sx + rdx * c - rdy * s, sy + rdx * s + rdy * c)
            } else {
                (rest_ex, rest_ey)
            }
        };
        canvas.fill_capsule_aa([sx, sy], [ex, ey], arm_r, bark, arm_a);
        canvas.fill_capsule_aa(
            [sx, sy - hi_off],
            [ex, ey - hi_off],
            (arm_r * 0.48).max(0.3),
            bark_hi,
            arm_a,
        );

        // Forked upper and outer twig fingers aligned along the arm direction.
        let vx = ex - sx;
        let vy = ey - sy;
        let vlen = vx.hypot(vy).max(1.0);
        let ux = vx / vlen;
        let uy = vy / vlen;
        let px = -uy * side;
        let py = ux * side;
        let finger_len = (torso.rx * 0.44).max(1.2 * torso.scale);
        let fx1 = ex + (ux * 0.82 + px * 0.45) * finger_len;
        let fy1 = ey + (uy * 0.82 + py * 0.45) * finger_len;
        let fx2 = ex + (ux * 0.90 - px * 0.35) * finger_len;
        let fy2 = ey + (uy * 0.90 - py * 0.35) * finger_len;
        canvas.fill_capsule_aa([ex, ey], [fx1, fy1], twig_r, bark, arm_a);
        canvas.fill_capsule_aa([ex, ey], [fx2, fy2], twig_r, bark, arm_a);
    }
}

#[inline]
fn draw_glossy_coal_dot(canvas: &mut Canvas<'_, '_>, cx: f64, cy: f64, radius: f64, alpha: u8) {
    canvas.fill_circle_aa(cx, cy, radius, [32, 36, 44], alpha);
    let glint_r = (radius * 0.28).max(0.35);
    canvas.fill_circle_aa(
        cx - radius * 0.28,
        cy - radius * 0.28,
        glint_r,
        [238, 244, 255],
        ((u16::from(alpha) * 190) / 255) as u8,
    );
}

fn draw_coal_buttons(canvas: &mut Canvas<'_, '_>, torso: &SnowballGeom, look_x: f64) {
    let coal_a = (255.0 * torso.alpha_scale).clamp(0.0, 255.0).round() as u8;
    let btn_r = (0.14 * torso.rx).clamp(0.75 * torso.scale, 1.8 * torso.scale);
    let eff_dir = if look_x.abs() > 0.65 {
        look_x.signum()
    } else {
        torso.dir
    };
    let bx = torso.cx + eff_dir * torso.rx * 0.16 + look_x * torso.rx * 0.08;
    for offset in [-0.30_f64, 0.22_f64] {
        draw_glossy_coal_dot(canvas, bx, torso.cy + torso.ry * offset, btn_r, coal_a);
    }
}

fn draw_ground_contact_shadow(
    canvas: &mut Canvas<'_, '_>,
    cx: f64,
    anchor_y: f64,
    half_w: f64,
    drop_h: f64,
    max_alpha: f64,
) {
    if half_w <= 0.0 || drop_h <= 0.0 || max_alpha <= 0.0 {
        return;
    }
    let Some((x0, y0, x1, y1)) = canvas.clip_box(
        cx - half_w - 1.0,
        anchor_y - drop_h - 1.0,
        cx + half_w + 1.0,
        anchor_y,
    ) else {
        return;
    };
    for ly in y0..y1 {
        let py = f64::from(ly) + 0.5;
        if py > anchor_y {
            continue;
        }
        let y_from_top = py - (anchor_y - drop_h);
        if y_from_top <= 0.0 {
            continue;
        }
        let v_cov = (y_from_top / drop_h).clamp(0.0, 1.0);
        for lx in x0..x1 {
            let dx = ((f64::from(lx) + 0.5) - cx).abs() / half_w;
            if dx >= 1.0 {
                continue;
            }
            let h_cov = (1.0 - dx * dx).powf(1.4);
            let a = (v_cov * h_cov * max_alpha).round().clamp(0.0, 255.0) as u8;
            canvas.blend(lx, ly, 92, 72, 58, a);
        }
    }
}

fn draw_snowman_scarf(
    canvas: &mut Canvas<'_, '_>,
    head: &SnowballGeom,
    neck_y: f64,
    scarf_color: u8,
    sway_phase: f32,
    wind: f32,
    lean_rad: f64,
) {
    let (main_rgb, stripe_rgb) = scarf_palette(scarf_color);
    let a = (255.0 * head.alpha_scale).clamp(0.0, 255.0).round() as u8;
    let band_r = (head.ry * 0.26).clamp(0.9 * head.scale, 2.4 * head.scale);

    // Orient the trailing scarf tail downwind when breezy, or behind `facing` when calm.
    let (tail_dir, wind_mag) = if wind.is_finite() && wind.abs() >= 0.12 {
        (
            f64::from(wind.signum()),
            f64::from(wind.abs().clamp(0.0, 1.0)),
        )
    } else {
        (-head.dir, 0.0)
    };
    let p = f64::from(sway_phase);
    let calm_x = (p * 2.0).sin();
    let gust_x = (p * 4.0).sin();
    let calm_y = (p * 2.0 + 0.8).cos();
    let gust_y = (p * 4.0 + 0.8).cos();
    let flutter_x =
        (calm_x * (1.0 - wind_mag) + gust_x * wind_mag) * (2.0 + wind_mag * 1.3) * head.scale;
    let flutter_y =
        (calm_y * (1.0 - wind_mag) + gust_y * wind_mag) * (0.8 + wind_mag * 0.5) * head.scale;
    let tail_ax = head.cx + tail_dir * head.rx * 0.68;
    let tail_ay = neck_y + band_r * 0.4;
    let tail_bx = head.cx + tail_dir * head.rx * (1.15 + wind_mag * 0.85) + flutter_x
        - lean_rad * head.rx * 0.95;
    let tail_by =
        neck_y + head.ry * (1.35 - 0.55 * wind_mag) + flutter_y - lean_rad.abs() * head.ry * 0.18;
    let shadow_a = (78.0 * head.alpha_scale).clamp(0.0, 255.0).round() as u8;

    // Soft cast shadow beneath the neck collar and trailing scarf tail.
    canvas.fill_capsule_aa(
        [tail_ax, tail_ay + 1.1 * head.scale],
        [tail_bx, tail_by + 1.1 * head.scale],
        band_r * 0.90,
        [72, 92, 118],
        shadow_a,
    );
    canvas.fill_capsule_aa(
        [tail_ax, tail_ay],
        [tail_bx, tail_by],
        band_r * 0.85,
        main_rgb,
        a,
    );
    // Double decorative contrast stripes and delicate fluttering fringe tassels.
    let s1x = tail_ax + (tail_bx - tail_ax) * 0.56;
    let s1y = tail_ay + (tail_by - tail_ay) * 0.56;
    let s2x = tail_ax + (tail_bx - tail_ax) * 0.78;
    let s2y = tail_ay + (tail_by - tail_ay) * 0.78;
    canvas.fill_circle_aa(s1x, s1y, band_r * 0.80, stripe_rgb, a);
    canvas.fill_circle_aa(s2x, s2y, band_r * 0.82, stripe_rgb, a);

    let tvx = tail_bx - tail_ax;
    let tvy = tail_by - tail_ay;
    let tlen = tvx.hypot(tvy).max(1.0);
    let tux = tvx / tlen;
    let tuy = tvy / tlen;
    let tpx = -tuy;
    let tpy = tux;
    let fringe_len = (band_r * 1.45).max(1.8 * head.scale);
    let fringe_r = (band_r * 0.24).clamp(0.35 * head.scale, 0.85 * head.scale);
    for spread in [-0.60_f64, 0.0, 0.60] {
        let fx0 = tail_bx + tpx * spread * band_r * 0.85;
        let fy0 = tail_by + tpy * spread * band_r * 0.85;
        let fx1 = fx0 + tux * fringe_len + tpx * spread * fringe_len * 0.22;
        let fy1 = fy0 + tuy * fringe_len + tpy * spread * fringe_len * 0.22;
        canvas.fill_capsule_aa([fx0, fy0], [fx1, fy1], fringe_r, stripe_rgb, a);
    }

    // Snug knit neck band wrapped across the collar with shadow and knot accent.
    let band_hw = head.rx * 0.96;
    canvas.fill_capsule_aa(
        [head.cx - band_hw, neck_y + 1.0 * head.scale],
        [head.cx + band_hw, neck_y + 1.0 * head.scale],
        band_r * 1.02,
        [72, 92, 118],
        shadow_a,
    );
    canvas.fill_capsule_aa(
        [head.cx - band_hw, neck_y],
        [head.cx + band_hw, neck_y],
        band_r,
        main_rgb,
        a,
    );
    let hi_a = (46.0 * head.alpha_scale).clamp(0.0, 255.0).round() as u8;
    for k in -2..=2 {
        let kx = head.cx + f64::from(k) * band_hw * 0.34;
        canvas.fill_capsule_aa(
            [kx, neck_y - band_r * 0.68],
            [kx, neck_y + band_r * 0.68],
            (band_r * 0.16).max(0.35),
            [245, 248, 255],
            hi_a,
        );
    }
    canvas.fill_circle_aa(
        head.cx + tail_dir * head.rx * 0.55,
        neck_y,
        band_r * 0.88,
        stripe_rgb,
        a,
    );
}

fn draw_blush_cheek(canvas: &mut Canvas<'_, '_>, cx: f64, cy: f64, radius: f64, alpha_scale: f64) {
    let Some((x0, y0, x1, y1)) = canvas.clip_box(
        cx - radius - 1.0,
        cy - radius - 1.0,
        cx + radius + 1.0,
        cy + radius + 1.0,
    ) else {
        return;
    };
    for ly in y0..y1 {
        let dy = (f64::from(ly) + 0.5) - cy;
        for lx in x0..x1 {
            let dx = (f64::from(lx) + 0.5) - cx;
            let dist = (dx * dx + dy * dy).sqrt();
            if dist >= radius {
                continue;
            }
            let falloff = (1.0 - dist / radius).powf(1.6);
            let src_a = (falloff * 145.0 * alpha_scale).clamp(0.0, 255.0).round() as u8;
            canvas.blend(lx, ly, 162, 150, 248, src_a);
        }
    }
}

fn draw_snowman_face(canvas: &mut Canvas<'_, '_>, head: &SnowballGeom, look_x: f64) {
    let coal_a = (255.0 * head.alpha_scale).clamp(0.0, 255.0).round() as u8;
    let eff_dir = if look_x.abs() > 0.65 {
        look_x.signum()
    } else {
        head.dir
    };
    let gaze_shift = look_x * head.rx * 0.18;
    let eye_r = (0.15 * head.rx).clamp(0.7 * head.scale, 1.6 * head.scale);
    let eye_y = head.cy - head.ry * 0.24;
    let eye_front_x = head.cx + eff_dir * head.rx * 0.44 + gaze_shift * 0.35;
    let eye_back_x = head.cx - eff_dir * head.rx * 0.08 + gaze_shift * 0.35;
    draw_glossy_coal_dot(canvas, eye_front_x, eye_y, eye_r, coal_a);
    draw_glossy_coal_dot(canvas, eye_back_x, eye_y, eye_r, coal_a);

    // Warm rosy winter blush cheeks tucked below the eyes.
    let cheek_y = head.cy + head.ry * 0.14;
    let cheek_r = (0.21 * head.rx).clamp(0.9 * head.scale, 2.3 * head.scale);
    draw_blush_cheek(
        canvas,
        head.cx + eff_dir * head.rx * 0.56 + gaze_shift * 0.35,
        cheek_y,
        cheek_r,
        head.alpha_scale,
    );
    draw_blush_cheek(
        canvas,
        head.cx - eff_dir * head.rx * 0.24 + gaze_shift * 0.35,
        cheek_y,
        cheek_r,
        head.alpha_scale,
    );

    // Friendly 5-pebble coal smile tucked below the nose.
    let mouth_r = (0.065 * head.rx).clamp(0.45 * head.scale, 0.9 * head.scale);
    let mouth_cx = head.cx + eff_dir * head.rx * 0.16 + gaze_shift * 0.35;
    let mouth_cy = head.cy + head.ry * 0.38;
    for step in -2..=2 {
        let frac = f64::from(step) * 0.5;
        let mx = mouth_cx + eff_dir * frac * head.rx * 0.28;
        let my = mouth_cy - frac * frac * head.ry * 0.10;
        canvas.fill_circle_aa(mx, my, mouth_r, [34, 38, 46], coal_a);
    }

    // Tapered 3D carrot nose with soft cheek shadow and vertical cylindrical highlight.
    let nose_y = head.cy + head.ry * 0.04;
    let nose_base_x = head.cx + eff_dir * head.rx * 0.24 + gaze_shift * 0.35;
    let nose_len = (head.rx * 0.92).max(2.2 * head.scale);
    let nose_half_h = (head.ry * 0.21).clamp(0.7 * head.scale, 1.8 * head.scale);
    let nose_tip_x = nose_base_x + eff_dir * nose_len;

    let sh_a = (64.0 * head.alpha_scale).clamp(0.0, 255.0).round() as u8;
    canvas.fill_capsule_aa(
        [nose_base_x, nose_y + nose_half_h * 0.85],
        [
            nose_base_x + (nose_tip_x - nose_base_x) * 0.52,
            nose_y + nose_half_h * 0.70,
        ],
        nose_half_h * 0.55,
        [78, 98, 128],
        sh_a,
    );

    let min_x = nose_base_x.min(nose_tip_x) - 1.0;
    let max_x = nose_base_x.max(nose_tip_x) + 1.0;
    let Some((x0, y0, x1, y1)) = canvas.clip_box(
        min_x,
        nose_y - nose_half_h - 1.0,
        max_x,
        nose_y + nose_half_h + 1.0,
    ) else {
        return;
    };

    for ly in y0..y1 {
        let py = f64::from(ly) + 0.5;
        for lx in x0..x1 {
            let px = f64::from(lx) + 0.5;
            let along = ((px - nose_base_x) * eff_dir) / nose_len;
            let end_cov = ((px - nose_base_x) * eff_dir + 0.5).clamp(0.0, 1.0)
                * ((nose_tip_x - px) * eff_dir + 0.5).clamp(0.0, 1.0);
            if end_cov <= 0.0 {
                continue;
            }
            let t = along.clamp(0.0, 1.0);
            let local_hh = nose_half_h * (1.0 - 0.85 * t);
            let dy = py - nose_y;
            let perp_cov = (local_hh - dy.abs() + 0.5).clamp(0.0, 1.0);
            let src_a = (end_cov * perp_cov * head.alpha_scale * 255.0)
                .clamp(0.0, 255.0)
                .round() as u8;
            let v_norm = (dy / local_hh.max(0.25)).clamp(-1.0, 1.0);
            let ridge = 0.07 * (t * 22.0).sin();
            let hi = (0.5 - 0.5 * v_norm + ridge).clamp(0.0, 1.0);
            let r = (214.0 + 41.0 * hi - 14.0 * t).clamp(0.0, 255.0).round() as u8;
            let g = (86.0 + 76.0 * hi - 22.0 * t).clamp(0.0, 255.0).round() as u8;
            let b = (18.0 + 34.0 * hi - 8.0 * t).clamp(0.0, 255.0).round() as u8;
            canvas.blend(lx, ly, b, g, r, src_a);
        }
    }
}

fn draw_snowman_hat(
    canvas: &mut Canvas<'_, '_>,
    head: &SnowballGeom,
    hat_style: u8,
    scarf_color: u8,
    lean_rad: f64,
) {
    let hat_head = SnowballGeom {
        cx: head.cx + lean_rad * head.rx * 0.30,
        cy: head.cy + lean_rad.abs() * head.ry * 0.06,
        ..*head
    };
    let head = &hat_head;
    let hat_base_y = head.cy - head.ry * 0.74;
    let a = (255.0 * head.alpha_scale).clamp(0.0, 255.0).round() as u8;
    let (accent_rgb, _) = scarf_palette(scarf_color);

    match hat_style % 3 {
        0 => {
            // Classic charcoal top hat with cylindrical highlight, ribbon buckle & frosted snow cap.
            let brim_hw = head.rx * 1.15;
            let brim_r = (head.ry * 0.16).clamp(0.65 * head.scale, 1.4 * head.scale);
            canvas.fill_capsule_aa(
                [head.cx - brim_hw, hat_base_y],
                [head.cx + brim_hw, hat_base_y],
                brim_r,
                [36, 40, 48],
                a,
            );

            let crown_hw = head.rx * 0.76;
            let crown_top = hat_base_y - head.ry * 1.05;
            let Some((x0, y0, x1, y1)) = canvas.clip_box(
                head.cx - crown_hw - 1.0,
                crown_top - 1.0,
                head.cx + crown_hw + 1.0,
                hat_base_y + 0.5,
            ) else {
                return;
            };

            let band_top = hat_base_y - head.ry * 0.34;
            for ly in y0..y1 {
                let py = f64::from(ly) + 0.5;
                for lx in x0..x1 {
                    let px = f64::from(lx) + 0.5;
                    let sdf = rounded_box_sdf(
                        px,
                        py,
                        head.cx - crown_hw,
                        crown_top,
                        head.cx + crown_hw,
                        hat_base_y,
                        0.8 * head.scale,
                    );
                    if sdf >= 0.5 {
                        continue;
                    }
                    let cov = (0.5 - sdf).clamp(0.0, 1.0);
                    let src_a = (cov * head.alpha_scale * 255.0).clamp(0.0, 255.0).round() as u8;
                    let u = ((px - head.cx) / crown_hw.max(0.5)).clamp(-1.0, 1.0);
                    let sheen = (-((u + 0.32) / 0.38).powi(2)).exp();
                    let rgb = if py >= band_top {
                        [
                            ((f64::from(accent_rgb[0])) * (0.85 + 0.18 * sheen)).clamp(0.0, 255.0)
                                as u8,
                            ((f64::from(accent_rgb[1])) * (0.85 + 0.18 * sheen)).clamp(0.0, 255.0)
                                as u8,
                            ((f64::from(accent_rgb[2])) * (0.85 + 0.18 * sheen)).clamp(0.0, 255.0)
                                as u8,
                        ]
                    } else {
                        [
                            (34.0 + 26.0 * sheen).round() as u8,
                            (38.0 + 28.0 * sheen).round() as u8,
                            (48.0 + 30.0 * sheen).round() as u8,
                        ]
                    };
                    canvas.blend(lx, ly, rgb[2], rgb[1], rgb[0], src_a);
                }
            }
            // Small warm-gold ribbon buckle on the front face + cozy snow frosting along crown top.
            let buckle_r = (head.ry * 0.14).clamp(0.55 * head.scale, 1.2 * head.scale);
            canvas.fill_circle_aa(
                head.cx + head.dir * crown_hw * 0.16,
                (band_top + hat_base_y) * 0.5,
                buckle_r,
                [246, 206, 112],
                a,
            );
            let frost_r = (head.ry * 0.17).clamp(0.6 * head.scale, 1.45 * head.scale);
            canvas.fill_capsule_aa(
                [head.cx - crown_hw * 0.72, crown_top + frost_r * 0.15],
                [head.cx + crown_hw * 0.72, crown_top + frost_r * 0.15],
                frost_r,
                [244, 249, 255],
                a,
            );
        }
        1 => {
            // Cozy knitted winter beanie with vertical rib shading, ribbed cuff and fluffy pom-pom.
            let dome_rx = head.rx * 0.94;
            let dome_ry = head.ry * 0.85;
            let Some((x0, y0, x1, y1)) = canvas.clip_box(
                head.cx - dome_rx - 1.0,
                hat_base_y - dome_ry - 1.0,
                head.cx + dome_rx + 1.0,
                hat_base_y + 1.0,
            ) else {
                return;
            };

            for ly in y0..y1 {
                let py = f64::from(ly) + 0.5;
                if py > hat_base_y {
                    continue;
                }
                for lx in x0..x1 {
                    let px = f64::from(lx) + 0.5;
                    let nx = (px - head.cx) / dome_rx;
                    let ny = (py - hat_base_y) / dome_ry;
                    let dist = (nx * nx + ny * ny).sqrt();
                    let cov = ((1.0 - dist) * dome_rx.min(dome_ry) + 0.5).clamp(0.0, 1.0);
                    if cov <= 0.0 {
                        continue;
                    }
                    let rib = 0.88 + 0.14 * (nx * 14.0).cos();
                    let dome_lit = (0.86 + 0.20 * (-nx * 0.5 - ny * 0.5)).clamp(0.65, 1.08);
                    let shade = rib * dome_lit;
                    let r = (f64::from(accent_rgb[0]) * shade).clamp(0.0, 255.0).round() as u8;
                    let g = (f64::from(accent_rgb[1]) * shade).clamp(0.0, 255.0).round() as u8;
                    let b = (f64::from(accent_rgb[2]) * shade).clamp(0.0, 255.0).round() as u8;
                    let src_a = (cov * head.alpha_scale * 255.0).clamp(0.0, 255.0).round() as u8;
                    canvas.blend(lx, ly, b, g, r, src_a);
                }
            }

            // Ribbed cream knit cuff & 3D shaded fluffy pom-pom.
            let cuff_hw = head.rx * 0.96;
            let cuff_r = (head.ry * 0.22).clamp(0.7 * head.scale, 1.8 * head.scale);
            canvas.fill_capsule_aa(
                [head.cx - cuff_hw, hat_base_y - cuff_r * 0.3],
                [head.cx + cuff_hw, hat_base_y - cuff_r * 0.3],
                cuff_r,
                [244, 246, 250],
                a,
            );
            let pom_r = (head.rx * 0.34).clamp(1.2 * head.scale, 3.0 * head.scale);
            draw_shaded_snowball(
                canvas,
                &SnowballDrawSpec {
                    cx: head.cx,
                    cy: hat_base_y - dome_ry - pom_r * 0.35,
                    rx: pom_r,
                    ry: pom_r,
                    anchor_y: hat_base_y,
                    alpha_scale: head.alpha_scale,
                    seed: 0x7099,
                    spin_rad: 0.0,
                },
            );
        }
        _ => {
            // Winter trapper/earmuff cap with shaded fur trim and cozy earflaps.
            let cap_rx = head.rx * 0.98;
            let cap_ry = head.ry * 0.80;
            let ear_r = (head.rx * 0.25).clamp(0.9 * head.scale, 2.2 * head.scale);
            let ear_y_top = hat_base_y + head.ry * 0.04;
            let ear_y_bot = hat_base_y + head.ry * 0.72;
            canvas.fill_capsule_aa(
                [head.cx - head.rx * 0.88, ear_y_top],
                [head.cx - head.rx * 0.98, ear_y_bot],
                ear_r,
                [56, 68, 92],
                a,
            );
            canvas.fill_capsule_aa(
                [head.cx + head.rx * 0.88, ear_y_top],
                [head.cx + head.rx * 0.98, ear_y_bot],
                ear_r,
                [56, 68, 92],
                a,
            );
            if let Some((x0, y0, x1, y1)) = canvas.clip_box(
                head.cx - cap_rx - 1.0,
                hat_base_y - cap_ry - 1.0,
                head.cx + cap_rx + 1.0,
                hat_base_y + 1.0,
            ) {
                for ly in y0..y1 {
                    let py = f64::from(ly) + 0.5;
                    if py > hat_base_y {
                        continue;
                    }
                    for lx in x0..x1 {
                        let px = f64::from(lx) + 0.5;
                        let nx = (px - head.cx) / cap_rx;
                        let ny = (py - hat_base_y) / cap_ry;
                        let dist = (nx * nx + ny * ny).sqrt();
                        let cov = ((1.0 - dist) * cap_rx.min(cap_ry) + 0.5).clamp(0.0, 1.0);
                        if cov <= 0.0 {
                            continue;
                        }
                        let cap_lit = (0.84 + 0.24 * (-nx * 0.5 - ny * 0.5)).clamp(0.65, 1.12);
                        let cr = (56.0 * cap_lit).clamp(0.0, 255.0).round() as u8;
                        let cg = (68.0 * cap_lit).clamp(0.0, 255.0).round() as u8;
                        let cb = (92.0 * cap_lit).clamp(0.0, 255.0).round() as u8;
                        let src_a =
                            (cov * head.alpha_scale * 255.0).clamp(0.0, 255.0).round() as u8;
                        canvas.blend(lx, ly, cb, cg, cr, src_a);
                    }
                }
            }
            let brim_hw = head.rx * 0.84;
            let brim_r = (head.ry * 0.24).clamp(0.8 * head.scale, 1.9 * head.scale);
            canvas.fill_capsule_aa(
                [head.cx - brim_hw, hat_base_y - brim_r * 0.25],
                [head.cx + brim_hw, hat_base_y - brim_r * 0.25],
                brim_r,
                [238, 240, 246],
                a,
            );
            canvas.fill_circle_aa(
                head.cx,
                hat_base_y - cap_ry * 0.65,
                (head.rx * 0.20).clamp(0.7 * head.scale, 1.6 * head.scale),
                accent_rgb,
                a,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{draw_snowman, draw_snowplow};
    use wf_core::{
        BgraTarget, Facing, Rect, SnowmanPose, SnowmanState, SnowplowPose, SnowplowState,
    };

    fn assert_premul_invariant(bytes: &[u8]) {
        for px in bytes.as_chunks::<4>().0 {
            let [b, g, r, a] = [px[0], px[1], px[2], px[3]];
            assert!(
                b <= a && g <= a && r <= a,
                "premultiplied invariant violated: BGRA=({b}, {g}, {r}, {a})"
            );
        }
    }

    fn visible_y_bounds(
        bytes: &[u8],
        stride: usize,
        width: usize,
        height: usize,
    ) -> Option<(usize, usize)> {
        let mut min_y = None;
        let mut max_y = None;
        for y in 0..height {
            let row = &bytes[y * stride..y * stride + width * 4];
            if row.as_chunks::<4>().0.iter().any(|px| px[3] > 0) {
                if min_y.is_none() {
                    min_y = Some(y);
                }
                max_y = Some(y);
            }
        }
        min_y.zip(max_y)
    }

    fn count_nonzero_alpha(bytes: &[u8]) -> usize {
        bytes
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[3] > 0)
            .count()
    }

    #[test]
    fn snowplow_facing_left_vs_right_mirrors_horizontally_and_preserves_premul() {
        let screen = Rect::new(0, 0, 96, 48);
        let stride = 96 * 4;
        let mut right_buf = vec![0u8; 48 * stride];
        let mut left_buf = vec![0u8; 48 * stride];

        let right_plow = SnowplowState {
            x: 48.0,
            baseline_y: 40.0,
            facing: Facing::Right,
            pose: SnowplowPose::Plowing,
            tread_phase: 0.4,
            beacon_phase: 1.1,
            clip_x0: i32::MIN,
            clip_x1: i32::MAX,
            ui_scale: 0.0,
        };
        let left_plow = SnowplowState {
            facing: Facing::Left,
            ..right_plow
        };

        draw_snowplow(
            &right_plow,
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut right_buf,
            },
        );
        draw_snowplow(
            &left_plow,
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut left_buf,
            },
        );

        assert_premul_invariant(&right_buf);
        assert_premul_invariant(&left_buf);
        assert_ne!(right_buf, left_buf);

        // Anchor x = 48.0: pixel x in Right should mirror to pixel (95 - x) in Left.
        for y in 0..48 {
            for x in 0..96 {
                let r_off = y * stride + x * 4;
                let l_off = y * stride + (95 - x) * 4;
                assert_eq!(
                    &right_buf[r_off..r_off + 4],
                    &left_buf[l_off..l_off + 4],
                    "expected exact horizontal mirror at (x={x}, y={y})"
                );
            }
        }
    }

    #[test]
    fn snowplow_tread_and_beacon_phases_animate_visibly() {
        let screen = Rect::new(0, 0, 80, 40);
        let stride = 80 * 4;
        let mut buf_a = vec![0u8; 40 * stride];
        let mut buf_b = vec![0u8; 40 * stride];

        let state_a = SnowplowState {
            x: 36.0,
            baseline_y: 34.0,
            facing: Facing::Right,
            pose: SnowplowPose::Entering,
            tread_phase: 0.0,
            beacon_phase: -std::f32::consts::FRAC_PI_2,
            clip_x0: i32::MIN,
            clip_x1: i32::MAX,
            ui_scale: 0.0,
        };
        let state_b = SnowplowState {
            tread_phase: 1.0,
            beacon_phase: std::f32::consts::FRAC_PI_2,
            ..state_a
        };

        draw_snowplow(
            &state_a,
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut buf_a,
            },
        );
        draw_snowplow(
            &state_b,
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut buf_b,
            },
        );

        assert_premul_invariant(&buf_a);
        assert_premul_invariant(&buf_b);
        assert_ne!(buf_a, buf_b);
    }

    #[test]
    fn snowman_visible_tiers_0_1_2_3_and_premul_invariant() {
        let screen = Rect::new(0, 0, 64, 64);
        let stride = 64 * 4;

        let render_tiers = |visible_tiers: u8, hat_style: u8, melt: f32| -> Vec<u8> {
            let mut bytes = vec![0u8; 64 * stride];
            let state = SnowmanState {
                x: 32.0,
                baseline_y: 58.0,
                facing: Facing::Right,
                pose: SnowmanPose::Idle,
                visible_tiers,
                tier_radii: [9.0, 6.5, 4.5],
                melt,
                sway_phase: 0.4,
                scarf_color: 2,
                hat_style,
                ui_scale: 0.0,
                ..SnowmanState::default()
            };
            draw_snowman(
                &state,
                &mut BgraTarget {
                    screen,
                    stride,
                    bytes: &mut bytes,
                },
            );
            assert_premul_invariant(&bytes);
            bytes
        };

        let buf0 = render_tiers(0, 0, 0.0);
        assert!(
            buf0.iter().all(|&b| b == 0),
            "tier 0 must be completely transparent"
        );

        let buf1 = render_tiers(1, 0, 0.0);
        let buf2 = render_tiers(2, 0, 0.0);
        let buf3_tophat = render_tiers(3, 0, 0.0);
        let buf3_beanie = render_tiers(3, 1, 0.0);
        let buf3_half_melted = render_tiers(3, 0, 0.5);
        let buf3_melted = render_tiers(3, 0, 1.0);

        assert!(
            buf3_melted.iter().all(|&b| b == 0),
            "fully melted snowman must be transparent"
        );
        assert_ne!(buf3_tophat, buf3_beanie);
        assert_ne!(buf3_tophat, buf3_half_melted);
        assert!(count_nonzero_alpha(&buf3_half_melted) > 0);

        let mut scarf_alt = vec![0u8; 64 * stride];
        draw_snowman(
            &SnowmanState {
                x: 32.0,
                baseline_y: 58.0,
                facing: Facing::Right,
                pose: SnowmanPose::Idle,
                visible_tiers: 3,
                tier_radii: [9.0, 6.5, 4.5],
                melt: 0.0,
                sway_phase: 0.4,
                scarf_color: 0,
                hat_style: 0,
                ui_scale: 0.0,
                ..SnowmanState::default()
            },
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut scarf_alt,
            },
        );
        assert_premul_invariant(&scarf_alt);
        assert_ne!(buf3_tophat, scarf_alt);

        let c1 = count_nonzero_alpha(&buf1);
        let c2 = count_nonzero_alpha(&buf2);
        let c3 = count_nonzero_alpha(&buf3_tophat);
        assert!(
            c1 > 0 && c2 > c1 && c3 > c2,
            "expected strictly more pixels per tier: {c1} < {c2} < {c3}"
        );

        let (min1, _) = visible_y_bounds(&buf1, stride, 64, 64).expect("tier 1 bounds");
        let (min2, _) = visible_y_bounds(&buf2, stride, 64, 64).expect("tier 2 bounds");
        let (min3, _) = visible_y_bounds(&buf3_tophat, stride, 64, 64).expect("tier 3 bounds");
        let (min_half_melted, _) =
            visible_y_bounds(&buf3_half_melted, stride, 64, 64).expect("half-melted bounds");
        assert!(
            min3 < min2 && min2 < min1,
            "expected higher top row per tier: min3={min3} < min2={min2} < min1={min1}"
        );
        assert!(
            min_half_melted > min3,
            "expected melted snowman to squash downward: min_half_melted={min_half_melted}, min3={min3}"
        );
    }

    #[test]
    fn non_finite_offscreen_and_stride_padding_safety() {
        let screen = Rect::new(-50, -50, -18, -18); // 32x32 negative-origin screen
        let stride = 32 * 4 + 16;
        let mut bytes = vec![0x6Cu8; 32 * stride];
        for y in 0..32 {
            bytes[y * stride..y * stride + 32 * 4].fill(0);
        }

        let invalid_plows = [
            SnowplowState {
                x: f32::NAN,
                baseline_y: -20.0,
                facing: Facing::Right,
                pose: SnowplowPose::Plowing,
                tread_phase: 0.0,
                beacon_phase: 0.0,
                clip_x0: i32::MIN,
                clip_x1: i32::MAX,
                ui_scale: 0.0,
            },
            SnowplowState {
                x: -34.0,
                baseline_y: f32::INFINITY,
                facing: Facing::Left,
                pose: SnowplowPose::Exiting,
                tread_phase: 0.0,
                beacon_phase: 0.0,
                clip_x0: i32::MIN,
                clip_x1: i32::MAX,
                ui_scale: 0.0,
            },
            SnowplowState {
                x: 200.0,
                baseline_y: -20.0,
                facing: Facing::Right,
                pose: SnowplowPose::Plowing,
                tread_phase: 0.0,
                beacon_phase: 0.0,
                clip_x0: i32::MIN,
                clip_x1: i32::MAX,
                ui_scale: 0.0,
            },
        ];
        for plow in &invalid_plows {
            draw_snowplow(
                plow,
                &mut BgraTarget {
                    screen,
                    stride,
                    bytes: &mut bytes,
                },
            );
        }

        let invalid_snowmen = [
            SnowmanState {
                x: f32::NEG_INFINITY,
                baseline_y: -20.0,
                facing: Facing::Left,
                pose: SnowmanPose::Idle,
                visible_tiers: 3,
                tier_radii: [8.0, 6.0, 4.0],
                melt: 0.0,
                sway_phase: 0.0,
                scarf_color: 0,
                hat_style: 0,
                ui_scale: 0.0,
                ..SnowmanState::default()
            },
            SnowmanState {
                x: -34.0,
                baseline_y: -20.0,
                facing: Facing::Right,
                pose: SnowmanPose::Melting,
                visible_tiers: 3,
                tier_radii: [8.0, f32::NAN, 4.0],
                melt: 0.2,
                sway_phase: 0.0,
                scarf_color: 1,
                hat_style: 1,
                ui_scale: 0.0,
                ..SnowmanState::default()
            },
            SnowmanState {
                x: -34.0,
                baseline_y: -20.0,
                facing: Facing::Right,
                pose: SnowmanPose::Rolling,
                visible_tiers: 3,
                tier_radii: [-5.0, 5.0, 3.0],
                melt: 0.0,
                sway_phase: 0.0,
                scarf_color: 3,
                hat_style: 0,
                ui_scale: 0.0,
                ..SnowmanState::default()
            },
            SnowmanState {
                x: 200.0,
                baseline_y: -20.0,
                facing: Facing::Right,
                pose: SnowmanPose::Idle,
                visible_tiers: 3,
                tier_radii: [8.0, 6.0, 4.0],
                melt: 0.0,
                sway_phase: 0.0,
                scarf_color: 4,
                hat_style: 1,
                ui_scale: 0.0,
                ..SnowmanState::default()
            },
        ];
        for snowman in &invalid_snowmen {
            draw_snowman(
                snowman,
                &mut BgraTarget {
                    screen,
                    stride,
                    bytes: &mut bytes,
                },
            );
        }

        for y in 0..32 {
            let row_end = y * stride + 32 * 4;
            assert!(bytes[y * stride..row_end].iter().all(|&b| b == 0));
            assert!(bytes[row_end..row_end + 16].iter().all(|&b| b == 0x6C));
        }

        // Now render clipped valid snowplow + snowman at negative-origin screen edges.
        draw_snowplow(
            &SnowplowState {
                x: -46.0,
                baseline_y: -19.0,
                facing: Facing::Right,
                pose: SnowplowPose::Plowing,
                tread_phase: 0.5,
                beacon_phase: 0.8,
                clip_x0: i32::MIN,
                clip_x1: i32::MAX,
                ui_scale: 0.0,
            },
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut bytes,
            },
        );
        draw_snowman(
            &SnowmanState {
                x: -20.0,
                baseline_y: -19.0,
                facing: Facing::Left,
                pose: SnowmanPose::Idle,
                visible_tiers: 3,
                tier_radii: [8.0, 5.8, 4.2],
                melt: 0.15,
                sway_phase: 1.0,
                scarf_color: 4,
                hat_style: 1,
                ui_scale: 0.0,
                ..SnowmanState::default()
            },
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut bytes,
            },
        );

        for y in 0..32 {
            let row_end = y * stride + 32 * 4;
            assert!(bytes[row_end..row_end + 16].iter().all(|&b| b == 0x6C));
            assert_premul_invariant(&bytes[y * stride..row_end]);
        }

        // Invalid stride / undersized target buffer fails closed without panic.
        let mut tiny = [0xBBu8; 4];
        draw_snowplow(
            &SnowplowState {
                x: 0.0,
                baseline_y: 1.0,
                facing: Facing::Right,
                pose: SnowplowPose::Plowing,
                tread_phase: 0.0,
                beacon_phase: 0.0,
                clip_x0: i32::MIN,
                clip_x1: i32::MAX,
                ui_scale: 0.0,
            },
            &mut BgraTarget {
                screen: Rect::new(0, 0, 1, 2),
                stride: usize::MAX / 2 + 1,
                bytes: &mut tiny,
            },
        );
        draw_snowman(
            &SnowmanState {
                x: 0.0,
                baseline_y: 1.0,
                facing: Facing::Right,
                pose: SnowmanPose::Idle,
                visible_tiers: 3,
                tier_radii: [8.0, 6.0, 4.0],
                melt: 0.0,
                sway_phase: 0.0,
                scarf_color: 0,
                hat_style: 0,
                ui_scale: 0.0,
                ..SnowmanState::default()
            },
            &mut BgraTarget {
                screen: Rect::new(0, 0, 1, 2),
                stride: usize::MAX / 2 + 1,
                bytes: &mut tiny,
            },
        );
        assert_eq!(tiny, [0xBB; 4]);
    }

    #[test]
    fn toys_never_render_pixels_at_or_below_baseline() {
        let screen = Rect::new(0, 0, 128, 80);
        let stride = 128 * 4;
        let baseline_y = 60.0_f32;
        let baseline_row = baseline_y as usize;

        for facing in [Facing::Right, Facing::Left] {
            let mut plow_buf = vec![0u8; 80 * stride];
            let plow = SnowplowState {
                x: 64.0,
                baseline_y,
                facing,
                pose: SnowplowPose::Plowing,
                tread_phase: 0.7,
                beacon_phase: 1.2,
                clip_x0: i32::MIN,
                clip_x1: i32::MAX,
                ui_scale: 0.0,
            };
            draw_snowplow(
                &plow,
                &mut BgraTarget {
                    screen,
                    stride,
                    bytes: &mut plow_buf,
                },
            );
            assert_premul_invariant(&plow_buf);
            let (_, max_y) = visible_y_bounds(&plow_buf, stride, 128, 80).expect("plow bounds");
            assert_eq!(
                max_y,
                baseline_row - 1,
                "snowplow should rest flush on baseline without rendering at or below baseline_y"
            );
            for y in baseline_row..80 {
                let row = &plow_buf[y * stride..y * stride + 128 * 4];
                assert!(
                    row.as_chunks::<4>().0.iter().all(|px| px[3] == 0),
                    "snowplow rendered non-zero alpha at y={y} >= baseline_y={baseline_row}"
                );
            }
        }

        for melt in [0.0_f32, 0.5_f32] {
            let mut man_buf = vec![0u8; 80 * stride];
            let snowman = SnowmanState {
                x: 64.0,
                baseline_y,
                facing: Facing::Right,
                pose: SnowmanPose::Idle,
                visible_tiers: 3,
                tier_radii: [10.0, 7.0, 4.8],
                melt,
                sway_phase: 0.3,
                scarf_color: 1,
                hat_style: 0,
                ui_scale: 0.0,
                ..SnowmanState::default()
            };
            draw_snowman(
                &snowman,
                &mut BgraTarget {
                    screen,
                    stride,
                    bytes: &mut man_buf,
                },
            );
            assert_premul_invariant(&man_buf);
            let (_, max_y) = visible_y_bounds(&man_buf, stride, 128, 80).expect("snowman bounds");
            assert_eq!(
                max_y,
                baseline_row - 1,
                "snowman (melt={melt}) should rest flush on baseline without rendering at or below baseline_y"
            );
            for y in baseline_row..80 {
                let row = &man_buf[y * stride..y * stride + 128 * 4];
                assert!(
                    row.as_chunks::<4>().0.iter().all(|px| px[3] == 0),
                    "snowman (melt={melt}) rendered non-zero alpha at y={y} >= baseline_y={baseline_row}"
                );
            }
        }
    }

    #[test]
    fn scaled_toys_grow_proportionally_and_stay_above_baseline() {
        use super::{draw_snowman_scaled, draw_snowplow_scaled};

        let screen = Rect::new(0, 0, 200, 140);
        let stride = 200 * 4;
        let baseline_y = 110.0_f32;
        let baseline_row = baseline_y as usize;

        let plow = SnowplowState {
            x: 90.0,
            baseline_y,
            facing: Facing::Right,
            pose: SnowplowPose::Plowing,
            tread_phase: 0.4,
            beacon_phase: 1.0,
            clip_x0: i32::MIN,
            clip_x1: i32::MAX,
            ui_scale: 0.0,
        };
        let snowman = SnowmanState {
            x: 100.0,
            baseline_y,
            facing: Facing::Left,
            pose: SnowmanPose::Idle,
            visible_tiers: 3,
            tier_radii: [9.0, 6.5, 4.5],
            melt: 0.0,
            sway_phase: 0.2,
            scarf_color: 0,
            hat_style: 1,
            ui_scale: 0.0,
            ..SnowmanState::default()
        };

        let mut prev_plow_count = 0usize;
        let mut prev_man_count = 0usize;

        for scale in [1.0_f32, 1.5, 2.0] {
            let mut plow_buf = vec![0u8; 140 * stride];
            draw_snowplow_scaled(
                &plow,
                scale,
                &mut BgraTarget {
                    screen,
                    stride,
                    bytes: &mut plow_buf,
                },
            );
            assert_premul_invariant(&plow_buf);
            let (_, max_y) = visible_y_bounds(&plow_buf, stride, 200, 140).expect("plow bounds");
            assert_eq!(max_y, baseline_row - 1);
            let count = count_nonzero_alpha(&plow_buf);
            assert!(
                count > prev_plow_count,
                "expected scaled snowplow at {scale}x to grow: {count} > {prev_plow_count}"
            );
            prev_plow_count = count;

            let mut man_buf = vec![0u8; 140 * stride];
            draw_snowman_scaled(
                &snowman,
                scale,
                &mut BgraTarget {
                    screen,
                    stride,
                    bytes: &mut man_buf,
                },
            );
            assert_premul_invariant(&man_buf);
            let (_, man_max_y) =
                visible_y_bounds(&man_buf, stride, 200, 140).expect("snowman bounds");
            assert_eq!(man_max_y, baseline_row - 1);
            let man_count = count_nonzero_alpha(&man_buf);
            assert!(
                man_count > prev_man_count,
                "expected scaled snowman at {scale}x to grow: {man_count} > {prev_man_count}"
            );
            prev_man_count = man_count;
        }
    }

    #[test]
    fn plowing_pose_renders_scooped_snow_curl_in_front_of_blade() {
        let screen = Rect::new(0, 0, 96, 48);
        let stride = 96 * 4;
        let mut entering = vec![0u8; 48 * stride];
        let mut plowing = vec![0u8; 48 * stride];

        let base = SnowplowState {
            x: 40.0,
            baseline_y: 40.0,
            facing: Facing::Right,
            pose: SnowplowPose::Entering,
            tread_phase: 0.0,
            beacon_phase: 0.0,
            clip_x0: i32::MIN,
            clip_x1: i32::MAX,
            ui_scale: 0.0,
        };
        draw_snowplow(
            &base,
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut entering,
            },
        );
        draw_snowplow(
            &SnowplowState {
                pose: SnowplowPose::Plowing,
                ..base
            },
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut plowing,
            },
        );

        assert_premul_invariant(&plowing);
        // Sample just ahead of the blade (x = 59, y = 37): plowing has bright opaque snow curl.
        let sample_off = 37 * stride + 59 * 4;
        assert!(plowing[sample_off + 3] > 180);
        assert!(plowing[sample_off + 3] > entering[sample_off + 3]);
    }

    #[test]
    fn all_six_scarf_colors_three_hat_styles_and_wind_scarf_direction_render_distinctly() {
        use super::draw_snowman_scaled_with_wind;

        let screen = Rect::new(0, 0, 120, 96);
        let stride = 120 * 4;
        let base = SnowmanState {
            x: 60.0,
            baseline_y: 88.0,
            facing: Facing::Right,
            pose: SnowmanPose::Idle,
            visible_tiers: 3,
            tier_radii: [10.0, 7.5, 5.2],
            melt: 0.0,
            sway_phase: 0.0,
            scarf_color: 0,
            hat_style: 0,
            ui_scale: 0.0,
            ..SnowmanState::default()
        };

        let mut scarf_frames = Vec::new();
        for c in 0u8..6 {
            let mut buf = vec![0u8; 96 * stride];
            draw_snowman_scaled_with_wind(
                &SnowmanState {
                    scarf_color: c,
                    ..base
                },
                1.5,
                0.0,
                &mut BgraTarget {
                    screen,
                    stride,
                    bytes: &mut buf,
                },
            );
            assert_premul_invariant(&buf);
            scarf_frames.push(buf);
        }
        for i in 0..scarf_frames.len() {
            for j in (i + 1)..scarf_frames.len() {
                assert_ne!(
                    scarf_frames[i], scarf_frames[j],
                    "scarf color {i} and {j} must render distinct palettes"
                );
            }
        }

        let mut hat_frames = Vec::new();
        for h in 0u8..3 {
            let mut buf = vec![0u8; 96 * stride];
            draw_snowman_scaled_with_wind(
                &SnowmanState {
                    hat_style: h,
                    ..base
                },
                1.5,
                0.0,
                &mut BgraTarget {
                    screen,
                    stride,
                    bytes: &mut buf,
                },
            );
            assert_premul_invariant(&buf);
            hat_frames.push(buf);
        }
        for i in 0..hat_frames.len() {
            for j in (i + 1)..hat_frames.len() {
                assert_ne!(
                    hat_frames[i], hat_frames[j],
                    "hat style {i} and {j} must render distinct geometry"
                );
            }
        }

        // Right wind (+0.85) must stream the scarf right of anchor while left wind (-0.85) streams left.
        let mut right_wind = vec![0u8; 96 * stride];
        let mut left_wind = vec![0u8; 96 * stride];
        draw_snowman_scaled_with_wind(
            &base,
            1.5,
            0.85,
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut right_wind,
            },
        );
        draw_snowman_scaled_with_wind(
            &base,
            1.5,
            -0.85,
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut left_wind,
            },
        );
        assert_premul_invariant(&right_wind);
        assert_premul_invariant(&left_wind);
        assert_ne!(right_wind, left_wind);
        // Check far right neck quadrant (x=72..78, y=42..56): higher red scarf coverage on +0.85 wind.
        let right_side_red: u32 = (42..56usize)
            .flat_map(|y| (72..78usize).map(move |x| y * stride + x * 4))
            .map(|off| u32::from(right_wind[off + 2]))
            .sum();
        let left_side_red: u32 = (42..56usize)
            .flat_map(|y| (72..78usize).map(move |x| y * stride + x * 4))
            .map(|off| u32::from(left_wind[off + 2]))
            .sum();
        assert!(right_side_red > left_side_red);
    }

    #[test]
    fn early_stacking_hides_floating_twig_arms_until_torso_grows() {
        use super::draw_snowman_scaled_with_wind;
        let screen = Rect::new(0, 0, 96, 96);
        let stride = 96 * 4;
        let has_bark_brown = |buf: &[u8]| {
            buf.as_chunks::<4>()
                .0
                .iter()
                .any(|px| px[3] > 20 && i16::from(px[2]) > i16::from(px[0]) + 25)
        };

        let early = SnowmanState {
            x: 48.0,
            baseline_y: 88.0,
            facing: Facing::Right,
            pose: SnowmanPose::Stacking,
            visible_tiers: 2,
            tier_radii: [10.0, 2.625, 1.82],
            melt: 0.0,
            sway_phase: 0.0,
            scarf_color: 0,
            hat_style: 0,
            ui_scale: 0.0,
            ..SnowmanState::default()
        };
        let mut early_buf = vec![0u8; 96 * stride];
        draw_snowman_scaled_with_wind(
            &early,
            1.5,
            0.0,
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut early_buf,
            },
        );
        assert_premul_invariant(&early_buf);
        assert!(
            !has_bark_brown(&early_buf),
            "early Stacking torso must not draw floating twig arms before torso grows"
        );

        let grown = SnowmanState {
            tier_radii: [10.0, 7.5, 5.2],
            ..early
        };
        let mut grown_buf = vec![0u8; 96 * stride];
        draw_snowman_scaled_with_wind(
            &grown,
            1.5,
            0.0,
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut grown_buf,
            },
        );
        assert_premul_invariant(&grown_buf);
        assert!(
            has_bark_brown(&grown_buf),
            "full-grown Stacking torso must render twig arms"
        );
    }

    #[test]
    fn snowman_scarf_flutter_is_continuous_across_tau_wrap_under_fractional_wind() {
        use super::draw_snowman_scaled_with_wind;

        let screen = Rect::new(0, 0, 96, 96);
        let stride = 96 * 4;
        let base = SnowmanState {
            x: 48.0,
            baseline_y: 88.0,
            facing: Facing::Right,
            pose: SnowmanPose::Idle,
            visible_tiers: 3,
            tier_radii: [10.0, 7.5, 5.2],
            melt: 0.0,
            sway_phase: std::f32::consts::TAU - 1e-4,
            scarf_color: 0,
            hat_style: 0,
            ui_scale: 0.0,
            ..SnowmanState::default()
        };

        let mut before_wrap = vec![0u8; 96 * stride];
        let mut after_wrap = vec![0u8; 96 * stride];
        draw_snowman_scaled_with_wind(
            &base,
            1.5,
            0.45,
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut before_wrap,
            },
        );
        draw_snowman_scaled_with_wind(
            &SnowmanState {
                sway_phase: 0.0,
                ..base
            },
            1.5,
            0.45,
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut after_wrap,
            },
        );

        assert_premul_invariant(&before_wrap);
        assert_premul_invariant(&after_wrap);
        let max_diff = before_wrap
            .iter()
            .zip(after_wrap.iter())
            .map(|(&a, &b)| a.abs_diff(b))
            .max()
            .unwrap_or(0);
        assert!(
            max_diff <= 2,
            "expected continuous scarf wrap across TAU at fractional wind, got max channel diff={max_diff}"
        );
    }

    #[test]
    fn snowplow_horizontal_clip_bounds_prevent_bleed_outside_span() {
        let screen = Rect::new(0, 0, 160, 64);
        let stride = 160 * 4;
        let mut bytes = vec![0u8; 64 * stride];
        let plow = SnowplowState {
            x: 48.0,
            baseline_y: 56.0,
            facing: Facing::Right,
            pose: SnowplowPose::Entering,
            tread_phase: 0.2,
            beacon_phase: 0.8,
            clip_x0: 60,
            clip_x1: 120,
            ui_scale: 0.0,
        };
        draw_snowplow(
            &plow,
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut bytes,
            },
        );
        assert_premul_invariant(&bytes);

        let mut inside_visible = 0usize;
        for y in 0..64 {
            for x in 0..160 {
                let a = bytes[y * stride + x * 4 + 3];
                if !(60..120).contains(&x) {
                    assert_eq!(a, 0, "snowplow bled outside [60, 120) at (x={x}, y={y})");
                } else if a > 0 {
                    inside_visible += 1;
                }
            }
        }
        assert!(
            inside_visible > 0,
            "expected blade/headlight cone inside [60, 120) to render visibly"
        );
    }

    #[test]
    fn leaning_waving_dropping_snowman_and_snowball_preserve_premul_and_stay_above_baseline() {
        use super::{draw_snowball_scaled, draw_snowman_scaled_with_wind};
        use wf_core::SnowballState;

        let screen = Rect::new(0, 0, 180, 140);
        let stride = 180 * 4;
        let baseline_y = 112.0_f32;
        let baseline_row = baseline_y as usize;

        let expressive = SnowmanState {
            x: 80.0,
            baseline_y,
            facing: Facing::Right,
            pose: SnowmanPose::Idle,
            visible_tiers: 3,
            tier_radii: [13.0, 9.8, 6.8],
            melt: 0.0,
            sway_phase: 0.4,
            scarf_color: 0,
            hat_style: 1,
            ui_scale: 1.5,
            lean_rad: 0.45,
            squash: 0.18,
            wave_phase: 1.2,
            wave_strength: 1.0,
            look_x: -0.8,
            tier_offsets_y: [0.0, 8.0, 12.0],
        };
        let mut man_buf = vec![0u8; 140 * stride];
        draw_snowman_scaled_with_wind(
            &expressive,
            1.5,
            0.25,
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut man_buf,
            },
        );
        assert_premul_invariant(&man_buf);
        assert!(count_nonzero_alpha(&man_buf) > 0);
        for y in baseline_row..140 {
            let row = &man_buf[y * stride..y * stride + 180 * 4];
            assert!(
                row.as_chunks::<4>().0.iter().all(|px| px[3] == 0),
                "expressive snowman rendered non-zero alpha at y={y} >= baseline_y={baseline_row}"
            );
        }

        for (y_pos, squash, spin, clip) in [
            (baseline_y - 24.0, 0.0, 0.4, (i32::MIN, i32::MAX)),
            (baseline_y - 8.0, 0.2, 1.3, (40, 120)),
        ] {
            let mut ball_buf = vec![0u8; 140 * stride];
            let ball = SnowballState {
                x: 112.0,
                y: y_pos,
                radius: 8.0,
                baseline_y,
                alpha: 245,
                spin_rad: spin,
                squash,
                clip_x0: clip.0,
                clip_x1: clip.1,
                ui_scale: 1.0,
            };
            draw_snowball_scaled(
                &ball,
                1.0,
                &mut BgraTarget {
                    screen,
                    stride,
                    bytes: &mut ball_buf,
                },
            );
            assert_premul_invariant(&ball_buf);
            assert!(count_nonzero_alpha(&ball_buf) > 0);
            for y in baseline_row..140 {
                let row = &ball_buf[y * stride..y * stride + 180 * 4];
                assert!(
                    row.as_chunks::<4>().0.iter().all(|px| px[3] == 0),
                    "snowball rendered below baseline at y={y}"
                );
            }
            if clip.0 < clip.1 {
                for y in 0..140 {
                    for x in 0..180 {
                        let a = ball_buf[y * stride + x * 4 + 3];
                        if (x as i32) < clip.0 || (x as i32) >= clip.1 {
                            assert_eq!(a, 0, "snowball bled outside clip [{}, {})", clip.0, clip.1);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn hand_packed_snowball_renders_organic_contour_spin_and_surface_grain() {
        use super::draw_snowball_scaled;
        use wf_core::SnowballState;

        let screen = Rect::new(0, 0, 96, 96);
        let stride = 96 * 4;
        let baseline_y = 82.0_f32;
        let mut buf_a = vec![0u8; 96 * stride];
        let mut buf_b = vec![0u8; 96 * stride];

        let ball_a = SnowballState {
            x: 48.0,
            y: 44.0,
            radius: 16.0,
            baseline_y,
            alpha: 255,
            spin_rad: 0.0,
            squash: 0.0,
            clip_x0: i32::MIN,
            clip_x1: i32::MAX,
            ui_scale: 1.5,
        };
        let ball_b = SnowballState {
            spin_rad: 1.25,
            ..ball_a
        };

        draw_snowball_scaled(
            &ball_a,
            1.5,
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut buf_a,
            },
        );
        draw_snowball_scaled(
            &ball_b,
            1.5,
            &mut BgraTarget {
                screen,
                stride,
                bytes: &mut buf_b,
            },
        );

        assert_premul_invariant(&buf_a);
        assert_premul_invariant(&buf_b);
        assert_ne!(
            buf_a, buf_b,
            "spinning hand-packed snowball must rotate its organic silhouette and snow grain"
        );
        for y in (baseline_y as usize)..96 {
            let row = &buf_a[y * stride..y * stride + 96 * 4];
            assert!(row.as_chunks::<4>().0.iter().all(|px| px[3] == 0));
        }

        // Verify surface red channel across the inner lit patch isn't purely radial-smooth by
        // comparing opposite symmetric horizontal samples relative to vertical key light.
        let mut min_r = u8::MAX;
        let mut max_r = 0u8;
        for x in 36..=56usize {
            let r = buf_a[36 * stride + x * 4 + 2];
            min_r = min_r.min(r);
            max_r = max_r.max(r);
        }
        assert!(
            max_r - min_r >= 8,
            "expected varied hand-packed snow surface shading: {min_r}..={max_r}"
        );
    }
}
