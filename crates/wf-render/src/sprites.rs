//! Procedural 32x32 snowflake alpha sprites (original, zero third-party assets).

pub const SPRITE_SIZE: usize = 32;
pub const SPRITE_COUNT: usize = 4;

pub type SpriteMask = [u8; SPRITE_SIZE * SPRITE_SIZE];

/// Builds 4 procedural 32x32 snowflake alpha masks.
pub fn build_sprites() -> [SpriteMask; SPRITE_COUNT] {
    [
        build_soft_bokeh_orb(),
        build_winter_crystal_star(),
        build_hex_frost_crystal(),
        build_ice_sparkle_mote(),
    ]
}

fn build_soft_bokeh_orb() -> SpriteMask {
    let mut mask = [0u8; SPRITE_SIZE * SPRITE_SIZE];
    let center = 16.0f32;
    let max_r = 14.5f32;
    for y in 0..SPRITE_SIZE {
        for x in 0..SPRITE_SIZE {
            let dx = x as f32 + 0.5 - center;
            let dy = y as f32 + 0.5 - center;
            let d = (dx * dx + dy * dy).sqrt() / max_r;
            let alpha = if d >= 1.0 {
                0.0
            } else {
                let s = 1.0 - d * d;
                s.powf(2.2) * 255.0
            };
            mask[y * SPRITE_SIZE + x] = alpha.round() as u8;
        }
    }
    mask
}

fn build_winter_crystal_star() -> SpriteMask {
    let mut mask = [0u8; SPRITE_SIZE * SPRITE_SIZE];
    let center = 16.0f32;
    let max_r = 14.5f32;
    for y in 0..SPRITE_SIZE {
        for x in 0..SPRITE_SIZE {
            let dx = x as f32 + 0.5 - center;
            let dy = y as f32 + 0.5 - center;
            let r = (dx * dx + dy * dy).sqrt();
            if r >= max_r {
                continue;
            }
            let angle = dy.atan2(dx);
            let arms = (angle * 3.0).cos().abs().powf(8.0);
            let barbs = (angle * 6.0).cos().abs().powf(5.0)
                * (1.0 - ((r - 8.5).abs() / 4.0)).clamp(0.0, 1.0);
            let core = (1.0 - (r / 4.8)).clamp(0.0, 1.0).powf(1.5);
            let radial = (1.0 - (r / max_r)).clamp(0.0, 1.0);
            let halo = radial.powf(2.4) * 0.35;
            let intensity = (core + halo + (arms * 0.85 + barbs * 0.55) * radial).clamp(0.0, 1.0);
            mask[y * SPRITE_SIZE + x] = (intensity * 255.0).round() as u8;
        }
    }
    mask
}

fn build_hex_frost_crystal() -> SpriteMask {
    let mut mask = [0u8; SPRITE_SIZE * SPRITE_SIZE];
    let center = 16.0f32;
    let max_r = 14.0f32;
    let sqrt3_over_2 = 0.866_025_4f32;
    for y in 0..SPRITE_SIZE {
        for x in 0..SPRITE_SIZE {
            let px = (x as f32 + 0.5 - center).abs();
            let py = (y as f32 + 0.5 - center).abs();
            let hex_d = (px * sqrt3_over_2 + py * 0.5).max(py) / max_r;
            if hex_d >= 1.0 {
                continue;
            }
            let r = (px * px + py * py).sqrt() / max_r;
            let facet = (1.0 - hex_d).clamp(0.0, 1.0).powf(1.4);
            let core = (1.0 - r * 1.4).clamp(0.0, 1.0).powf(1.8) * 0.45;
            let intensity = (facet * 0.78 + core).clamp(0.0, 1.0);
            mask[y * SPRITE_SIZE + x] = (intensity * 255.0).round() as u8;
        }
    }
    mask
}

fn build_ice_sparkle_mote() -> SpriteMask {
    let mut mask = [0u8; SPRITE_SIZE * SPRITE_SIZE];
    let center = 16.0f32;
    let max_r = 13.5f32;
    for y in 0..SPRITE_SIZE {
        for x in 0..SPRITE_SIZE {
            let dx = x as f32 + 0.5 - center;
            let dy = y as f32 + 0.5 - center;
            let r = (dx * dx + dy * dy).sqrt();
            if r >= max_r {
                continue;
            }
            let radial = (1.0 - r / max_r).clamp(0.0, 1.0);
            let core = (1.0 - r / 5.0).clamp(0.0, 1.0).powf(1.4);
            let cross = ((dx.abs() / (r + 1.0)).powf(5.0) + (dy.abs() / (r + 1.0)).powf(5.0))
                .clamp(0.0, 1.0)
                * radial.powf(1.2)
                * 0.6;
            let intensity = (core + radial.powf(2.6) * 0.55 + cross).clamp(0.0, 1.0);
            mask[y * SPRITE_SIZE + x] = (intensity * 255.0).round() as u8;
        }
    }
    mask
}
