//! Synthetic dark/light Windows desktop backdrops and window frames for visual QA.

use wf_core::{Rect, Scene, SurfaceKind};

/// Color palette for headless visual QA renders.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Theme {
    Dark,
    Light,
}

impl Theme {
    pub fn parse(value: &str) -> Result<Self, String> {
        match value {
            "dark" => Ok(Self::Dark),
            "light" => Ok(Self::Light),
            other => Err(format!("unknown theme '{other}' (expected dark or light)")),
        }
    }
}

/// Renders an opaque RGBA synthetic desktop background with window chrome matching `scene`.
pub fn render_synthetic_backdrop(scene: &Scene, screen: Rect, theme: Theme) -> Vec<u8> {
    let w = screen.width().max(0) as usize;
    let h = screen.height().max(0) as usize;
    let mut rgba = vec![0u8; w * h * 4];

    // Gradient wallpaper background.
    for ly in 0..h {
        let fy = if h <= 1 {
            0.0
        } else {
            ly as f32 / (h - 1) as f32
        };
        let (r, g, b) = match theme {
            Theme::Dark => (
                (16.0 + 10.0 * fy).round() as u8,
                (26.0 + 18.0 * fy).round() as u8,
                (46.0 + 28.0 * fy).round() as u8,
            ),
            Theme::Light => (
                (198.0 + 24.0 * fy).round() as u8,
                (218.0 + 20.0 * fy).round() as u8,
                (240.0 + 12.0 * fy).round() as u8,
            ),
        };
        let row = ly * w * 4;
        for lx in 0..w {
            let off = row + lx * 4;
            rgba[off] = r;
            rgba[off + 1] = g;
            rgba[off + 2] = b;
            rgba[off + 3] = 255;
        }
    }

    // Paint surfaces back-to-front so higher-z windows overlap properly.
    for (idx, surface) in scene.surfaces.iter().enumerate().rev() {
        let Some(clipped) = surface.rect.intersect(screen) else {
            continue;
        };
        let x0 = (clipped.left - screen.left) as usize;
        let y0 = (clipped.top - screen.top) as usize;
        let x1 = (clipped.right - screen.left) as usize;
        let y1 = (clipped.bottom - screen.top) as usize;

        let (body, titlebar, border) = match (surface.kind, theme) {
            (SurfaceKind::Taskbar, Theme::Dark) => ([24, 28, 36], [24, 28, 36], [62, 70, 84]),
            (SurfaceKind::Taskbar, Theme::Light) => {
                ([226, 232, 240], [226, 232, 240], [180, 190, 204])
            }
            (_, Theme::Dark) => {
                let tint = ((idx % 3) as u8) * 10;
                (
                    [34 + tint, 40 + tint, 52 + tint],
                    [44 + tint, 54 + tint, 72 + tint],
                    [90, 104, 128],
                )
            }
            (_, Theme::Light) => {
                let tint = ((idx % 3) as u8) * 6;
                (
                    [246 - tint, 248 - tint, 252 - tint],
                    [230 - tint, 236 - tint, 244 - tint],
                    [156, 168, 184],
                )
            }
        };

        let title_h = if surface.kind == SurfaceKind::Taskbar {
            0
        } else {
            32
        };
        for ly in y0..y1 {
            let local_win_y = (screen.top + ly as i32) - surface.rect.top;
            let row = ly * w * 4;
            for lx in x0..x1 {
                let gx = screen.left + lx as i32;
                let gy = screen.top + ly as i32;
                let is_border = gx == surface.rect.left
                    || gx + 1 == surface.rect.right
                    || gy == surface.rect.top
                    || gy + 1 == surface.rect.bottom;
                let color = if is_border {
                    border
                } else if local_win_y < title_h {
                    titlebar
                } else {
                    body
                };
                let off = row + lx * 4;
                rgba[off] = color[0];
                rgba[off + 1] = color[1];
                rgba[off + 2] = color[2];
                rgba[off + 3] = 255;
            }
        }
    }

    rgba
}
