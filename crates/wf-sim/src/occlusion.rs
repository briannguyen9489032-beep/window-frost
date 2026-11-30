//! Front-to-back top-edge occlusion solver clipped to physical monitor spans
//! and upward vertical drift clearance beneath monitors and higher-z windows.

use wf_core::{Scene, SurfaceKind, WindowId};

/// Default maximum upward snow drift height in physical pixels.
pub const DEFAULT_MAX_DRIFT_HEIGHT: u8 = 18;

/// Exposed horizontal span `[x0, x1)` along a window's top edge `y`,
/// bounded upward by `max_height` drawable rows `[y - max_height, y)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExposedLedge {
    pub owner: WindowId,
    pub z_index: usize,
    pub x0: i32,
    pub x1: i32,
    pub y: i32,
    pub max_height: u8,
}

/// Reusable scratch buffers for [`compute_exposed_ledges_scaled_into`].
#[derive(Debug, Default, Clone)]
pub struct OcclusionScratch {
    x_cuts: Vec<i32>,
    events: Vec<(i32, i8, u8)>,
    y_spans: Vec<(i32, i32)>,
}

/// Computes all unoccluded top-edge segments using [`DEFAULT_MAX_DRIFT_HEIGHT`].
pub fn compute_exposed_ledges(scene: &Scene) -> Vec<ExposedLedge> {
    compute_exposed_ledges_with_limit(scene, DEFAULT_MAX_DRIFT_HEIGHT)
}

/// Computes all unoccluded top-edge segments bounded by `max_drift_height`.
pub fn compute_exposed_ledges_with_limit(scene: &Scene, max_drift_height: u8) -> Vec<ExposedLedge> {
    compute_exposed_ledges_scaled(scene, max_drift_height, &[], 1.0)
}

/// Computes all unoccluded top-edge segments bounded by `max_drift_height`, splitting segments across
/// monitor DPI seams when `monitor_scales` assigns different display scales.
pub fn compute_exposed_ledges_scaled(
    scene: &Scene,
    max_drift_height: u8,
    monitor_scales: &[(wf_core::Rect, f32)],
    default_scale: f32,
) -> Vec<ExposedLedge> {
    let mut ledges = Vec::new();
    let mut scratch = OcclusionScratch::default();
    compute_exposed_ledges_scaled_into(
        scene,
        max_drift_height,
        monitor_scales,
        default_scale,
        &mut ledges,
        &mut scratch,
    );
    ledges
}

/// Computes all unoccluded top-edge segments into `out` reusing `out` and `scratch` allocations.
pub fn compute_exposed_ledges_scaled_into(
    scene: &Scene,
    max_drift_height: u8,
    monitor_scales: &[(wf_core::Rect, f32)],
    default_scale: f32,
    out: &mut Vec<ExposedLedge>,
    scratch: &mut OcclusionScratch,
) {
    out.clear();
    if max_drift_height == 0 {
        return;
    }

    let fallback_scale = if default_scale.is_finite() {
        default_scale.clamp(0.75, 2.5)
    } else {
        1.0
    };
    let x_cuts = &mut scratch.x_cuts;
    let events = &mut scratch.events;
    let y_spans = &mut scratch.y_spans;
    let mut last_scale_milli: Option<u16> = None;

    for (z_index, surface) in scene.surfaces.iter().enumerate() {
        if !surface.can_settle || surface.rect.is_empty() {
            continue;
        }

        let y = surface.rect.top;
        if y == i32::MIN {
            continue;
        }
        let left = surface.rect.left;
        let right = surface.rect.right;
        let min_y = i64::from(y) - i64::from(max_drift_height);

        x_cuts.clear();
        x_cuts.push(left);
        x_cuts.push(right);

        for monitor in &scene.monitors {
            if monitor.is_empty()
                || i64::from(monitor.bottom) <= min_y
                || i64::from(monitor.top) > i64::from(y)
            {
                continue;
            }
            x_cuts.push(monitor.left.clamp(left, right));
            x_cuts.push(monitor.right.clamp(left, right));
        }

        events.clear();
        for front in &scene.surfaces[..z_index] {
            if front.kind == SurfaceKind::DesktopIcon
                || front.rect.is_empty()
                || front.rect.top > y
                || i64::from(front.rect.bottom) <= min_y
                || front.rect.right <= left
                || front.rect.left >= right
            {
                continue;
            }
            let fx0 = front.rect.left.max(left);
            let fx1 = front.rect.right.min(right);
            if fx0 >= fx1 {
                continue;
            }
            let cap = if front.rect.bottom >= y {
                0u8
            } else {
                (i64::from(y) - i64::from(front.rect.bottom)).clamp(0, i64::from(max_drift_height))
                    as u8
            };
            x_cuts.push(fx0);
            x_cuts.push(fx1);
            events.push((fx0, 1, cap));
            events.push((fx1, -1, cap));
        }

        x_cuts.sort_unstable();
        x_cuts.dedup();
        events.sort_unstable_by(|a, b| a.0.cmp(&b.0).then_with(|| b.1.cmp(&a.1)));

        let mut active_caps = [0u32; 256];
        let mut event_idx = 0usize;

        for pair in x_cuts.windows(2) {
            let ax = pair[0];
            let bx = pair[1];

            while event_idx < events.len() && events[event_idx].0 <= ax {
                let (_, delta, cap) = events[event_idx];
                let idx = usize::from(cap);
                if delta > 0 {
                    active_caps[idx] += 1;
                } else {
                    active_caps[idx] = active_caps[idx].saturating_sub(1);
                }
                event_idx += 1;
            }

            if ax >= bx || active_caps[0] > 0 {
                continue;
            }

            let mut clearance =
                monitor_vertical_clearance(&scene.monitors, ax, y, max_drift_height, y_spans);
            if clearance == 0 {
                continue;
            }

            for (cap, &count) in active_caps
                .iter()
                .enumerate()
                .take(usize::from(clearance))
                .skip(1)
            {
                if count > 0 {
                    clearance = cap as u8;
                    break;
                }
            }

            let seg_scale = if monitor_scales.is_empty() {
                fallback_scale
            } else {
                let mid_x = (i64::from(ax) + i64::from(bx)) as f32 * 0.5;
                crate::resolve_scale_for_point(
                    monitor_scales,
                    fallback_scale,
                    mid_x,
                    y.saturating_sub(1) as f32,
                )
            };
            if surface.kind == SurfaceKind::DesktopIcon {
                let icon_cap = (9.0 * seg_scale).round().clamp(4.0, 255.0) as u8;
                clearance = clearance.min(icon_cap);
            }
            let seg_scale_milli = if monitor_scales.is_empty() {
                0u16
            } else {
                (seg_scale * 1000.0).round() as u16
            };

            if let Some(prev) = out.last_mut()
                && prev.owner == surface.id
                && prev.z_index == z_index
                && prev.y == y
                && prev.x1 == ax
                && prev.max_height == clearance
                && last_scale_milli == Some(seg_scale_milli)
            {
                prev.x1 = bx;
            } else {
                out.push(ExposedLedge {
                    owner: surface.id,
                    z_index,
                    x0: ax,
                    x1: bx,
                    y,
                    max_height: clearance,
                });
                last_scale_milli = Some(seg_scale_milli);
            }
        }
    }
}

fn monitor_vertical_clearance(
    monitors: &[wf_core::Rect],
    x: i32,
    y: i32,
    max_drift_height: u8,
    y_spans: &mut Vec<(i32, i32)>,
) -> u8 {
    y_spans.clear();
    for monitor in monitors {
        if !monitor.is_empty() && x >= monitor.left && x < monitor.right {
            y_spans.push((monitor.top, monitor.bottom));
        }
    }
    if y_spans.is_empty() {
        return 0;
    }

    y_spans.sort_unstable_by_key(|&(top, bottom)| (top, bottom));
    let mut write = 0;
    for read in 1..y_spans.len() {
        let (top, bottom) = y_spans[read];
        // Merge overlapping or touching vertical monitor spans so stacked seams stay intact.
        if top <= y_spans[write].1 {
            y_spans[write].1 = y_spans[write].1.max(bottom);
        } else {
            write += 1;
            y_spans[write] = (top, bottom);
        }
    }
    y_spans.truncate(write + 1);

    let Some(probe_y) = y.checked_sub(1) else {
        return 0;
    };

    for &(top, bottom) in y_spans.iter() {
        if probe_y >= top && y < bottom {
            return (i64::from(y) - i64::from(top)).clamp(0, i64::from(max_drift_height)) as u8;
        }
    }
    0
}
