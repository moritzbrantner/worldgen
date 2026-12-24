//! The natural land before water carves it: its climate, the biome the climate gives and the
//! height, blended across biomes so that no climate threshold steps the ground.

use hash_kernels::stream_key;
use serde::Serialize;

use crate::{
    Layer,
    noise::{fbm, value_noise},
    seeds::SeedField,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[repr(u8)]
pub enum Biome {
    Plains = 0,
    Forest = 1,
    Drylands = 2,
    Alpine = 3,
    Tundra = 4,
}

/// Climate fields of the natural terrain at one point, each roughly in `-1..=1`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Climate {
    pub temperature: f32,
    pub moisture: f32,
    pub continentalness: f32,
    pub ruggedness: f32,
}

pub(crate) fn terrain_height(x: f32, z: f32, field: &SeedField) -> f32 {
    let climate = climate_at(x, z, field.shared(Layer::Terrain));
    terrain_height_with_climate(x, z, field, climate)
}

/// Climate, domain warp and continental swell are shared world context; the
/// relief (broad hills, detail, ridges, biome texture) is local terrain,
/// blended across area borders (`docs/seeds.md`).
pub(crate) fn terrain_height_with_climate(
    x: f32,
    z: f32,
    field: &SeedField,
    climate: Climate,
) -> f32 {
    let shared = field.shared(Layer::Terrain);
    let warp_x = fbm(x * 0.006, z * 0.006, stream_key(shared, 0x85eb_ca6b), 3) * 22.0;
    let warp_z = fbm(
        x * 0.006 + 73.0,
        z * 0.006 - 41.0,
        stream_key(shared, 0xc2b2_ae35),
        3,
    ) * 22.0;
    let wx = x + warp_x;
    let wz = z + warp_z;

    let weights = field.biomes.weights(climate);
    let [broad, detail, ridges, texture] = field.terrain_relief(x, z, |seed| {
        let broad = fbm(wx * 0.008, wz * 0.008, seed, 5) * 8.5;
        let detail = fbm(wx * 0.026, wz * 0.026, stream_key(seed, 0x27d4_eb2f), 4) * 2.6;
        let ridge_noise = fbm(
            wx * 0.013 - 80.0,
            wz * 0.013 + 110.0,
            stream_key(seed, 0x1656_67b1),
            4,
        );
        let ridges = (1.0 - ridge_noise.abs()).powi(3) * 7.0 - 2.2;
        // A climate interior only pays for its own detail field.
        let mut texture = 0.;
        for (biome, weight) in weights {
            if weight == 0. {
                continue;
            }
            texture += weight
                * match biome {
                    Biome::Plains => fbm(x * 0.035, z * 0.035, stream_key(seed, 0xa1), 2) * 0.8,
                    Biome::Forest => fbm(x * 0.022, z * 0.022, stream_key(seed, 0xb2), 3) * 1.5,
                    Biome::Drylands => fbm(x * 0.075, z * 0.018, stream_key(seed, 0xc3), 2) * 2.0,
                    Biome::Alpine => 0.0,
                    Biome::Tundra => fbm(x * 0.012, z * 0.012, stream_key(seed, 0xd4), 2) * 1.2,
                };
        }
        [broad, detail, ridges, texture]
    });
    let continental = value_noise(x * 0.0035, z * 0.0035, stream_key(shared, 0xd3a2_646c)) * 4.5;

    let base = broad + detail + ridges + continental;
    let relief: f32 = weights
        .into_iter()
        .map(|(biome, weight)| {
            weight
                * match biome {
                    Biome::Plains => base * 0.62,
                    Biome::Forest => base * 0.82,
                    Biome::Drylands => base * 0.48,
                    Biome::Alpine => base * (1.35 + climate.ruggedness * 0.45) + ridges.abs() * 5.0,
                    Biome::Tundra => base * 0.9,
                }
        })
        .sum();
    relief + texture
}

pub(crate) fn climate_at(x: f32, z: f32, seed: u64) -> Climate {
    Climate {
        temperature: fbm(
            x * 0.0018 + 130.0,
            z * 0.0018 - 90.0,
            stream_key(seed, 0x6d2b_79f5),
            4,
        ),
        moisture: fbm(
            x * 0.0022 - 210.0,
            z * 0.0022 + 70.0,
            stream_key(seed, 0x9e37_79b9),
            4,
        ),
        continentalness: fbm(x * 0.0013, z * 0.0013, stream_key(seed, 0xd3a2_646c), 4),
        ruggedness: fbm(
            x * 0.0031 + 55.0,
            z * 0.0031 - 30.0,
            stream_key(seed, 0x27d4_eb2f),
            3,
        ),
    }
}
