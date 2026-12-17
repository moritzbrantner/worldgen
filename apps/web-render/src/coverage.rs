//! Diagnostics only. A blade list is appended on the GPU in arbitrary order.
//! Compare the roots, independent of wind, append order and edge culling.
use crate::scene::View;
use glam::{Vec3, Vec4};

/// Project actual placed roots through the unjittered camera. Leave a margin
/// for TAA jitter and blades straddling a frustum plane. Like the GPU list,
/// this includes roots occluded by intervening terrain and scenery.
pub fn grass_roots(view: View, size: (u32, u32), blades: &[Vec4]) -> serde_json::Value {
    let (width, height) = size;
    let right = view.forward.cross(Vec3::Y).normalize_or(Vec3::X);
    let up = right.cross(view.forward);
    let half_height = (view.fov_y * 0.5).tan() * 0.95;
    let half_width = half_height * width as f32 / height as f32;
    let mut roots = Vec::new();
    for blade in blades {
        let p = blade.truncate() - view.eye;
        let depth = p.dot(view.forward);
        if depth > view.near
            && p.dot(right).abs() < half_width * depth
            && p.dot(up).abs() < half_height * depth
        {
            roots.push(blade.truncate().to_array().map(f32::to_bits));
        }
    }
    roots.sort_unstable();
    // FNV-1a over the canonical IEEE coordinates, for same-device tests.
    let mut hash = 0xcbf29ce484222325u64;
    for byte in roots.iter().flatten().flat_map(|v| v.to_le_bytes()) {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3);
    }
    serde_json::json!({"count": roots.len(), "fnv1a64": format!("{hash:016x}")})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coverage_detects_a_missing_patch_even_with_equal_totals() {
        let view = View {
            eye: Vec3::ZERO,
            forward: Vec3::NEG_Z,
            fov_y: std::f32::consts::FRAC_PI_2,
            near: 0.1,
        };
        let left = Vec4::new(-1., -1., -3., 0.2);
        let right = Vec4::new(1., -1., -3., 0.2);
        let edge = Vec4::new(2.99, -1., -3., 0.2);
        let sample = |roots: &[Vec4]| grass_roots(view, (256, 256), roots);
        let both = sample(&[left, right]);
        assert_eq!(both["count"], 2);
        assert_eq!(both, sample(&[edge, right.with_w(0.1), left]));
        assert_ne!(both, sample(&[left]));
        assert_ne!(both, sample(&[left, left]));
    }
}
