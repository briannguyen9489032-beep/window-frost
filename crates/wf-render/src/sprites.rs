//! Procedural 16x16 snowflake alpha sprites (original, zero third-party assets).

pub const SPRITE_SIZE: usize = 16;
pub const SPRITE_COUNT: usize = 4;

pub type SpriteMask = [u8; SPRITE_SIZE * SPRITE_SIZE];

/// Builds the 4 procedural snowflake sprite alpha masks.
pub fn build_sprites() -> [SpriteMask; SPRITE_COUNT] {
    [
        build_powder_disc(),
        build_crystal_star(),
        build_frosted_diamond(),
        build_ringed_flake(),
    ]
}

fn build_powder_disc() -> SpriteMask {
    let mut mask = [0u8; SPRITE_SIZE * SPRITE_SIZE];
    for y in 0..SPRITE_SIZE {
        for x in 0..SPRITE_SIZE {
            let dx = x as f32 + 0.5 - 8.0;
            let dy = y as f32 + 0.5 - 8.0;
            let dist = (dx * dx + dy * dy).sqrt() / 7.5;
            let alpha = if dist >= 1.0 {
                0.0
            } else {
                let s = 1.0 - dist;
                (s * s) * 255.0
            };
            mask[y * SPRITE_SIZE + x] = alpha.round() as u8;
        }
    }
    mask
}

fn build_crystal_star() -> SpriteMask {
    let mut mask = [0u8; SPRITE_SIZE * SPRITE_SIZE];
    for y in 0..SPRITE_SIZE {
        for x in 0..SPRITE_SIZE {
            let dx = x as f32 + 0.5 - 8.0;
            let dy = y as f32 + 0.5 - 8.0;
            let r = (dx * dx + dy * dy).sqrt();
            if r > 7.5 {
                continue;
            }
            let angle = dy.atan2(dx);
            let spokes = (angle * 6.0).cos().abs().powf(3.0);
            let core = (1.0 - r / 3.2).max(0.0);
            let radial = (1.0 - r / 7.5).max(0.0);
            let intensity = (core + spokes * radial * 0.9).min(1.0);
            mask[y * SPRITE_SIZE + x] = (intensity * 255.0).round() as u8;
        }
    }
    mask
}

fn build_frosted_diamond() -> SpriteMask {
    let mut mask = [0u8; SPRITE_SIZE * SPRITE_SIZE];
    for y in 0..SPRITE_SIZE {
        for x in 0..SPRITE_SIZE {
            let dx = (x as f32 + 0.5 - 8.0).abs();
            let dy = (y as f32 + 0.5 - 8.0).abs();
            let manhattan = (dx + dy) / 7.5;
            let euclid = (dx * dx + dy * dy).sqrt() / 7.5;
            let d = manhattan * 0.65 + euclid * 0.35;
            let alpha = (1.0 - d).clamp(0.0, 1.0).powf(1.3) * 255.0;
            mask[y * SPRITE_SIZE + x] = alpha.round() as u8;
        }
    }
    mask
}

fn build_ringed_flake() -> SpriteMask {
    let mut mask = [0u8; SPRITE_SIZE * SPRITE_SIZE];
    for y in 0..SPRITE_SIZE {
        for x in 0..SPRITE_SIZE {
            let dx = x as f32 + 0.5 - 8.0;
            let dy = y as f32 + 0.5 - 8.0;
            let r = (dx * dx + dy * dy).sqrt();
            if r > 7.5 {
                continue;
            }
            let center = (1.0 - r / 3.5).clamp(0.0, 1.0);
            let ring = (1.0 - ((r - 5.2).abs() / 1.8)).clamp(0.0, 1.0) * 0.85;
            let angle = dy.atan2(dx);
            let notches = 0.65 + 0.35 * (angle * 4.0).cos();
            let intensity = center.max(ring * notches).clamp(0.0, 1.0);
            mask[y * SPRITE_SIZE + x] = (intensity * 255.0).round() as u8;
        }
    }
    mask
}
