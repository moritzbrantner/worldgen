//! The meadow drawn through render-engine: the native viewer's and the
//! browser WebGPU lane's shared meadow layer (#125).
//!
//! The kit's pieces are uploaded once into the consumer's `World`, one
//! alpha-masked, double-sided material per tint over the kit's atlas
//! ([`MeadowLayer`]). Each shown chunk keeps its patches as retained
//! instances ([`ShownMeadow`]): per tile and group, the prefix of its
//! rank-sorted patches that the eye's distance keeps, on the full-detail or
//! the `lod1` meshes. Moving the eye only adds or removes instances at the end
//! of a prefix, or swaps a tile's meshes when it crosses the detail distance,
//! so an unchanged view edits nothing.

use glam::Vec4;
use render_engine::{
    material::{AlphaMode, StandardMaterial, TextureData},
    mesh::MeshData,
    world::{Instance, InstanceId, MaterialId, MeshId, ShadowCasting, TextureId, World},
};

use crate::{Ladder, MeadowChunk, Patch, Quality, Species, TINTS, TileView};

/// The kit as the consumer loaded it: per species (in [`Species::ALL`]
/// order) its meshes in [`crate::VARIANTS`] order, and the atlas they share.
#[derive(Clone, Debug)]
pub struct Kit {
    pub meshes: Vec<[MeshData; 2]>,
    pub atlas: TextureData,
}

/// Adds every triangle again with the opposite winding, so a single-sided
/// material draws both faces of a card with its own normals. The kit's cards
/// carry upward normals (soft, sky-lit grass); a double-sided material would
/// flip them on back faces (render-engine, like Bevy, mirrors the normal of a
/// back face) and light half the cards from below.
pub fn two_sided(mesh: &mut MeshData) {
    let reversed: Vec<u32> = mesh
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .flat_map(|&[a, b, c]| [a, c, b])
        .collect();
    mesh.indices.extend(reversed);
}

impl Kit {
    /// Triangles of each species' meshes, full detail first.
    pub fn triangles(&self) -> Vec<[u32; 2]> {
        self.meshes
            .iter()
            .map(|meshes| meshes.each_ref().map(|mesh| mesh.indices.len() as u32 / 3))
            .collect()
    }
}

/// The kit's resources in one `World`, and the quality it draws at.
pub struct MeadowLayer {
    meshes: Vec<[MeshId; 2]>,
    materials: Vec<MaterialId>,
    atlas: TextureId,
    quality: Quality,
    ladder: Ladder,
}

impl MeadowLayer {
    pub fn new(world: &mut World, kit: &Kit, quality: Quality) -> Self {
        assert_eq!(
            kit.meshes.len(),
            Species::ALL.len(),
            "one mesh pair per species"
        );
        let atlas = world.add_texture(&kit.atlas);
        let meshes = kit
            .meshes
            .iter()
            .map(|pair| {
                pair.each_ref().map(|mesh| {
                    let mut mesh = mesh.clone();
                    two_sided(&mut mesh);
                    world.add_mesh(&mesh)
                })
            })
            .collect();
        let materials = TINTS
            .iter()
            .map(|&[r, g, b]| {
                world.add_material(&StandardMaterial {
                    base_color: Vec4::new(r, g, b, 1.0),
                    base_color_texture: Some(atlas),
                    // The kit's glTF material, but single-sided over
                    // two-sided geometry ([`two_sided`]).
                    alpha_mode: AlphaMode::Mask(0.5),
                    double_sided: false,
                    metallic: 0.0,
                    perceptual_roughness: 0.92,
                    ..StandardMaterial::default()
                })
            })
            .collect();
        Self {
            meshes,
            materials,
            atlas,
            quality,
            ladder: quality.ladder(),
        }
    }

    pub fn quality(&self) -> Quality {
        self.quality
    }

    pub fn ladder(&self) -> Ladder {
        self.ladder
    }

    /// Draws at `quality` from now on. Shadow casting is fixed per instance,
    /// so every [`ShownMeadow`] must be cleared first.
    pub fn set_quality(&mut self, quality: Quality) {
        self.quality = quality;
        self.ladder = quality.ladder();
    }

    fn instance(&self, patch: &Patch, detailed: bool) -> Instance {
        let cascades = self.ladder.shadow_cascades;
        Instance {
            mesh: self.meshes[patch.species as usize][usize::from(!detailed)],
            material: self.materials[usize::from(patch.tint)],
            world_from_local: glam::Mat4::from_cols_array(&patch.world_from_local()),
            skin: None,
            shadow: if cascades == 0 {
                ShadowCasting::NONE
            } else {
                ShadowCasting {
                    sun_cascades: cascades,
                    ..ShadowCasting::ALL
                }
            },
        }
    }

    /// Removes the kit's meshes, materials and atlas. Every [`ShownMeadow`]
    /// must be cleared first.
    pub fn remove(self, world: &mut World) {
        for material in self.materials {
            world.remove_material(material);
        }
        for mesh in self.meshes.into_iter().flatten() {
            world.remove_mesh(mesh);
        }
        world.remove_texture(self.atlas);
    }
}

/// What a meadow update drew and changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MeadowWork {
    /// Patches shown (before render-engine's culling).
    pub patches: u32,
    /// Retained instances added, changed and removed.
    pub edits: u32,
}

impl std::ops::AddAssign for MeadowWork {
    fn add_assign(&mut self, other: Self) {
        self.patches += other.patches;
        self.edits += other.edits;
    }
}

#[derive(Clone, Debug, Default)]
struct ShownGroup {
    instances: Vec<InstanceId>,
    detailed: bool,
}

/// One shown chunk's meadow instances, per tile and group, and what each
/// tile last showed.
#[derive(Clone, Debug, Default)]
pub struct ShownMeadow {
    tiles: Vec<Vec<ShownGroup>>,
    views: Vec<Option<TileView>>,
}

impl ShownMeadow {
    /// Shows what `chunk` draws seen from `eye` at the layer's quality.
    pub fn update(
        &mut self,
        world: &mut World,
        layer: &MeadowLayer,
        chunk: &MeadowChunk,
        eye: [f32; 3],
    ) -> MeadowWork {
        let mut work = MeadowWork::default();
        self.tiles.resize_with(chunk.tiles.len(), Vec::new);
        self.views.resize(chunk.tiles.len(), None);
        for ((tile, shown), last) in chunk.tiles.iter().zip(&mut self.tiles).zip(&mut self.views) {
            let view = layer.ladder.view(tile, eye);
            if *last == Some(view) {
                // Nothing to edit: count what it shows.
                work.patches += shown.iter().map(|g| g.instances.len() as u32).sum::<u32>();
                continue;
            }
            *last = Some(view);
            shown.resize_with(tile.groups.len(), ShownGroup::default);
            for (group, shown) in tile.groups.iter().zip(shown) {
                let target = group.shown(view.fraction);
                while shown.instances.len() > target {
                    if let Some(instance) = shown.instances.pop() {
                        world.remove_instance(instance);
                        work.edits += 1;
                    }
                }
                if shown.detailed != view.detailed {
                    shown.detailed = view.detailed;
                    for (instance, patch) in shown.instances.iter().zip(&group.patches) {
                        world.set_instance(*instance, layer.instance(patch, view.detailed));
                        work.edits += 1;
                    }
                }
                while shown.instances.len() < target {
                    let patch = &group.patches[shown.instances.len()];
                    shown
                        .instances
                        .push(world.add_instance(layer.instance(patch, view.detailed)));
                    work.edits += 1;
                }
                work.patches += target as u32;
            }
        }
        work
    }

    /// Removes every instance; returns how many.
    pub fn clear(&mut self, world: &mut World) -> u32 {
        let mut removed = 0;
        self.views.clear();
        for instance in self
            .tiles
            .drain(..)
            .flatten()
            .flat_map(|group| group.instances)
        {
            world.remove_instance(instance);
            removed += 1;
        }
        removed
    }

    /// Instances shown.
    pub fn instances(&self) -> usize {
        self.tiles
            .iter()
            .flatten()
            .map(|group| group.instances.len())
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use render_engine::{headless::Headless, wgpu};

    use super::*;
    use crate::{Patch, TILE};

    fn quad() -> MeshData {
        MeshData {
            positions: [[-0.5, 0.0, 0.0], [0.5, 0.0, 0.0], [0.0, 0.5, 0.0]]
                .map(glam::Vec3::from_array)
                .to_vec(),
            normals: vec![glam::Vec3::Y; 3],
            uvs: vec![glam::Vec2::ZERO; 3],
            colors: vec![Vec4::ONE; 3],
            indices: vec![0, 1, 2],
            ..MeshData::default()
        }
    }

    fn kit() -> Kit {
        Kit {
            meshes: vec![[quad(), quad()]; Species::ALL.len()],
            atlas: TextureData {
                width: 1,
                height: 1,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                levels: vec![vec![255; 4]],
                sampler: Default::default(),
            },
        }
    }

    fn chunk() -> MeadowChunk {
        MeadowChunk::new((0..40).map(|i| Patch {
            position: [(i % 8) as f32 * 4.0 + 0.5, 0.0, (i / 8) as f32 * 4.0 + 0.5],
            yaw: 0.0,
            scale: 1.0,
            slope: [0.0, 0.0],
            rank: i as f32 / 40.0,
            species: Species::ALL[i % 3],
            tint: (i % 2) as u8,
        }))
    }

    /// Prefixes follow the eye; an unchanged eye edits nothing; clearing
    /// removes every instance.
    #[test]
    fn instances_follow_the_eye() {
        let Ok(gpu) = Headless::new() else {
            eprintln!("no GPU adapter: skipped");
            return;
        };
        let mut world = World::new(gpu.renderer());
        let layer = MeadowLayer::new(&mut world, &kit(), Quality::High);
        let chunk = chunk();
        assert_eq!(chunk.tiles.len(), 2 * 2);
        let mut shown = ShownMeadow::default();
        let near = shown.update(&mut world, &layer, &chunk, [TILE, 1.0, TILE]);
        assert_eq!(near.patches, 40);
        assert_eq!(near.edits, 40);
        assert_eq!(
            shown.update(&mut world, &layer, &chunk, [TILE, 1.0, TILE]),
            MeadowWork {
                patches: 40,
                edits: 0
            }
        );
        // Far away: fewer patches, on the lod1 meshes.
        let far = shown.update(&mut world, &layer, &chunk, [TILE, 1.0, TILE + 50.0]);
        assert!(far.patches < 40 && far.patches > 0, "{far:?}");
        assert_eq!(shown.instances(), far.patches as usize);
        let gone = shown.update(&mut world, &layer, &chunk, [TILE, 1.0, 500.0]);
        assert_eq!(gone.patches, 0);
        assert_eq!(
            shown
                .update(&mut world, &layer, &chunk, [TILE, 1.0, TILE])
                .patches,
            40
        );
        assert_eq!(shown.clear(&mut world), 40);
        assert_eq!(shown.instances(), 0);
        layer.remove(&mut world);
    }
}
