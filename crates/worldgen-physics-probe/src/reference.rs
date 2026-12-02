//! A fixed reference workload whose inputs are exact on every target, for comparing the probe
//! natively and in WASM.
//!
//! `worldgen-core` samples with `f32` `sin`, which may round differently between targets, so
//! generated chunks are not bit-identical inputs across targets. This workload instead builds
//! 3×3 chunks around the origin (negative coordinates included) at the near-field resolution
//! from integer millimetre heights on the same global lattice, adds one overhang, loads the
//! chunks in a scrambled order, and then casts ground rays (seams and corners included), capsule
//! sweeps, and steps the probe's bodies and characters. Its digest covers every result bit.

use serde::Serialize;

use crate::{ChunkGeometry, PhysicsProbe, ProbeDiagnostics, ProbeError, Real, V};

/// Chunk size and resolution of the near field (`worldgen-runtime`: 64 m, 32 cells).
pub const CHUNK_SIZE: f32 = 64.0;
pub const RESOLUTION: u32 = 32;
const STEPS: u32 = 240;
const RAYS_PER_SIDE: u32 = 49;

/// The chunk load order: neither row- nor key-ordered.
pub const LOAD_ORDER: [(i32, i32); 9] = [
    (0, 0),
    (1, -1),
    (-1, 1),
    (0, -1),
    (-1, -1),
    (1, 1),
    (-1, 0),
    (1, 0),
    (0, 1),
];

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReferenceReport {
    /// FNV-1a over every ray, sweep and body result bit, as hex.
    pub digest: String,
    pub rays: u32,
    pub ray_hits: u32,
    pub overhang_hits: u32,
    pub sweeps: u32,
    pub sweep_hits: u32,
    pub steps: u32,
    pub final_step: ProbeDiagnostics,
}

/// A chunk of the reference terrain: positions, then overhang positions and indices.
pub fn reference_chunk(chunk_x: i32, chunk_z: i32) -> (Vec<f32>, Vec<f32>, Vec<u32>) {
    let side = RESOLUTION as i64 + 1;
    let step = CHUNK_SIZE / RESOLUTION as f32;
    let mut positions = Vec::with_capacity((side * side * 3) as usize);
    for row in 0..side {
        let j = i64::from(chunk_z) * i64::from(RESOLUTION) + row;
        for column in 0..side {
            let i = i64::from(chunk_x) * i64::from(RESOLUTION) + column;
            positions.extend_from_slice(&[
                lattice(i, step),
                millimetres(i, j) as f32 / 1000.0,
                lattice(j, step),
            ]);
        }
    }
    let (overhang_positions, overhang_indices) = if (chunk_x, chunk_z) == (-1, 0) {
        reference_overhang(-64.0, -3.2, 0.0)
    } else {
        (Vec::new(), Vec::new())
    };
    (positions, overhang_positions, overhang_indices)
}

/// A chunk lattice coordinate, as `worldgen_core::lattice_coordinate` computes it.
fn lattice(index: i64, step: f32) -> f32 {
    index as f32 * step - CHUNK_SIZE * 0.5
}

/// Rolling integer terrain: a broad slope plus hashed millimetre relief.
fn millimetres(i: i64, j: i64) -> i64 {
    let hash = (i.wrapping_mul(0x9e37_79b1) ^ j.wrapping_mul(0x85eb_ca77)).rem_euclid(1201);
    120 * i - 80 * j + hash - 600
}

/// Two supports and a roof (closed boxes), like `worldgen-core`'s overhangs, standing on the
/// reference ground at `(x, z)`, its supports sunk a metre below `ground`.
pub fn reference_overhang(x: f32, ground: f32, z: f32) -> (Vec<f32>, Vec<u32>) {
    let mut positions = Vec::new();
    let mut indices = Vec::new();
    for (cx, cy, sx, sy) in [
        (x - 4.6, ground + 2.25, 2.2, 6.5),
        (x + 4.6, ground + 2.25, 2.2, 6.5),
        (x, ground + 6.6, 11.4, 2.2),
    ] {
        let base = (positions.len() / 3) as u32;
        for (dx, dy, dz) in [
            (-1.0, -1.0, -1.0),
            (1.0, -1.0, -1.0),
            (1.0, 1.0, -1.0),
            (-1.0, 1.0, -1.0),
            (-1.0, -1.0, 1.0),
            (1.0, -1.0, 1.0),
            (1.0, 1.0, 1.0),
            (-1.0, 1.0, 1.0),
        ] {
            positions.extend_from_slice(&[cx + dx * sx * 0.5, cy + dy * sy * 0.5, z + dz * 5.0]);
        }
        for face in [
            [0, 2, 1, 0, 3, 2],
            [4, 5, 6, 4, 6, 7],
            [0, 1, 5, 0, 5, 4],
            [3, 6, 2, 3, 7, 6],
            [1, 2, 6, 1, 6, 5],
            [0, 4, 7, 0, 7, 3],
        ] {
            indices.extend(face.iter().map(|corner| base + corner));
        }
    }
    (positions, indices)
}

/// Loads the reference chunks into a fresh probe in [`LOAD_ORDER`].
pub fn reference_probe() -> Result<PhysicsProbe, ProbeError> {
    let mut probe = PhysicsProbe::new()?;
    for (chunk_x, chunk_z) in LOAD_ORDER {
        let (positions, overhang_positions, overhang_indices) = reference_chunk(chunk_x, chunk_z);
        probe.replace_chunk(ChunkGeometry {
            chunk_x,
            chunk_z,
            resolution: RESOLUTION,
            positions: &positions,
            overhang_positions: &overhang_positions,
            overhang_indices: &overhang_indices,
        })?;
    }
    Ok(probe)
}

/// Runs the reference workload.
pub fn run_reference() -> Result<ReferenceReport, ProbeError> {
    let mut probe = reference_probe()?;
    let mut digest = Digest::default();
    let mut report = ReferenceReport {
        digest: String::new(),
        rays: 0,
        ray_hits: 0,
        overhang_hits: 0,
        sweeps: 0,
        sweep_hits: 0,
        steps: STEPS,
        final_step: probe.step()?,
    };
    // Rays on a grid spanning the 3×3 chunks edge to edge: every seam and corner is sampled.
    let span = CHUNK_SIZE * 3.0;
    let start = -CHUNK_SIZE * 1.5;
    for row in 0..RAYS_PER_SIDE {
        for column in 0..RAYS_PER_SIDE {
            let x = start + span * column as Real / (RAYS_PER_SIDE - 1) as Real;
            let z = start + span * row as Real / (RAYS_PER_SIDE - 1) as Real;
            report.rays += 1;
            let hit = probe.ground_ray(x, z, 200.0, 400.0)?;
            if let Some(hit) = hit {
                report.ray_hits += 1;
                report.overhang_hits += u32::from(hit.kind == crate::ShapeKind::Overhang);
                digest.hit(&hit);
            }
            report.sweeps += 1;
            let sweep = probe.capsule_sweep(
                V(x, 200.0, z),
                V(0.0, -400.0, 0.0),
                crate::CHARACTER_HALF_SEGMENT,
                crate::CHARACTER_RADIUS,
            )?;
            if let Some(sweep) = sweep {
                report.sweep_hits += 1;
                digest.hit(&sweep);
            }
        }
    }
    probe.recenter([-20.0, 2.0, 12.0])?;
    for _ in 0..STEPS {
        report.final_step = probe.step()?;
    }
    for (key, position) in probe.moving_positions() {
        digest.word64(key);
        position.iter().for_each(|value| digest.real(*value));
    }
    digest.word64(u64::from(report.final_step.contact_points));
    digest.word64(u64::from(report.final_step.grounded_characters));
    report.digest = format!("{:016x}", digest.0);
    Ok(report)
}

struct Digest(u64);

impl Default for Digest {
    fn default() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }
}

impl Digest {
    fn word64(&mut self, word: u64) {
        for byte in word.to_le_bytes() {
            self.0 ^= u64::from(byte);
            self.0 = self.0.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }

    fn real(&mut self, value: Real) {
        self.word64(u64::from(value.to_bits()));
    }

    fn hit(&mut self, hit: &crate::TerrainHit) {
        self.word64(crate::shape_key(hit.kind, hit.chunk_x, hit.chunk_z));
        self.word64(hit.triangle.map_or(u64::MAX, u64::from));
        hit.point.iter().for_each(|value| self.real(*value));
        hit.normal.iter().for_each(|value| self.real(*value));
        self.real(hit.fraction);
    }
}
