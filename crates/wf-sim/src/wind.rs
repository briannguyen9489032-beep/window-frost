//! Layered wind field, multi-harmonic gusts, vertical turbulence, and depth-layer profiles.

use wf_core::{DepthLayer, WindMode};

const CALM_WIND_PX_PER_SEC: f32 = 55.0;
const BASE_WIND_PX_PER_SEC: f32 = 140.0;
const SWIRLING_WIND_PX_PER_SEC: f32 = 170.0;
const WIND_EASE_TAU_SECS: f32 = 0.65;

/// Visual and physical snowfall parameters associated with a [`DepthLayer`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DepthProfile {
    pub speed_scale: f32,
    pub radius_min: f32,
    pub radius_max: f32,
    pub alpha_min: u8,
    pub alpha_max: u8,
    pub wind_sensitivity: f32,
    pub pass_through_prob: f32,
}

impl DepthProfile {
    /// Interpolates a flake radius within `[radius_min, radius_max]` from `unit` in `[0.0, 1.0]`.
    pub fn sample_radius(&self, unit: f32) -> f32 {
        let t = if unit.is_finite() {
            unit.clamp(0.0, 1.0)
        } else {
            0.5
        };
        self.radius_min + (self.radius_max - self.radius_min) * t
    }

    /// Interpolates a flake alpha within `[alpha_min, alpha_max]` from `unit` in `[0.0, 1.0]`.
    pub fn sample_alpha(&self, unit: f32) -> u8 {
        let t = if unit.is_finite() {
            unit.clamp(0.0, 1.0)
        } else {
            0.5
        };
        let span = f32::from(self.alpha_max.saturating_sub(self.alpha_min));
        let offset = (span * t).round().clamp(0.0, 255.0) as u8;
        self.alpha_min.saturating_add(offset)
    }
}

/// Returns the parallax speed, size, opacity, wind coupling, and pass-through profile for `layer`.
pub const fn profile_for_layer(layer: DepthLayer) -> DepthProfile {
    match layer {
        DepthLayer::Far => DepthProfile {
            speed_scale: 0.65,
            radius_min: 0.75,
            radius_max: 1.50,
            alpha_min: 140,
            alpha_max: 225,
            wind_sensitivity: 0.65,
            pass_through_prob: 0.48,
        },
        DepthLayer::Mid => DepthProfile {
            speed_scale: 1.00,
            radius_min: 1.50,
            radius_max: 2.95,
            alpha_min: 185,
            alpha_max: 245,
            wind_sensitivity: 1.00,
            pass_through_prob: 0.24,
        },
        DepthLayer::Near => DepthProfile {
            speed_scale: 1.40,
            radius_min: 2.55,
            radius_max: 4.20,
            alpha_min: 215,
            alpha_max: 255,
            wind_sensitivity: 1.38,
            pass_through_prob: 0.65,
        },
    }
}

/// Maps a uniform sample in `[0.0, 1.0)` to a depth layer (`Far` ~30%, `Mid` ~45%, `Near` ~25%).
pub fn pick_depth_layer(unit_sample: f32) -> DepthLayer {
    if !unit_sample.is_finite() {
        return DepthLayer::Mid;
    }
    let u = unit_sample.clamp(0.0, 1.0);
    if u < 0.30 {
        DepthLayer::Far
    } else if u < 0.75 {
        DepthLayer::Mid
    } else {
        DepthLayer::Near
    }
}

const ALL_WIND_MODES: [WindMode; 4] = [
    WindMode::Calm,
    WindMode::Steady,
    WindMode::Gusty,
    WindMode::Swirling,
];

#[inline]
const fn mode_index(mode: WindMode) -> usize {
    match mode {
        WindMode::Calm => 0,
        WindMode::Steady => 1,
        WindMode::Gusty => 2,
        WindMode::Swirling => 3,
    }
}

#[inline]
const fn one_hot_mode(mode: WindMode) -> [f32; 4] {
    let mut weights = [0.0; 4];
    weights[mode_index(mode)] = 1.0;
    weights
}

/// Spatial and temporal wind field combining smoothed steady flow, mode-specific gusts,
/// and vertical eddy turbulence.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WindField {
    target_wind: f32,
    current_wind: f32,
    mode: WindMode,
    mode_weights: [f32; 4],
}

impl Default for WindField {
    fn default() -> Self {
        Self::new(0.0)
    }
}

impl WindField {
    /// Creates a new wind field with `wind` clamped to `[-1.0, 1.0]` and [`WindMode::Gusty`].
    pub fn new(wind: f32) -> Self {
        let sanitized = sanitize_wind(wind);
        let mode = WindMode::Gusty;
        Self {
            target_wind: sanitized,
            current_wind: sanitized,
            mode,
            mode_weights: one_hot_mode(mode),
        }
    }

    /// Returns the target normalized base wind in `[-1.0, 1.0]`.
    pub fn wind(&self) -> f32 {
        self.target_wind
    }

    /// Returns the smoothly eased active base wind in `[-1.0, 1.0]`.
    pub fn effective_wind(&self) -> f32 {
        self.current_wind
    }

    /// Returns the active [`WindMode`].
    pub fn mode(&self) -> WindMode {
        self.mode
    }

    /// Updates both target and current normalized base wind immediately, clamping to `[-1.0, 1.0]`.
    pub fn set_wind(&mut self, wind: f32) {
        let sanitized = sanitize_wind(wind);
        self.target_wind = sanitized;
        self.current_wind = sanitized;
    }

    /// Sets the target normalized base wind for smooth easing via [`Self::advance`].
    pub fn set_target_wind(&mut self, wind: f32) {
        self.target_wind = sanitize_wind(wind);
    }

    /// Sets the active [`WindMode`] immediately without blending.
    pub fn set_mode(&mut self, mode: WindMode) {
        self.mode = mode;
        self.mode_weights = one_hot_mode(mode);
    }

    /// Sets the target [`WindMode`] for smooth exponential blending via [`Self::advance`].
    pub fn set_target_mode(&mut self, mode: WindMode) {
        self.mode = mode;
    }

    /// Advances smooth wind strength and mode inertia toward targets over elapsed `dt` seconds.
    pub fn advance(&mut self, dt: f32) {
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }
        let alpha = (1.0 - (-dt / WIND_EASE_TAU_SECS).exp()).clamp(0.0, 1.0);
        let diff = self.target_wind - self.current_wind;
        if diff.abs() <= 1e-4 {
            self.current_wind = self.target_wind;
        } else {
            self.current_wind += diff * alpha;
        }

        let target_weights = one_hot_mode(self.mode);
        let mut max_w_diff = 0.0f32;
        let mut sum = 0.0f32;
        for (cur, target_w) in self.mode_weights.iter_mut().zip(target_weights) {
            let wd = target_w - *cur;
            max_w_diff = max_w_diff.max(wd.abs());
            *cur += wd * alpha;
            sum += *cur;
        }
        if max_w_diff <= 1e-4 || sum <= 1e-5 {
            self.mode_weights = target_weights;
        } else {
            let inv_sum = 1.0 / sum;
            for w in &mut self.mode_weights {
                *w = (*w * inv_sum).clamp(0.0, 1.0);
            }
        }
    }

    fn representative_vx_for_mode(&self, mode: WindMode, depth: DepthLayer) -> f32 {
        let sensitivity = profile_for_layer(depth).wind_sensitivity;
        let w = self.current_wind;
        let abs_w = w.abs();
        let speed = match mode {
            WindMode::Calm => w * CALM_WIND_PX_PER_SEC,
            WindMode::Steady => w * BASE_WIND_PX_PER_SEC,
            WindMode::Gusty => {
                let t = (abs_w / 0.08).clamp(0.0, 1.0);
                let blend = t * t * (3.0 - 2.0 * t);
                let surge_mean = w.signum() * blend * 0.35 * (18.0 + abs_w * 95.0);
                w * BASE_WIND_PX_PER_SEC + surge_mean
            }
            WindMode::Swirling => w * SWIRLING_WIND_PX_PER_SEC,
        };
        speed * sensitivity
    }

    /// Returns expected representative horizontal drift speed in pixels/second for `depth`.
    pub fn representative_vx(&self, depth: DepthLayer) -> f32 {
        let mut total = 0.0f32;
        for (idx, mode) in ALL_WIND_MODES.iter().copied().enumerate() {
            let weight = self.mode_weights[idx];
            if weight > 1e-4 {
                total += weight * self.representative_vx_for_mode(mode, depth);
            }
        }
        total
    }

    fn sample_vx_for_mode(
        &self,
        mode: WindMode,
        sim_time: f32,
        x: f32,
        y: f32,
        depth: DepthLayer,
        harmonic: Option<f32>,
    ) -> f32 {
        let sensitivity = profile_for_layer(depth).wind_sensitivity;
        let w = self.current_wind;
        let abs_w = w.abs();
        let steady_base = match mode {
            WindMode::Calm => w * CALM_WIND_PX_PER_SEC,
            WindMode::Steady | WindMode::Gusty => w * BASE_WIND_PX_PER_SEC,
            WindMode::Swirling => w * SWIRLING_WIND_PX_PER_SEC,
        };
        let Some(harmonic) = harmonic else {
            return steady_base * sensitivity;
        };

        let flow = match mode {
            WindMode::Calm => {
                let soft_eddy = (sim_time * 0.28 + x * 0.0015 + y * 0.0011).sin();
                let gust_amp = 5.0 + abs_w * 8.0;
                steady_base + (0.65 * soft_eddy + 0.35 * harmonic) * gust_amp
            }
            WindMode::Steady => {
                let gust_amp = 6.0 + abs_w * 14.0;
                steady_base + harmonic * gust_amp
            }
            WindMode::Gusty => {
                let swell = (0.5 + 0.5 * (sim_time * 0.55 + y * 0.0008).sin()).powf(2.2);
                let ambient_dir = (sim_time * 0.23).sin();
                let t = (abs_w / 0.08).clamp(0.0, 1.0);
                let blend = t * t * (3.0 - 2.0 * t);
                let dir_sign = ambient_dir * (1.0 - blend) + w.signum() * blend;
                let surge = dir_sign * swell * (18.0 + abs_w * 95.0);
                let gust_amp = 10.0 + abs_w * 48.0;
                steady_base + surge + harmonic * gust_amp
            }
            WindMode::Swirling => {
                let swirl = (sim_time * 0.85 + y * 0.0055 - x * 0.0022).sin();
                let eddy = 0.62 * swirl + 0.38 * harmonic;
                let gust_amp = 26.0 + abs_w * 68.0;
                steady_base + eddy * gust_amp
            }
        };
        flow * sensitivity
    }

    /// Evaluates horizontal wind velocity in pixels/second at `(sim_time, x, y)` for `depth`.
    pub fn sample_vx(&self, sim_time: f32, x: f32, y: f32, depth: DepthLayer) -> f32 {
        let harmonic = if sim_time.is_finite() && x.is_finite() && y.is_finite() {
            let h1 = (sim_time * 0.43 + x * 0.0021 + y * 0.0013).sin();
            let h2 = (sim_time * 1.17 - x * 0.0047 + y * 0.0031).sin();
            let h3 = (sim_time * 2.31 + x * 0.0083 - y * 0.0067).cos();
            Some(0.55 * h1 + 0.30 * h2 + 0.15 * h3)
        } else {
            None
        };

        let mut total = 0.0f32;
        for (idx, mode) in ALL_WIND_MODES.iter().copied().enumerate() {
            let weight = self.mode_weights[idx];
            if weight > 1e-4 {
                total += weight * self.sample_vx_for_mode(mode, sim_time, x, y, depth, harmonic);
            }
        }
        total
    }

    #[inline]
    fn vy_amp_for_mode(mode: WindMode) -> f32 {
        match mode {
            WindMode::Calm => 3.5,
            WindMode::Steady => 5.5,
            WindMode::Gusty => 15.0,
            WindMode::Swirling => 32.0,
        }
    }

    /// Evaluates vertical wind eddy turbulence in pixels/second at `(sim_time, x, y)` for `depth`.
    pub fn sample_vy(&self, sim_time: f32, x: f32, y: f32, depth: DepthLayer) -> f32 {
        if !sim_time.is_finite() || !x.is_finite() || !y.is_finite() {
            return 0.0;
        }
        let sensitivity = profile_for_layer(depth).wind_sensitivity;
        let phase_a = (sim_time * 0.85 + y * 0.0055 - x * 0.0022).cos();
        let phase_b = (sim_time * 1.63 + x * 0.0049 + y * 0.0037).sin();
        let wave = 0.62 * phase_a + 0.38 * phase_b;
        let mut amp = 0.0f32;
        for (idx, mode) in ALL_WIND_MODES.iter().copied().enumerate() {
            let weight = self.mode_weights[idx];
            if weight > 1e-4 {
                amp += weight * Self::vy_amp_for_mode(mode);
            }
        }
        wave * amp * sensitivity
    }
}

fn sanitize_wind(wind: f32) -> f32 {
    if wind.is_finite() {
        wind.clamp(-1.0, 1.0)
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn near_profile_is_larger_faster_and_brighter_than_far() {
        let far = profile_for_layer(DepthLayer::Far);
        let mid = profile_for_layer(DepthLayer::Mid);
        let near = profile_for_layer(DepthLayer::Near);

        assert!(near.speed_scale > mid.speed_scale);
        assert!(mid.speed_scale > far.speed_scale);

        assert!(near.radius_min > far.radius_min);
        assert!(near.radius_max > far.radius_max);
        assert!(near.radius_min >= mid.radius_min);
        assert!(mid.radius_max > far.radius_max);

        assert!(near.alpha_min > far.alpha_min);
        assert!(near.alpha_max >= mid.alpha_max);
        assert!(mid.alpha_min > far.alpha_min);

        assert!(near.wind_sensitivity > mid.wind_sensitivity);
        assert!(mid.wind_sensitivity > far.wind_sensitivity);

        for profile in [far, mid, near] {
            assert!((0.0..=1.0).contains(&profile.pass_through_prob));
        }
    }

    #[test]
    fn positive_base_wind_shifts_net_sample_vx_positive() {
        let positive = WindField::new(0.45);
        let negative = WindField::new(-0.45);
        let calm = WindField::new(0.0);

        let mut sum_pos = 0.0_f32;
        let mut sum_neg = 0.0_f32;
        let mut sum_calm = 0.0_f32;
        let mut count = 0usize;

        for ti in 0..8 {
            let t = ti as f32 * 0.9;
            for xi in 0..6 {
                let x = xi as f32 * 310.0;
                for yi in 0..4 {
                    let y = yi as f32 * 240.0;
                    sum_pos += positive.sample_vx(t, x, y, DepthLayer::Mid);
                    sum_neg += negative.sample_vx(t, x, y, DepthLayer::Mid);
                    sum_calm += calm.sample_vx(t, x, y, DepthLayer::Mid);
                    count += 1;
                }
            }
        }

        let avg_pos = sum_pos / count as f32;
        let avg_neg = sum_neg / count as f32;
        let avg_calm = sum_calm / count as f32;

        assert!(avg_pos > 20.0, "expected positive net wind, got {avg_pos}");
        assert!(avg_neg < -20.0, "expected negative net wind, got {avg_neg}");
        assert!(avg_pos > avg_calm && avg_calm > avg_neg);
    }

    #[test]
    fn wind_field_clamps_bounds_and_scales_by_depth() {
        let clamped_hi = WindField::new(4.5);
        assert_eq!(clamped_hi.wind(), 1.0);
        let clamped_lo = WindField::new(-3.0);
        assert_eq!(clamped_lo.wind(), -1.0);
        let nan_safe = WindField::new(f32::NAN);
        assert_eq!(nan_safe.wind(), 0.0);

        let field = WindField::new(0.7);
        let far_vx = field.sample_vx(1.2, 400.0, 220.0, DepthLayer::Far);
        let near_vx = field.sample_vx(1.2, 400.0, 220.0, DepthLayer::Near);
        assert!(near_vx > far_vx);

        // Multi-harmonic gusts vary across space/time rather than returning a flat constant.
        let v_a = field.sample_vx(0.0, 0.0, 0.0, DepthLayer::Mid);
        let v_b = field.sample_vx(2.4, 520.0, 340.0, DepthLayer::Mid);
        assert!((v_a - v_b).abs() > 1.0);
    }

    #[test]
    fn pick_depth_layer_matches_target_distribution() {
        let samples = 1000usize;
        let mut far = 0usize;
        let mut mid = 0usize;
        let mut near = 0usize;

        for i in 0..samples {
            let u = (i as f32 + 0.5) / samples as f32;
            match pick_depth_layer(u) {
                DepthLayer::Far => far += 1,
                DepthLayer::Mid => mid += 1,
                DepthLayer::Near => near += 1,
            }
        }

        assert_eq!(far, 300);
        assert_eq!(mid, 450);
        assert_eq!(near, 250);
        assert_eq!(pick_depth_layer(f32::NAN), DepthLayer::Mid);
    }

    #[test]
    fn wind_modes_produce_distinct_gust_and_vertical_turbulence_profiles() {
        let mut calm = WindField::new(0.6);
        calm.set_mode(WindMode::Calm);
        let mut steady = WindField::new(0.6);
        steady.set_mode(WindMode::Steady);
        let mut gusty = WindField::new(0.6);
        gusty.set_mode(WindMode::Gusty);
        let mut swirling = WindField::new(0.6);
        swirling.set_mode(WindMode::Swirling);

        let vx_span = |field: &WindField| -> (f32, f32, f32) {
            let mut min_vx = f32::INFINITY;
            let mut max_vx = f32::NEG_INFINITY;
            let mut max_abs_vy = 0.0_f32;
            for ti in 0..24 {
                let t = ti as f32 * 0.35;
                for xi in 0..4 {
                    let x = xi as f32 * 320.0;
                    for yi in 0..3 {
                        let y = yi as f32 * 240.0;
                        let vx = field.sample_vx(t, x, y, DepthLayer::Mid);
                        let vy = field.sample_vy(t, x, y, DepthLayer::Mid);
                        min_vx = min_vx.min(vx);
                        max_vx = max_vx.max(vx);
                        max_abs_vy = max_abs_vy.max(vy.abs());
                    }
                }
            }
            (min_vx, max_vx, max_abs_vy)
        };

        let (_, calm_max_vx, calm_vy) = vx_span(&calm);
        let (steady_min_vx, steady_max_vx, steady_vy) = vx_span(&steady);
        let (gusty_min_vx, gusty_max_vx, gusty_vy) = vx_span(&gusty);
        let (swirl_min_vx, swirl_max_vx, swirl_vy) = vx_span(&swirling);

        let steady_spread = steady_max_vx - steady_min_vx;
        let gusty_spread = gusty_max_vx - gusty_min_vx;
        let swirl_spread = swirl_max_vx - swirl_min_vx;

        assert!(steady_max_vx > calm_max_vx);
        assert!(gusty_spread > steady_spread * 2.0);
        assert!(swirl_spread > steady_spread * 2.0);
        assert!(swirl_vy > gusty_vy && gusty_vy > steady_vy && steady_vy > calm_vy);
        assert!(swirl_vy > 20.0);
    }

    #[test]
    fn smooth_wind_transition_eases_toward_target_without_overshoot() {
        let mut field = WindField::new(0.8);
        field.set_target_wind(-0.8);
        assert!((field.wind() - (-0.8)).abs() <= f32::EPSILON);
        assert!((field.effective_wind() - 0.8).abs() <= f32::EPSILON);

        let mut prev = field.effective_wind();
        for _ in 0..60 {
            field.advance(1.0 / 30.0);
            let cur = field.effective_wind();
            assert!(
                cur <= prev,
                "wind should decrease monotonically: prev={prev}, cur={cur}"
            );
            assert!(
                cur >= -0.8 - 1e-5,
                "wind must not overshoot target: cur={cur}"
            );
            prev = cur;
        }
        assert!(
            field.effective_wind() < -0.65,
            "wind should settle close to -0.8 after 2s, got {}",
            field.effective_wind()
        );

        for _ in 0..180 {
            field.advance(1.0 / 30.0);
        }
        assert!((field.effective_wind() - (-0.8)).abs() <= 1e-4);
    }

    #[test]
    fn smooth_wind_mode_transition_blends_without_single_tick_velocity_jump() {
        let mut field = WindField::new(0.8);
        field.set_mode(WindMode::Calm);
        let calm_rep = field.representative_vx(DepthLayer::Mid);

        let mut swirling_ref = WindField::new(0.8);
        swirling_ref.set_mode(WindMode::Swirling);
        let swirl_rep = swirling_ref.representative_vx(DepthLayer::Mid);

        let full_gap = (swirl_rep - calm_rep).abs();
        assert!(full_gap > 60.0);

        field.set_target_mode(WindMode::Swirling);
        // Immediately after set_target_mode, active velocity matches Calm before advancing.
        assert!((field.representative_vx(DepthLayer::Mid) - calm_rep).abs() <= 1e-3);

        let mut prev_vx = field.sample_vx(1.0, 500.0, 300.0, DepthLayer::Mid);
        let mut prev_rep = calm_rep;
        for step in 0..90 {
            let t = 1.0 + (step as f32) / 60.0;
            field.advance(1.0 / 60.0);
            let cur_rep = field.representative_vx(DepthLayer::Mid);
            let cur_vx = field.sample_vx(t, 500.0, 300.0, DepthLayer::Mid);
            assert!(
                (cur_rep - prev_rep).abs() < full_gap * 0.08,
                "single-tick representative_vx jump too large at step {step}: prev={prev_rep}, cur={cur_rep}"
            );
            assert!(
                (cur_vx - prev_vx).abs() < full_gap * 0.20,
                "single-tick sample_vx jump too large at step {step}: prev={prev_vx}, cur={cur_vx}"
            );
            prev_rep = cur_rep;
            prev_vx = cur_vx;
        }
        // Converges near Swirling after extended easing.
        for _ in 0..240 {
            field.advance(1.0 / 60.0);
        }
        assert!((field.representative_vx(DepthLayer::Mid) - swirl_rep).abs() <= 0.1);

        // Switching through Steady and Gusty stays continuous as well.
        field.set_target_mode(WindMode::Steady);
        let before_steady = field.representative_vx(DepthLayer::Mid);
        field.advance(1.0 / 60.0);
        let after_steady_1 = field.representative_vx(DepthLayer::Mid);
        assert!((after_steady_1 - before_steady).abs() < 4.0);

        field.set_target_mode(WindMode::Gusty);
        let before_gusty = field.representative_vx(DepthLayer::Mid);
        field.advance(1.0 / 60.0);
        let after_gusty_1 = field.representative_vx(DepthLayer::Mid);
        assert!((after_gusty_1 - before_gusty).abs() < 4.0);
    }

    #[test]
    fn gusty_wind_reversal_across_zero_has_no_discontinuous_velocity_jump() {
        let mut field = WindField::new(-0.10);
        field.set_mode(WindMode::Gusty);
        let mut prev = field.sample_vx(1.0, 500.0, 300.0, DepthLayer::Mid);
        let mut prev_rep = field.representative_vx(DepthLayer::Mid);
        for step in 1..=40 {
            let w = -0.10 + (step as f32) * 0.005;
            field.set_wind(w);
            let cur = field.sample_vx(1.0, 500.0, 300.0, DepthLayer::Mid);
            let cur_rep = field.representative_vx(DepthLayer::Mid);
            let delta = (cur - prev).abs();
            let rep_delta = (cur_rep - prev_rep).abs();
            assert!(
                delta <= 6.0,
                "unexpected discontinuous Gusty jump at wind={w:.3}: prev={prev:.2}, cur={cur:.2}, delta={delta:.2}"
            );
            assert!(
                rep_delta <= 2.5,
                "unexpected discontinuous Gusty representative_vx jump at wind={w:.3}: prev={prev_rep:.2}, cur={cur_rep:.2}, delta={rep_delta:.2}"
            );
            prev = cur;
            prev_rep = cur_rep;
        }
    }
}
