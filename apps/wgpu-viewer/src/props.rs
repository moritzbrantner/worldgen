//! The scenery's shared meshes, built once per `World` (#123): the same
//! low-poly shapes the browser draws (`apps/web-three/src/world/Scenery.tsx`),
//! centred on their origin, positions and normals only.

use glam::{Vec2, Vec3};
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

/// A flat-shaded icosahedron of circumradius `radius`: a rock.
pub fn rock(radius: f32) -> MeshData {
    let t = (1.0 + 5f32.sqrt()) * 0.5;
    let corners: Vec<Vec3> = [
        [-1.0, t, 0.0],
        [1.0, t, 0.0],
        [-1.0, -t, 0.0],
        [1.0, -t, 0.0],
        [0.0, -1.0, t],
        [0.0, 1.0, t],
        [0.0, -1.0, -t],
        [0.0, 1.0, -t],
        [t, 0.0, -1.0],
        [t, 0.0, 1.0],
        [-t, 0.0, -1.0],
        [-t, 0.0, 1.0],
    ]
    .iter()
    .map(|corner| Vec3::from_array(*corner).normalize() * radius)
    .collect();
    const FACES: [[usize; 3]; 20] = [
        [0, 11, 5],
        [0, 5, 1],
        [0, 1, 7],
        [0, 7, 10],
        [0, 10, 11],
        [1, 5, 9],
        [5, 11, 4],
        [11, 10, 2],
        [10, 7, 6],
        [7, 1, 8],
        [3, 9, 4],
        [3, 4, 2],
        [3, 2, 6],
        [3, 6, 8],
        [3, 8, 9],
        [4, 9, 5],
        [2, 4, 11],
        [6, 2, 10],
        [8, 6, 7],
        [9, 8, 1],
    ];
    let mut mesh = MeshData::default();
    for face in FACES {
        let [a, b, c] = face.map(|index| corners[index]);
        let normal = (b - a).cross(c - a).normalize();
        let base = mesh.positions.len() as u32;
        mesh.positions.extend([a, b, c]);
        mesh.normals.extend([normal; 3]);
        mesh.indices.extend([base, base + 1, base + 2]);
    }
    mesh
}

/// The stone foundation under a building on a slope (#126): its footprint
/// and 0.1 m all round, from 0.2 m under the lowest ground up to 0.1 m above
/// the base, under the kit's plinth. World space, with UVs in metres / 2 so
/// the kit's stone keeps its scale.
pub fn foundation(building: &worldgen_core::BuildingPlacement) -> MeshData {
    let [width, depth] = building.plan.footprint();
    let (hx, hz) = (width * 0.5 + 0.1, depth * 0.5 + 0.1);
    let (bottom, top) = (-building.foundation - 0.2, 0.1);
    let corner = |x: f32, y: f32, z: f32| Vec3::from_array(building.to_world([x, y, z]));
    let mut mesh = MeshData::default();
    // Four sides (no top or bottom: the plinth and the ground hide them).
    for (a, b, normal) in [
        ([-hx, hz], [hx, hz], [0.0, 1.0]),
        ([hx, hz], [hx, -hz], [1.0, 0.0]),
        ([hx, -hz], [-hx, -hz], [0.0, -1.0]),
        ([-hx, -hz], [-hx, hz], [-1.0, 0.0]),
    ] {
        let base = mesh.positions.len() as u32;
        let length = (b[0] - a[0]).hypot(b[1] - a[1]);
        let n = Vec3::from_array(building.to_world([normal[0], 0.0, normal[1]]))
            - Vec3::from_array(building.position);
        for (along, y) in [(0.0, bottom), (1.0, bottom), (1.0, top), (0.0, top)] {
            let x = a[0] + (b[0] - a[0]) * along;
            let z = a[1] + (b[1] - a[1]) * along;
            mesh.positions.push(corner(x, y, z));
            mesh.normals.push(n.normalize());
            mesh.uvs.push(Vec2::new(along * length, y) * 0.5);
        }
        mesh.indices
            .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    mesh.generate_tangents()
        .expect("a foundation's sides have tangents");
    mesh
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
        faces_outward(&rock(0.72));
        let rock = rock(0.72);
        assert_eq!(rock.indices.len(), 60);
        assert!(
            rock.positions
                .iter()
                .all(|p| (p.length() - 0.72).abs() < 1e-5)
        );
    }
}
