//! Where the player starts (#200): standing on the ground at the world's
//! origin, not dropped onto it from a fixed height.
//!
//! The browser spawned every world at `y = 24`. On a seed whose origin lies
//! low (`green hills`, ground near `y = 0.5`) the body fell 23 m and hit the
//! terrain heightfield at about 30 m/s, deep enough to wedge the capsule
//! between the heightfield's triangle edges, so it could not walk (and a
//! seed whose origin lay above 24 m would have started under the ground).
//! The spawn is the highest ground over the player's footprint plus a little
//! clearance, so the body settles onto the collision with a short drop; the
//! browser holds it there until Rapier has that collision.

use crate::TerrainSurface;

/// How far around the spawn the ground is sampled (metres): wider than the
/// player's capsule, so the drawn triangulation between lattice vertices
/// cannot rise above the spawn's feet.
pub const SPAWN_FOOTPRINT: f32 = 1.0;

/// The gap between the highest sampled ground and the player's feet
/// (metres): the body drops this far, slowly, onto its collision.
pub const SPAWN_CLEARANCE: f32 = 0.5;

/// The player's feet at `(x, z)`: [`SPAWN_CLEARANCE`] above the highest
/// ground within [`SPAWN_FOOTPRINT`]. Water is not ground: the player stands
/// on a river's bed, as its collision does.
pub fn spawn_point(surface: &TerrainSurface, x: f32, z: f32) -> [f32; 3] {
    let r = SPAWN_FOOTPRINT;
    let d = r * std::f32::consts::FRAC_1_SQRT_2;
    let ground = [
        (0.0, 0.0),
        (r, 0.0),
        (-r, 0.0),
        (0.0, r),
        (0.0, -r),
        (d, d),
        (d, -d),
        (-d, d),
        (-d, -d),
    ]
    .iter()
    .map(|(dx, dz)| surface.height(x + dx, z + dz))
    .fold(f32::MIN, f32::max);
    [x, ground + SPAWN_CLEARANCE, z]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::WorldConfig;

    const SEEDS: [&str; 8] = [
        "green hills",
        "canyon",
        "worldgen",
        "river valley",
        "alpine",
        "dunes",
        "archipelago",
        "seed:42",
    ];

    #[test]
    fn spawn_stands_just_above_the_ground_under_its_footprint() {
        for seed in SEEDS {
            let surface = TerrainSurface::new(WorldConfig::from_seed_text(seed));
            let [x, feet, z] = spawn_point(&surface, 0.0, 0.0);
            assert_eq!((x, z), (0.0, 0.0), "{seed}");
            assert!(feet.is_finite(), "{seed}: feet {feet}");
            // Clear of the ground anywhere under the capsule, finely sampled.
            let mut highest = f32::MIN;
            for i in -10..=10 {
                for j in -10..=10 {
                    let (dx, dz) = (i as f32 * 0.05, j as f32 * 0.05);
                    highest = highest.max(surface.height(dx, dz));
                }
            }
            assert!(
                feet > highest + 0.1,
                "{seed}: feet {feet} not clear of the ground {highest}"
            );
            // A short drop onto the ground, never the old fall from y = 24.
            let centre = surface.height(0.0, 0.0);
            assert!(
                feet - centre < 3.0,
                "{seed}: feet {feet} far above the ground {centre}"
            );
        }
    }

    #[test]
    fn spawn_is_deterministic() {
        for seed in SEEDS {
            let a = spawn_point(
                &TerrainSurface::new(WorldConfig::from_seed_text(seed)),
                0.0,
                0.0,
            );
            let b = spawn_point(
                &TerrainSurface::new(WorldConfig::from_seed_text(seed)),
                0.0,
                0.0,
            );
            assert_eq!(a.map(f32::to_bits), b.map(f32::to_bits), "{seed}");
        }
    }
}
