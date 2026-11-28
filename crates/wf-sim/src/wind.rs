//! Layered wind field, multi-harmonic gusts, and depth-layer profiles.

use wf_core::DepthLayer;

const BASE_WIND_PX_PER_SEC: f32 = 140.0;
const GUST_BASE_PX_PER_SEC: f32 = 6.0;
const GUST_WIND_SCALE_PX_PER_SEC: f32 = 38.0;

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
            radius_min: 1.4,
            radius_max: 2.4,
            alpha_min: 115,
            alpha_max: 170,
            wind_sensitivity: 0.65,
            pass_through_prob: 0.48,
        },
        DepthLayer::Mid => DepthProfile {
            speed_scale: 1.00,
            radius_min: 2.4,
            radius_max: 4.2,
            alpha_min: 175,
            alpha_max: 230,
            wind_sensitivity: 1.00,
            pass_through_prob: 0.24,
        },
        DepthLayer::Near => DepthProfile {
            speed_scale: 1.40,
            radius_min: 3.8,
            radius_max: 6.4,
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

/// Spatial and temporal wind field combining steady base wind with multi-harmonic gusts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WindField {
    wind: f32,
}

impl Default for WindField {
    fn default() -> Self {
        Self::new(0.0)
    }
}

impl WindField {
    /// Creates a new wind field with `wind` clamped to `[-1.0, 1.0]`.
    pub fn new(wind: f32) -> Self {
        Self {
            wind: sanitize_wind(wind),
        }
    }

    /// Returns the normalized base wind in `[-1.0, 1.0]`.
    pub fn wind(&self) -> f32 {
        self.wind
    }

    /// Updates the normalized base wind, clamping to `[-1.0, 1.0]`.
    pub fn set_wind(&mut self, wind: f32) {
        self.wind = sanitize_wind(wind);
    }

    /// Evaluates horizontal wind velocity in pixels/second at `(sim_time, x, y)` for `depth`.
    pub fn sample_vx(&self, sim_time: f32, x: f32, y: f32, depth: DepthLayer) -> f32 {
        let sensitivity = profile_for_layer(depth).wind_sensitivity;
        let base_vx = self.wind * BASE_WIND_PX_PER_SEC;
        if !sim_time.is_finite() || !x.is_finite() || !y.is_finite() {
            return base_vx * sensitivity;
        }

        // Three incommensurate spatial-temporal harmonics create organic eddies without grid seams.
        let h1 = (sim_time * 0.43 + x * 0.0021 + y * 0.0013).sin();
        let h2 = (sim_time * 1.17 - x * 0.0047 + y * 0.0031).sin();
        let h3 = (sim_time * 2.31 + x * 0.0083 - y * 0.0067).cos();
        let gust_norm = 0.55 * h1 + 0.30 * h2 + 0.15 * h3;

        let gust_amp = GUST_BASE_PX_PER_SEC + self.wind.abs() * GUST_WIND_SCALE_PX_PER_SEC;
        (base_vx + gust_norm * gust_amp) * sensitivity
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
}
