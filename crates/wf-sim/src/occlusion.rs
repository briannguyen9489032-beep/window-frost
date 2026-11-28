//! Front-to-back top-edge occlusion solver clipped to physical monitor spans
//! and upward vertical drift clearance beneath monitors and higher-z windows.

use wf_core::{Scene, WindowId};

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

/// Computes all unoccluded top-edge segments using [`DEFAULT_MAX_DRIFT_HEIGHT`].
pub fn compute_exposed_ledges(scene: &Scene) -> Vec<ExposedLedge> {
    compute_exposed_ledges_with_limit(scene, DEFAULT_MAX_DRIFT_HEIGHT)
}

/// Computes all unoccluded top-edge segments bounded by `max_drift_height`.
pub fn compute_exposed_ledges_with_limit(scene: &Scene, max_drift_height: u8) -> Vec<ExposedLedge> {
    if max_drift_height == 0 {
        return Vec::new();
    }

    let mut ledges: Vec<ExposedLedge> = Vec::new();
    let mut x_cuts: Vec<i32> = Vec::new();
    let mut y_spans: Vec<(i32, i32)> = Vec::new();

    for (z_index, surface) in scene.surfaces.iter().enumerate() {
        if !surface.can_settle || surface.rect.is_empty() {
            continue;
        }

        let y = surface.rect.top;
        let left = surface.rect.left;
        let right = surface.rect.right;
        let min_y = y.saturating_sub(i32::from(max_drift_height));

        x_cuts.clear();
        x_cuts.push(left);
        x_cuts.push(right);

        for monitor in &scene.monitors {
            if monitor.is_empty() || monitor.bottom <= min_y || monitor.top > y {
                continue;
            }
            x_cuts.push(monitor.left.clamp(left, right));
            x_cuts.push(monitor.right.clamp(left, right));
        }

        for front in &scene.surfaces[..z_index] {
            if front.rect.is_empty() || front.rect.top > y || front.rect.bottom <= min_y {
                continue;
            }
            x_cuts.push(front.rect.left.clamp(left, right));
            x_cuts.push(front.rect.right.clamp(left, right));
        }

        x_cuts.sort_unstable();
        x_cuts.dedup();

        for pair in x_cuts.windows(2) {
            let ax = pair[0];
            let bx = pair[1];
            if ax >= bx {
                continue;
            }

            let mut clearance =
                monitor_vertical_clearance(&scene.monitors, ax, y, max_drift_height, &mut y_spans);
            if clearance == 0 {
                continue;
            }

            for front in &scene.surfaces[..z_index] {
                if front.rect.is_empty() || ax < front.rect.left || ax >= front.rect.right {
                    continue;
                }
                if front.rect.top <= y && front.rect.bottom >= y {
                    clearance = 0;
                    break;
                }
                if front.rect.bottom < y {
                    let gap = y
                        .saturating_sub(front.rect.bottom)
                        .clamp(0, i32::from(u8::MAX)) as u8;
                    clearance = clearance.min(gap);
                }
            }

            if clearance == 0 {
                continue;
            }

            if let Some(prev) = ledges.last_mut()
                && prev.owner == surface.id
                && prev.z_index == z_index
                && prev.y == y
                && prev.x1 == ax
                && prev.max_height == clearance
            {
                prev.x1 = bx;
            } else {
                ledges.push(ExposedLedge {
                    owner: surface.id,
                    z_index,
                    x0: ax,
                    x1: bx,
                    y,
                    max_height: clearance,
                });
            }
        }
    }

    ledges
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
            return y.saturating_sub(top).clamp(0, i32::from(max_drift_height)) as u8;
        }
    }
    0
}
