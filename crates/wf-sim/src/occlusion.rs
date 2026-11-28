//! Front-to-back top-edge occlusion solver clipped to physical monitor spans.

use wf_core::{Scene, WindowId};

/// Exposed horizontal span `[x0, x1)` along a window's top edge `y`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExposedLedge {
    pub owner: WindowId,
    pub z_index: usize,
    pub x0: i32,
    pub x1: i32,
    pub y: i32,
}

/// Computes all unoccluded top-edge segments for settleable surfaces on visible monitors.
pub fn compute_exposed_ledges(scene: &Scene) -> Vec<ExposedLedge> {
    let mut ledges = Vec::new();
    let mut spans: Vec<(i32, i32)> = Vec::new();

    for (z_index, surface) in scene.surfaces.iter().enumerate() {
        if !surface.can_settle || surface.rect.is_empty() {
            continue;
        }

        let y = surface.rect.top;
        spans.clear();

        // Clip the window's top edge to monitors that actually cover `y`.
        for monitor in &scene.monitors {
            if monitor.is_empty() || y < monitor.top || y >= monitor.bottom {
                continue;
            }
            let x0 = surface.rect.left.max(monitor.left);
            let x1 = surface.rect.right.min(monitor.right);
            if x0 < x1 {
                spans.push((x0, x1));
            }
        }

        merge_sorted_spans(&mut spans);
        if spans.is_empty() {
            continue;
        }

        // Subtract every front surface (including non-settleable occluders) covering `y`.
        for front in &scene.surfaces[..z_index] {
            if front.rect.is_empty() || y < front.rect.top || y >= front.rect.bottom {
                continue;
            }
            subtract_span(&mut spans, front.rect.left, front.rect.right);
            if spans.is_empty() {
                break;
            }
        }

        for &(x0, x1) in &spans {
            ledges.push(ExposedLedge {
                owner: surface.id,
                z_index,
                x0,
                x1,
                y,
            });
        }
    }

    ledges
}

fn merge_sorted_spans(spans: &mut Vec<(i32, i32)>) {
    if spans.len() <= 1 {
        return;
    }
    spans.sort_unstable_by_key(|&(x0, x1)| (x0, x1));
    let mut write = 0;
    for read in 1..spans.len() {
        let (x0, x1) = spans[read];
        if x0 <= spans[write].1 {
            spans[write].1 = spans[write].1.max(x1);
        } else {
            write += 1;
            spans[write] = (x0, x1);
        }
    }
    spans.truncate(write + 1);
}

fn subtract_span(spans: &mut Vec<(i32, i32)>, cut_x0: i32, cut_x1: i32) {
    if cut_x0 >= cut_x1 || spans.is_empty() {
        return;
    }

    let mut out = Vec::with_capacity(spans.len() + 1);
    for &(x0, x1) in spans.iter() {
        if cut_x1 <= x0 || cut_x0 >= x1 {
            out.push((x0, x1));
        } else {
            if x0 < cut_x0 {
                out.push((x0, cut_x0));
            }
            if cut_x1 < x1 {
                out.push((cut_x1, x1));
            }
        }
    }
    *spans = out;
}
