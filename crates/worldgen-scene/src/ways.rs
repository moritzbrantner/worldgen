//! The ways' own surfaces (#266): each road, street and lane drawn as a ribbon along its centre
//! line over the ground, as Unreal's landscape splines, EasyRoads3D and Cities: Skylines draw
//! roads. `worldgen-core` lays the ribbons on each chunk's drawn triangles
//! (`ChunkSnapshot::ways`, `worldgen_core::settlements::ribbons`); here they become one mesh and
//! one material per surface, for the native viewer and both browser lanes alike.
//!
//! Each surface is a layered surface of one layer of asset-tooling's `greyhaven-terrain` set
//! ([`WaySurface::layer`]), from the textured ground's own texture arrays
//! ([`GroundLayers::ways`]), blended over the ground by each vertex's coverage (its colour's
//! alpha), so its edges and ends fade into the ground and one surface cross-fades into the next.
//! It casts no shadow and writes no depth.
//!
//! Bridges, until render-engine draws them itself:
//! - the layers are mapped in the world, not along the ribbon's UVs: render-engine's layered
//!   surfaces read world or object positions only (render-engine#597). Gravel and earth read
//!   the same either way; cobbles laid in courses across a street need the UVs, which the
//!   ribbons carry already;
//! - the ribbon floats [`worldgen_core::settlements::ribbon_lift`] above the ground instead of
//!   a depth bias (render-engine#598).

use std::collections::BTreeMap;

use glam::{Vec2, Vec3, Vec4};
use render_engine::{
    layered::{LayerProjection, LayeredSurface},
    material::{AlphaMode, StandardMaterial},
    mesh::MeshData,
    world::{MaterialId, World},
};
use worldgen_core::settlements::{SettlementRules, WayMesh, WaySurface};

use crate::layers::GroundLayers;

/// The way surfaces the settlement rules draw: their layers are required (#194).
pub fn way_surfaces() -> Vec<WaySurface> {
    let mut surfaces: Vec<WaySurface> = SettlementRules::MEDIEVAL
        .ways
        .iter()
        .flat_map(|rule| rule.style.surfaces.iter().map(|(_, surface)| *surface))
        .collect();
    surfaces.sort();
    surfaces.dedup();
    surfaces
}

/// The material of way surface layer `layer` of `ground`'s library: blended by the vertex
/// coverage, mapped in the world, casting no shadow.
pub fn way_material(ground: &GroundLayers, surface: WaySurface) -> Option<StandardMaterial> {
    let layer = ground.way(surface)?;
    Some(StandardMaterial {
        base_color: Vec4::ONE,
        perceptual_roughness: layer.perceptual_roughness,
        alpha_mode: AlphaMode::Blend,
        // Coverage is not a silhouette: the ground under it casts and takes the shadows.
        blend_shadow_alpha_cutoff: 1.0,
        layered: Some(LayeredSurface {
            projection: LayerProjection::World,
            ..LayeredSurface::new(ground.surface.library, layer)
        }),
        ..StandardMaterial::default()
    })
}

/// The ways' materials in a `World`, one per surface the terrain set has.
#[derive(Clone, Debug, Default)]
pub struct WayLayer {
    materials: BTreeMap<WaySurface, MaterialId>,
}

impl WayLayer {
    /// The materials of every way surface `ground` has.
    pub fn new(world: &mut World, ground: &GroundLayers) -> Self {
        let materials = WaySurface::ALL
            .into_iter()
            .filter_map(|surface| {
                way_material(ground, surface).map(|m| (surface, world.add_material(&m)))
            })
            .collect();
        Self { materials }
    }

    /// The material `surface` draws with; `None` where the set has no layer for it.
    pub fn material(&self, surface: WaySurface) -> Option<MaterialId> {
        self.materials.get(&surface).copied()
    }

    /// Every material, for the warm-up.
    pub fn materials(&self) -> impl Iterator<Item = MaterialId> + '_ {
        self.materials.values().copied()
    }
}

/// A chunk's way meshes as render-engine meshes, by surface: positions on the ground, its
/// normals, the UVs in metres and the coverage as the colour's alpha (white, so the layer keeps
/// its colour).
pub fn way_meshes(meshes: &[WayMesh]) -> Vec<(WaySurface, MeshData)> {
    meshes
        .iter()
        .filter(|mesh| !mesh.indices.is_empty())
        .map(|mesh| {
            let v3 = |values: &[f32]| {
                values
                    .chunks_exact(3)
                    .map(|c| Vec3::new(c[0], c[1], c[2]))
                    .collect::<Vec<_>>()
            };
            (
                mesh.surface,
                MeshData {
                    positions: v3(&mesh.positions),
                    normals: v3(&mesh.normals),
                    uvs: mesh
                        .uvs
                        .chunks_exact(2)
                        .map(|c| Vec2::new(c[0], c[1]))
                        .collect(),
                    colors: mesh
                        .coverage
                        .iter()
                        .map(|&alpha| Vec4::new(1.0, 1.0, 1.0, alpha))
                        .collect(),
                    indices: mesh.indices.clone(),
                    ..MeshData::default()
                },
            )
        })
        .collect()
}

/// The way meshes `worldgen_core::settlements::pack_ways` packed (the browser's generation worker
/// hands them over so), as [`way_meshes`]; malformed data gives none.
pub fn packed_way_meshes(vertices: &[f32], indices: &[u32]) -> Vec<(WaySurface, MeshData)> {
    way_meshes(&worldgen_core::settlements::unpack_ways(vertices, indices))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rules_draw_gravel_and_earth_and_the_coverage_is_the_alpha() {
        let surfaces = way_surfaces();
        assert!(surfaces.contains(&WaySurface::Gravel) && surfaces.contains(&WaySurface::Earth));
        // Cobbles through the villages' cores (asset-tooling#1184).
        assert!(surfaces.contains(&WaySurface::Cobble));
        let mesh = WayMesh {
            surface: WaySurface::Earth,
            positions: vec![0.0; 9],
            normals: vec![0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0],
            uvs: vec![0.0; 6],
            tangents: vec![1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0],
            coverage: vec![0.0, 0.5, 1.0],
            indices: vec![0, 1, 2],
        };
        let meshes = way_meshes(&[mesh]);
        assert_eq!(meshes.len(), 1);
        let (surface, data) = &meshes[0];
        assert_eq!(*surface, WaySurface::Earth);
        let alphas: Vec<f32> = data.colors.iter().map(|c| c.w).collect();
        assert_eq!(alphas, [0.0, 0.5, 1.0]);
        assert!(data.colors.iter().all(|c| c.truncate() == Vec3::ONE));
    }
}
