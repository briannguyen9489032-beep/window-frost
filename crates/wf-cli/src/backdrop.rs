//! Synthetic dark/light Windows desktop backdrops and window frames for visual QA.

use wf_core::{Rect, Scene, SurfaceKind};

/// Color palette for headless visual QA renders.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Theme {
    Dark,
    Light,
    Win11Light,
}

impl Theme {
    pub fn parse(value: &str) -> Result<Self, String> {
        match value {
            "dark" => Ok(Self::Dark),
            "light" => Ok(Self::Light),
            "win11-light" => Ok(Self::Win11Light),
            other => Err(format!(
                "unknown theme '{other}' (expected dark, light, or win11-light)"
            )),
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
            Theme::Win11Light => (
                (236.0 + 12.0 * fy).round() as u8,
                (242.0 + 9.0 * fy).round() as u8,
                (250.0 + 3.0 * fy).round() as u8,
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
            (SurfaceKind::Taskbar, Theme::Win11Light) => {
                ([243, 243, 243], [243, 243, 243], [214, 218, 224])
            }
            (SurfaceKind::DesktopIcon, Theme::Dark) => {
                ([64, 132, 206], [82, 152, 224], [110, 174, 238])
            }
            (SurfaceKind::DesktopIcon, Theme::Light | Theme::Win11Light) => {
                ([74, 144, 214], [96, 166, 234], [48, 108, 174])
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
            (_, Theme::Win11Light) => {
                let tint = ((idx % 2) as u8) * 7;
                (
                    [255, 255, 255],
                    [243 + tint, 243 + tint, 243 + tint],
                    [212, 216, 222],
                )
            }
        };

        let is_icon = surface.kind == SurfaceKind::DesktopIcon;
        let title_h = match surface.kind {
            SurfaceKind::Taskbar => 0,
            SurfaceKind::DesktopIcon => 10,
            SurfaceKind::AppWindow | SurfaceKind::MonitorBottom => 32,
        };
        for ly in y0..y1 {
            let local_win_y = (screen.top + ly as i32) - surface.rect.top;
            let row = ly * w * 4;
            for lx in x0..x1 {
                let gx = screen.left + lx as i32;
                let gy = screen.top + ly as i32;
                if is_icon {
                    let dx = (gx - surface.rect.left).min(surface.rect.right - 1 - gx);
                    let dy = (gy - surface.rect.top).min(surface.rect.bottom - 1 - gy);
                    if dx + dy < 2 {
                        continue;
                    }
                }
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

/// Draws a crisp high-contrast 12x16 arrow pointer over an RGBA buffer with outline for visual QA.
pub fn draw_cursor_arrow(rgba: &mut [u8], width: usize, height: usize, tip_x: i32, tip_y: i32) {
    const ARROW: [&[u8]; 16] = [
        b"#...........",
        b"##..........",
        b"#W#.........",
        b"#WW#........",
        b"#WWW#.......",
        b"#WWWW#......",
        b"#WWWWW#.....",
        b"#WWWWWW#....",
        b"#WWWWWWW#...",
        b"#WWWWWWWW#..",
        b"#WWWWW####..",
        b"#WW#WW#.....",
        b"#W#.#WW#....",
        b"##..#WW#....",
        b".....#W#....",
        b".....##.....",
    ];
    let Some(expected_len) = width.checked_mul(height).and_then(|px| px.checked_mul(4)) else {
        return;
    };
    if rgba.len() < expected_len {
        return;
    }

    for (row_idx, row_bytes) in ARROW.iter().enumerate() {
        let py = tip_y.saturating_add(row_idx as i32);
        if py < 0 || py >= height as i32 {
            continue;
        }
        let row_off = (py as usize) * width * 4;
        for (col_idx, &cell) in row_bytes.iter().enumerate() {
            if cell == b'.' {
                continue;
            }
            let px = tip_x.saturating_add(col_idx as i32);
            if px < 0 || px >= width as i32 {
                continue;
            }
            let off = row_off + (px as usize) * 4;
            let color = if cell == b'W' {
                [255, 255, 255, 255]
            } else {
                [18, 22, 28, 255]
            };
            rgba[off..off + 4].copy_from_slice(&color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::draw_cursor_arrow;

    #[test]
    fn draw_cursor_arrow_paints_in_bounds_and_clips_safely_at_edges() {
        let width = 32usize;
        let height = 24usize;
        let mut rgba = vec![0u8; width * height * 4];

        draw_cursor_arrow(&mut rgba, width, height, 8, 4);
        // Tip outline at (8, 4) and interior white fill at (9, 6).
        let tip_off = (4 * width + 8) * 4;
        let fill_off = (6 * width + 9) * 4;
        assert_eq!(&rgba[tip_off..tip_off + 4], &[18, 22, 28, 255]);
        assert_eq!(&rgba[fill_off..fill_off + 4], &[255, 255, 255, 255]);

        // Off-edge clipping must not panic or corrupt unrelated buffers.
        draw_cursor_arrow(&mut rgba, width, height, -4, -3);
        draw_cursor_arrow(&mut rgba, width, height, 28, 20);
    }

    #[test]
    fn win11_light_theme_renders_near_white_titlebar_and_body() {
        use super::{Theme, render_synthetic_backdrop};
        use wf_core::{Edge, Rect, Scene, WindowId, WindowSurface};

        let screen = Rect::new(0, 0, 160, 120);
        let scene = Scene {
            monitors: vec![screen],
            surfaces: vec![
                WindowSurface::taskbar(WindowId(1), Rect::new(0, 96, 160, 120), Edge::Top, true),
                WindowSurface::app(WindowId(2), Rect::new(20, 20, 140, 88), true),
            ],
            cursor: None,
        };
        let rgba = render_synthetic_backdrop(&scene, screen, Theme::parse("win11-light").unwrap());

        let px = |x: usize, y: usize| -> [u8; 4] {
            let off = (y * 160 + x) * 4;
            [rgba[off], rgba[off + 1], rgba[off + 2], rgba[off + 3]]
        };
        // Titlebar interior (idx=1 -> tint=7 -> #FAFAFA or #F3F3F3 depending on app idx)
        assert_eq!(px(60, 30), [250, 250, 250, 255]);
        // Window client body (#FFFFFF)
        assert_eq!(px(60, 60), [255, 255, 255, 255]);
        // Taskbar body (#F3F3F3)
        assert_eq!(px(60, 108), [243, 243, 243, 255]);
    }
}
