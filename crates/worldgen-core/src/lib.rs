use serde::Serialize;

const DEFAULT_SIZE: f32 = 240.0;
const DEFAULT_RESOLUTION: u32 = 128;
const TREE_SPACING: f32 = 7.0;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorldSnapshot {
    pub seed: u32,
    pub size: f32,
    pub resolution: u32,
    pub positions: Vec<f32>,
    pub colors: Vec<f32>,
    pub indices: Vec<u32>,
    pub trees: Vec<WorldInstance>,
    pub rocks: Vec<WorldInstance>,
    pub spawn: [f32; 3],
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorldInstance {
    pub position: [f32; 3],
    pub rotation: f32,
    pub scale: f32,
}

pub fn generate_world(seed_text: &str) -> WorldSnapshot {
    let seed = hash_seed(seed_text);
    let size = DEFAULT_SIZE;
    let resolution = DEFAULT_RESOLUTION;
    let vertices_per_side = resolution + 1;
    let step = size / resolution as f32;
    let half = size * 0.5;

    let vertex_count = (vertices_per_side * vertices_per_side) as usize;
    let mut positions = Vec::with_capacity(vertex_count * 3);
    let mut colors = Vec::with_capacity(vertex_count * 3);

    for row in 0..vertices_per_side {
        let z = -half + row as f32 * step;
        for column in 0..vertices_per_side {
            let x = -half + column as f32 * step;
            let y = terrain_height(x, z, seed);
            let slope = terrain_slope(x, z, seed);
            let moisture = fbm(x * 0.018 + 41.0, z * 0.018 - 19.0, seed ^ 0x9e37_79b9, 4);

            positions.extend_from_slice(&[x, y, z]);
            colors.extend_from_slice(&terrain_color(y, slope, moisture));
        }
    }

    let mut indices = Vec::with_capacity((resolution * resolution * 6) as usize);
    for row in 0..resolution {
        for column in 0..resolution {
            let a = row * vertices_per_side + column;
            let b = a + 1;
            let c = a + vertices_per_side;
            let d = c + 1;
            indices.extend_from_slice(&[a, c, b, b, c, d]);
        }
    }

    let (trees, rocks) = generate_instances(size, seed);
    let spawn_y = terrain_height(0.0, 0.0, seed) + 4.0;

    WorldSnapshot {
        seed,
        size,
        resolution,
        positions,
        colors,
        indices,
        trees,
        rocks,
        spawn: [0.0, spawn_y, 0.0],
    }
}

fn generate_instances(size: f32, seed: u32) -> (Vec<WorldInstance>, Vec<WorldInstance>) {
    let mut trees = Vec::new();
    let mut rocks = Vec::new();
    let half = size * 0.5 - 5.0;
    let cells = ((size - 10.0) / TREE_SPACING).floor() as i32;

    for row in 0..cells {
        for column in 0..cells {
            let base_x = -half + (column as f32 + 0.5) * TREE_SPACING;
            let base_z = -half + (row as f32 + 0.5) * TREE_SPACING;
            let jitter_x = (hash_2d(column, row, seed ^ 0x51ed_270b) - 0.5) * TREE_SPACING * 0.72;
            let jitter_z = (hash_2d(column, row, seed ^ 0x68bc_21eb) - 0.5) * TREE_SPACING * 0.72;
            let x = base_x + jitter_x;
            let z = base_z + jitter_z;
            let y = terrain_height(x, z, seed);
            let slope = terrain_slope(x, z, seed);
            let moisture = fbm(x * 0.02, z * 0.02, seed ^ 0xa511_e9b3, 3);
            let choice = hash_2d(column, row, seed ^ 0x7f4a_7c15);

            if y > -3.5 && y < 10.5 && slope < 1.05 && moisture > -0.24 && choice > 0.28 {
                trees.push(WorldInstance {
                    position: [x, y, z],
                    rotation: hash_2d(column, row, seed ^ 0x243f_6a88) * std::f32::consts::TAU,
                    scale: 0.72 + hash_2d(column, row, seed ^ 0xb7e1_5163) * 0.82,
                });
            } else if slope < 1.8 && choice < 0.16 {
                rocks.push(WorldInstance {
                    position: [x, y + 0.18, z],
                    rotation: hash_2d(column, row, seed ^ 0x1319_8a2e) * std::f32::consts::TAU,
                    scale: 0.42 + hash_2d(column, row, seed ^ 0x0370_7344) * 1.2,
                });
            }
        }
    }

    (trees, rocks)
}

fn terrain_height(x: f32, z: f32, seed: u32) -> f32 {
    let warp_x = fbm(x * 0.006, z * 0.006, seed ^ 0x85eb_ca6b, 3) * 22.0;
    let warp_z = fbm(x * 0.006 + 73.0, z * 0.006 - 41.0, seed ^ 0xc2b2_ae35, 3) * 22.0;
    let wx = x + warp_x;
    let wz = z + warp_z;

    let broad = fbm(wx * 0.008, wz * 0.008, seed, 5) * 8.5;
    let detail = fbm(wx * 0.026, wz * 0.026, seed ^ 0x27d4_eb2f, 4) * 2.6;
    let ridge_noise = fbm(wx * 0.013 - 80.0, wz * 0.013 + 110.0, seed ^ 0x1656_67b1, 4);
    let ridges = (1.0 - ridge_noise.abs()).powi(3) * 7.0 - 2.2;
    let continental = value_noise(x * 0.0035, z * 0.0035, seed ^ 0xd3a2_646c) * 4.5;

    broad + detail + ridges + continental
}

fn terrain_slope(x: f32, z: f32, seed: u32) -> f32 {
    let epsilon = 1.0;
    let dx = terrain_height(x + epsilon, z, seed) - terrain_height(x - epsilon, z, seed);
    let dz = terrain_height(x, z + epsilon, seed) - terrain_height(x, z - epsilon, seed);
    ((dx * dx + dz * dz).sqrt()) / (2.0 * epsilon)
}

fn terrain_color(height: f32, slope: f32, moisture: f32) -> [f32; 3] {
    if height > 12.0 {
        return [0.72, 0.73, 0.70];
    }
    if height > 8.0 || slope > 1.35 {
        return [0.39, 0.38, 0.34];
    }
    if height < -2.0 {
        return [0.56, 0.52, 0.34];
    }
    if moisture > 0.2 {
        [0.18, 0.42, 0.18]
    } else if moisture < -0.35 {
        [0.42, 0.46, 0.22]
    } else {
        [0.27, 0.49, 0.20]
    }
}

fn fbm(mut x: f32, mut z: f32, seed: u32, octaves: u32) -> f32 {
    let mut amplitude = 0.5;
    let mut total = 0.0;
    let mut normalization = 0.0;

    for octave in 0..octaves {
        total += value_noise(x, z, seed.wrapping_add(octave.wrapping_mul(0x9e37_79b9))) * amplitude;
        normalization += amplitude;
        x *= 2.03;
        z *= 2.03;
        amplitude *= 0.5;
    }

    total / normalization
}

fn value_noise(x: f32, z: f32, seed: u32) -> f32 {
    let x0 = x.floor() as i32;
    let z0 = z.floor() as i32;
    let tx = smooth(x - x.floor());
    let tz = smooth(z - z.floor());

    let a = hash_2d(x0, z0, seed) * 2.0 - 1.0;
    let b = hash_2d(x0 + 1, z0, seed) * 2.0 - 1.0;
    let c = hash_2d(x0, z0 + 1, seed) * 2.0 - 1.0;
    let d = hash_2d(x0 + 1, z0 + 1, seed) * 2.0 - 1.0;

    lerp(lerp(a, b, tx), lerp(c, d, tx), tz)
}

fn hash_2d(x: i32, z: i32, seed: u32) -> f32 {
    let mut value =
        seed ^ (x as u32).wrapping_mul(0x9e37_79b1) ^ (z as u32).wrapping_mul(0x85eb_ca77);
    value ^= value >> 16;
    value = value.wrapping_mul(0x7feb_352d);
    value ^= value >> 15;
    value = value.wrapping_mul(0x846c_a68b);
    value ^= value >> 16;
    value as f32 / u32::MAX as f32
}

fn hash_seed(value: &str) -> u32 {
    let mut hash = 0x811c_9dc5_u32;
    for byte in value.as_bytes() {
        hash ^= u32::from(*byte);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    hash
}

fn smooth(value: f32) -> f32 {
    value * value * (3.0 - 2.0 * value)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generation_is_deterministic() {
        let first = generate_world("same seed");
        let second = generate_world("same seed");

        assert_eq!(first.seed, second.seed);
        assert_eq!(first.positions, second.positions);
        assert_eq!(first.indices, second.indices);
        assert_eq!(first.trees.len(), second.trees.len());
        assert_eq!(first.rocks.len(), second.rocks.len());
    }

    #[test]
    fn different_seeds_change_the_world() {
        let first = generate_world("alpha");
        let second = generate_world("beta");

        assert_ne!(first.seed, second.seed);
        assert_ne!(first.positions, second.positions);
    }

    #[test]
    fn mesh_has_expected_shape() {
        let world = generate_world("mesh");
        let vertices_per_side = world.resolution + 1;

        assert_eq!(
            world.positions.len(),
            (vertices_per_side * vertices_per_side * 3) as usize
        );
        assert_eq!(world.colors.len(), world.positions.len());
        assert_eq!(
            world.indices.len(),
            (world.resolution * world.resolution * 6) as usize
        );
    }
}
