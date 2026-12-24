//! The `f32` noise and interpolation every generation layer samples: value noise and its fractal
//! sums on rust-kernels' lattices, per-cell uniform values and the smooth steps between them.
//! Each is a pure function of its key and position.

use hash_kernels::{cell_hash2, unit_f32};
use noise_kernels::{Lattice, value2_f32};

pub(crate) fn smoothstep(edge0: f32, edge1: f32, value: f32) -> f32 {
    let t = ((value - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Most octaves any [`fbm`] call sums.
const FBM_OCTAVES: usize = 5;

/// Octave lattices of the fbm keys this thread used last, by key: deriving them
/// costs two `stream_key`s per octave, a third of sampling the octave. A
/// pure memo, so results never depend on it.
fn octave_lattices(key: u64) -> [Lattice; FBM_OCTAVES] {
    type Slots = [Option<(u64, [Lattice; FBM_OCTAVES])>; 64];
    thread_local! {
        static SLOTS: std::cell::RefCell<Slots> = const { std::cell::RefCell::new([None; 64]) };
    }
    let slot = (key.wrapping_mul(hash_kernels::GOLDEN_GAMMA) >> 58) as usize;
    SLOTS.with_borrow_mut(|slots| match slots[slot] {
        Some((cached, lattices)) if cached == key => lattices,
        _ => {
            let root = Lattice::new(key);
            let lattices = std::array::from_fn(|octave| root.octave(octave as u32));
            slots[slot] = Some((key, lattices));
            lattices
        }
    })
}

pub(crate) fn fbm(mut x: f32, mut z: f32, key: u64, octaves: u32) -> f32 {
    debug_assert!(octaves as usize <= FBM_OCTAVES);
    let lattices = octave_lattices(key);
    let mut amplitude = 0.5;
    let mut total = 0.0;
    let mut normalization = 0.0;

    for octave in 0..octaves {
        total += value2_f32(&lattices[octave as usize], x, z) * amplitude;
        normalization += amplitude;
        x *= 2.03;
        z *= 2.03;
        amplitude *= 0.5;
    }

    total / normalization
}

/// Ridged multifractal in `0..1` (Musgrave, *Texturing and Modeling*, ch. 16):
/// sharp crests where the noise crosses zero, each octave weighted by the one
/// before so detail gathers on the ridges and the valleys stay smooth.
pub(crate) fn ridged_fbm(mut x: f32, mut z: f32, key: u64, octaves: u32) -> f32 {
    debug_assert!(octaves as usize <= FBM_OCTAVES);
    let lattices = octave_lattices(key);
    let (mut total, mut normalization) = (0.0, 0.0);
    let (mut amplitude, mut weight) = (0.5, 1.0_f32);
    for octave in 0..octaves {
        let crest = 1.0 - value2_f32(&lattices[octave as usize], x, z).abs();
        let signal = crest * crest * weight;
        total += signal * amplitude;
        normalization += amplitude;
        weight = (signal * 2.0).clamp(0.0, 1.0);
        x *= 2.03;
        z *= 2.03;
        amplitude *= 0.5;
    }
    total / normalization
}

/// Value noise in `-1..1` on the lattice of `key` (rust-kernels' `value2_f32`).
pub(crate) fn value_noise(x: f32, z: f32, key: u64) -> f32 {
    value2_f32(&Lattice::new(key), x, z)
}

/// Four independent uniform values in `0..1` for integer cell `(x, z)` in
/// `stream` of `key`: the lanes of rust-kernels' `cell_hash2`.
pub(crate) fn cell_units(x: i32, z: i32, key: u64, stream: u32) -> [f32; 4] {
    cell_hash2(key, x, z, stream).map(unit_f32)
}

/// One uniform value in `0..1` for integer cell `(x, z)` in `stream` of `key`.
pub(crate) fn hash_2d(x: i32, z: i32, key: u64, stream: u32) -> f32 {
    cell_units(x, z, key, stream)[0]
}

pub(crate) fn smooth(value: f32) -> f32 {
    value * value * (3.0 - 2.0 * value)
}

pub(crate) fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
