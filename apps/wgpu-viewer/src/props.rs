//! The scenery's shared meshes, built once per `World` (#123): the same
//! low-poly shapes the browser draws (`apps/web-three/src/world/Scenery.tsx`),
//! centred on their origin, positions and normals only.

use glam::Vec3;
use render_engine::mesh::{MeshData, Shape};

/// A capped frustum of `bottom` and `top` radius, `height` tall, around y.
pub fn cylinder(bottom: f32, top: f32, height: f32, sides: u32) -> MeshData {
    let mut mesh = MeshData::default();
    let half = height * 0.5;
    let slope = (bottom - top) / height;
    for side in 0..sides {
        let angles = [side, side + 1].map(|i| i as f32 / sides as f32 * std::f32::consts::TAU);
        let [a, b] = angles.map(|angle| Vec3::new(angle.cos(), 0.0, angle.sin()));
        let base = mesh.positions.len() as u32;
        mesh.positions.extend([
            a * bottom - Vec3::Y * half,
            b * bottom - Vec3::Y * half,
            b * top + Vec3::Y * half,
            a * top + Vec3::Y * half,
        ]);
        mesh.normals
            .extend([a, b, b, a].map(|around| (around + Vec3::Y * slope).normalize()));
        mesh.indices
            .extend([base, base + 2, base + 1, base, base + 3, base + 2]);
        for (y, radius, normal, order) in [
            (-half, bottom, -Vec3::Y, [0, 1, 2]),
            (half, top, Vec3::Y, [0, 2, 1]),
        ] {
            let base = mesh.positions.len() as u32;
            mesh.positions.extend([
                Vec3::Y * y,
                a * radius + Vec3::Y * y,
                b * radius + Vec3::Y * y,
            ]);
            mesh.normals.extend([normal; 3]);
            mesh.indices.extend(order.map(|i| base + i));
        }
    }
    mesh
}

/// A cone of `radius` and `height` around y, its base capped.
pub fn cone(radius: f32, height: f32, sides: u32) -> MeshData {
    cylinder(radius, 0.0, height, sides)
}

/// A UV sphere: a shrub's crown.
pub fn sphere(radius: f32) -> MeshData {
    MeshData::shape(Shape::Sphere {
        radius,
        sectors: 6,
        stacks: 5,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every face's winding agrees with its normals and points away from the centre.
    fn faces_outward(mesh: &MeshData) {
        for triangle in mesh.indices.as_chunks::<3>().0 {
            let [a, b, c] = triangle.map(|i| mesh.positions[i as usize]);
            let face = (b - a).cross(c - a);
            let centre = (a + b + c) / 3.0;
            if face.length() < 1e-6 {
                continue;
            }
            assert!(face.dot(centre) > 0.0, "{triangle:?} faces inward");
            let normal = mesh.normals[triangle[0] as usize];
            assert!(
                normal.dot(face) > 0.0,
                "{triangle:?} normal against winding"
            );
        }
    }

    #[test]
    fn props_are_closed_outward_shells() {
        faces_outward(&cylinder(0.28, 0.18, 2.1, 7));
        faces_outward(&cone(1.05, 2.9, 8));
        // The rocks' stand-ins, each fitted to its piece (`worldgen_rocks::primitive`).
        for piece in 0..worldgen_rocks::PIECES.len() {
            let (positions, normals, indices) = worldgen_rocks::primitive(piece);
            let rock = MeshData {
                positions: positions.into_iter().map(Vec3::from_array).collect(),
                normals: normals.into_iter().map(Vec3::from_array).collect(),
                indices,
                ..MeshData::default()
            };
            assert_eq!(rock.indices.len(), 60);
            faces_outward(&rock);
        }
    }
}
