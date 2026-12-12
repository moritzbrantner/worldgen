//! The browser's WebGPU world in one render-engine `World` (#123).
//!
//! render-engine owns the GPU resources and the drawing; this module owns the
//! scene's composition, as the native viewer's `scene.rs` does (#123 PR A).
//! The page shows the chunks its streaming chose (a chunk's own LOD, or a
//! cached LOD standing in for it) and hands each one here once
//! ([`ChunkScene::add`]): its terrain, overhang and water meshes are uploaded
//! and retained instances draw them and its trees, shrubs and rocks, which
//! are instances of meshes the whole world shares. A chunk the page stops
//! showing is removed with every handle ([`ChunkScene::remove`]). Every layer
//! has its own material, so later material work changes a layer without
//! touching the chunk lifecycle.
//!
//! The frame's light is the outdoor light (#128, `worldgen_light`), which the
//! page hands to both lanes, so both draw one composition ([`frame_scene`]).

use std::{
    collections::BTreeMap,
    ops::{Deref, DerefMut},
};

use glam::{Vec2, Vec3, Vec4};
use render_engine::{
    layered::SurfaceLayer,
    material::TextureData,
    mesh::MeshData,
    quality::ResolvedQuality,
    renderer::Renderer,
    scene::{Camera, Scene, ShadowFilter, Tonemapping},
};
use worldgen_meadow::{MeadowChunk, field::GrassField};
use worldgen_scene::{
    chunks::Upright, layers::Dressing, meadow::field_tile, outpost::Kit as OutpostKit,
};
pub use worldgen_scene::{
    chunks::{Chunk as ChunkPayload, ChunkHandles, UploadStats},
    layers::{Detail, GroundLayers, Layer, POSITION_QUANTUM, WATER_FALLBACK_DEPTH, apply_water},
};

/// Floats per vertex of the snapshot's water attributes
/// (`worldgen_core::WATER_ATTRIBUTES`): u, v, current, foam.
pub const WATER_ATTRIBUTES: usize = 4;
/// Floats per packed scenery instance: x, y, z, rotation, scale.
pub const INSTANCE_FLOATS: usize = 5;

/// The surface-detail maps (#127) by name: texture, tile size (m) and strength.
pub type DetailMaps = BTreeMap<String, (TextureData, f32, f32)>;

/// One chunk as the page hands it over: the arrays of its snapshot (the terrain already built
/// and tinted by the page's `terrainMesh`) and its scenery packed [`INSTANCE_FLOATS`] floats an
/// instance, into `worldgen-scene`'s [`ChunkPayload`].
pub trait PagePayload: Sized {
    #[allow(clippy::too_many_arguments)]
    fn from_arrays(
        positions: &[f32],
        normals: &[f32],
        colors: &[f32],
        indices: Vec<u32>,
        water_positions: &[f32],
        water_depths: &[f32],
        water_attributes: &[f32],
        water_indices: &[u32],
        cave_positions: &[f32],
        cave_indices: &[u32],
        trees: &[f32],
        shrubs: &[f32],
        rocks: &[f32],
        meadow: &[f32],
        buildings: &[f32],
    ) -> Self;

    /// With the terrain's masks for the textured ground (#127), RGBA8 a vertex
    /// (`terrainMesh.ts`'s `surfaceMask`).
    fn with_surface_mask(self, mask: &[u8]) -> Self;

    /// The chunk's plants (#155), packed by `worldgen_forest::pack` in the generation worker;
    /// malformed rows are left out (their primitives draw).
    fn with_plants(self, packed: &[f32]) -> Self;

    /// Grows the chunk's grass field (#156): `cover` (`worldgen_meadow`'s `grass_cover`, four
    /// bytes a vertex, as the generation worker hands it over) on the lattice of the chunk at
    /// `coord`, `size` metres across at `resolution`, whose vertices are the first of
    /// `positions`, as `worldgen_meadow::field::grass_field` builds it natively. An empty
    /// `cover` grows none.
    fn with_grass(
        self,
        positions: &[f32],
        cover: &[u8],
        coord: [i32; 2],
        size: f32,
        resolution: u32,
    ) -> Self;
}

/// The page's packed placements ([`INSTANCE_FLOATS`] floats each).
fn uprights(values: &[f32]) -> Vec<Upright> {
    values
        .as_chunks::<INSTANCE_FLOATS>()
        .0
        .iter()
        .map(|[x, y, z, rotation, scale]| Upright {
            position: Vec3::new(*x, *y, *z),
            rotation: *rotation,
            scale: *scale,
        })
        .collect()
}

impl PagePayload for ChunkPayload {
    fn from_arrays(
        positions: &[f32],
        normals: &[f32],
        colors: &[f32],
        indices: Vec<u32>,
        water_positions: &[f32],
        water_depths: &[f32],
        water_attributes: &[f32],
        water_indices: &[u32],
        cave_positions: &[f32],
        cave_indices: &[u32],
        trees: &[f32],
        shrubs: &[f32],
        rocks: &[f32],
        meadow: &[f32],
        buildings: &[f32],
    ) -> Self {
        Self {
            terrain: (!indices.is_empty()).then(|| channels(positions, normals, colors, indices)),
            overhang: flat_shaded(cave_positions, cave_indices),
            water: water_surface(
                water_positions,
                water_depths,
                water_attributes,
                water_indices,
            ),
            trees: uprights(trees),
            shrubs: uprights(shrubs),
            // Malformed rows are left out.
            rocks: worldgen_rocks::unpack(rocks)
                .into_iter()
                .flatten()
                .map(|(_, rock)| rock)
                .collect(),
            meadow: (!meadow.is_empty()).then(|| MeadowChunk::from_packed(meadow)),
            buildings: worldgen_outpost::unpack(buildings),
            ..Self::default()
        }
    }

    fn with_surface_mask(self, mask: &[u8]) -> Self {
        Self {
            surface_mask: mask.to_vec(),
            ..self
        }
    }

    fn with_plants(mut self, packed: &[f32]) -> Self {
        self.plants = worldgen_forest::unpack(packed)
            .into_iter()
            .flatten()
            .collect();
        self
    }

    fn with_grass(
        mut self,
        positions: &[f32],
        cover: &[u8],
        coord: [i32; 2],
        size: f32,
        resolution: u32,
    ) -> Self {
        self.grass = (!cover.is_empty()).then(|| {
            let coverage = cover.as_chunks::<4>().0.to_vec();
            field_tile(&GrassField::on_lattice(
                coord, size, resolution, positions, coverage,
            ))
        });
        self
    }
}

fn vectors(values: &[f32]) -> Vec<Vec3> {
    values
        .as_chunks::<3>()
        .0
        .iter()
        .map(|value| Vec3::from_array(*value))
        .collect()
}

/// A mesh from the page's arrays: colours RGB (opaque) or, one more float per
/// vertex, RGBA (the terrain's, its wetness as alpha, #127).
pub fn channels(positions: &[f32], normals: &[f32], colors: &[f32], indices: Vec<u32>) -> MeshData {
    let rgba = colors.len() == positions.len() / 3 * 4;
    MeshData {
        positions: vectors(positions),
        normals: vectors(normals),
        colors: if rgba {
            colors
                .as_chunks::<4>()
                .0
                .iter()
                .map(|c| Vec4::from_array(*c))
                .collect()
        } else {
            colors
                .as_chunks::<3>()
                .0
                .iter()
                .map(|[r, g, b]| Vec4::new(*r, *g, *b, 1.0))
                .collect()
        },
        indices,
        ..MeshData::default()
    }
}

/// The overhang trimesh with one normal per face, as the browser drew it.
fn flat_shaded(positions: &[f32], indices: &[u32]) -> Option<MeshData> {
    if indices.is_empty() {
        return None;
    }
    let source = vectors(positions);
    let mut mesh = MeshData::default();
    for triangle in indices.as_chunks::<3>().0 {
        let [a, b, c] = triangle.map(|index| source[index as usize]);
        let normal = (b - a).cross(c - a).normalize_or(Vec3::Y);
        let first = mesh.positions.len() as u32;
        mesh.positions.extend([a, b, c]);
        mesh.normals.extend([normal; 3]);
        mesh.indices.extend([first, first + 1, first + 2]);
    }
    Some(mesh)
}

/// The water surface (#124): the flow plane's downstream and across metres
/// as UVs, the local current and the foam allowed as the colour's red and
/// green (`WaterMaterial::vertex_inputs`), the depth as its alpha for the
/// material's fallback where nothing is drawn behind it. Only referenced
/// vertices are kept; a chunk without attributes gets still water.
fn water_surface(
    positions: &[f32],
    depths: &[f32],
    attributes: &[f32],
    indices: &[u32],
) -> Option<MeshData> {
    if indices.is_empty() {
        return None;
    }
    let source = vectors(positions);
    let mut remap = vec![u32::MAX; source.len()];
    let mut mesh = MeshData::default();
    for &index in indices {
        let slot = &mut remap[index as usize];
        if *slot == u32::MAX {
            *slot = mesh.positions.len() as u32;
            mesh.positions.push(source[index as usize]);
            mesh.normals.push(Vec3::Y);
            let depth = depths.get(index as usize).copied().unwrap_or(0.0);
            let alpha = (depth / WATER_FALLBACK_DEPTH).clamp(0.0, 1.0);
            let at = index as usize * WATER_ATTRIBUTES;
            let [u, v, current, foam] = attributes
                .get(at..at + WATER_ATTRIBUTES)
                .map_or([0.0; 4], |a| [a[0], a[1], a[2], a[3]]);
            mesh.uvs.push(Vec2::new(u, v));
            mesh.colors.push(Vec4::new(current, foam, 0.0, alpha));
        }
        mesh.indices.push(*slot);
    }
    Some(mesh)
}

/// The page's chunks: `worldgen-scene`'s lifecycle and layers
/// ([`worldgen_scene::chunks::ChunkScene`], which it derefs to), keyed by the
/// page's chunk ids. Every chunk the page hands over is shown until it takes
/// it back.
pub struct ChunkScene {
    scene: worldgen_scene::chunks::ChunkScene<u32>,
}

impl Deref for ChunkScene {
    type Target = worldgen_scene::chunks::ChunkScene<u32>;

    fn deref(&self) -> &Self::Target {
        &self.scene
    }
}

impl DerefMut for ChunkScene {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.scene
    }
}

/// One terrain kit layer as the page hands it over: its colour (sRGB) and
/// normal map, metres per repeat, roughness and mean colour (linear).
pub type TerrainLayerData = (TextureData, TextureData, f32, f32, Vec3);

impl ChunkScene {
    pub fn new(renderer: &Renderer) -> Self {
        let mut scene = worldgen_scene::chunks::ChunkScene::new(renderer);
        // The forests' kits arrive after the first frames.
        scene.warm_forest = true;
        Self { scene }
    }

    /// Textures the ground with the terrain kit's four layers (#127), in
    /// `terrainKit.ts`'s order. Chunks added before keep their plain colours:
    /// the page adds them again.
    pub fn set_terrain_layers(&mut self, layers: [&TerrainLayerData; 4]) {
        let world = self.scene.world_mut();
        let surface = layers.map(|(color, normal, tile_metres, roughness, _)| SurfaceLayer {
            normal: Some(world.add_texture(normal)),
            perceptual_roughness: *roughness,
            ..SurfaceLayer::new(world.add_texture(color), *tile_metres)
        });
        self.scene
            .set_ground(GroundLayers::new(surface, layers.map(|layer| layer.4)));
    }

    /// Draws the ground, rocks and trunks with asset-tooling's surface-detail
    /// maps (#127), by map name with their tile size and strength, fading over
    /// `fade` metres. Materials change in place, so shown chunks take them too.
    pub fn set_surface_detail(&mut self, maps: &DetailMaps, fade: [f32; 2]) {
        let world = self.scene.world_mut();
        let dressing = Dressing::from_maps(|name| {
            maps.get(name)
                .map(|(texture, tile_metres, strength)| Detail {
                    texture: world.add_texture(texture),
                    tile_metres: *tile_metres,
                    strength: *strength,
                    fade,
                })
        });
        self.scene.set_dressing(dressing);
    }

    /// Draws the buildings from `kit` (#126) at the current tier. Chunks
    /// added before keep what they drew: the page adds them again.
    pub fn set_buildings(&mut self, kit: &OutpostKit) -> Result<(), String> {
        let tier = self.scene.building_tier;
        self.scene.set_buildings(kit, tier)
    }

    /// Uploads a chunk's meshes and adds the instances that draw it and its
    /// scenery, replacing whatever `id` showed.
    pub fn add(&mut self, id: u32, payload: &ChunkPayload) -> UploadStats {
        let upload = self.scene.accept(id, payload);
        self.scene.set_shown(id, true);
        upload
    }

    /// Removes a chunk's instances and meshes. True if it was shown.
    pub fn remove(&mut self, id: u32) -> bool {
        self.scene.evict(id)
    }

    pub fn chunks(&self) -> usize {
        self.scene.resident_chunks()
    }

    /// The shown chunks' own triangles, and the bytes every shown mesh
    /// uploaded with the shared ones.
    pub fn triangles_and_bytes(&self) -> (u64, u64) {
        self.scene.resident_triangles_and_bytes()
    }

    /// The retained instances, per layer.
    pub fn instances(&self) -> BTreeMap<Layer, u64> {
        self.scene.shown_instances()
    }

    /// Draws `mesh` as part `index` of the far terrain beyond the shown chunks
    /// (#150, #152), in compact vertices on a grid of `quantum` metres,
    /// replacing what that part drew; `None` draws nothing there. Returns the
    /// bytes uploaded.
    pub fn set_far_part(&mut self, index: usize, mesh: Option<&MeshData>, quantum: f32) -> u64 {
        self.scene.set_far_part(index, mesh, quantum, 0)
    }
}

/// The camera of a frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub eye: Vec3,
    pub forward: Vec3,
    /// Vertical field of view in radians.
    pub fov_y: f32,
    pub near: f32,
}

/// The frame's scene: the camera under the page's outdoor light (#128) within
/// the quality profile. `time` drives the water.
pub fn frame_scene(
    view: View,
    light: &worldgen_light::SceneLight,
    time: f32,
    quality: &ResolvedQuality,
) -> Scene {
    let camera = Camera {
        eye: view.eye,
        target: view.eye + view.forward,
        fov_y: view.fov_y,
        near: view.near,
        ev100: light.ev100,
        shadow_filter: ShadowFilter::Gaussian,
        tonemapping: Tonemapping::TonyMcMapface,
    };
    worldgen_light::render::scene(light, camera, time, quality)
}

#[cfg(test)]
mod tests {
    use glam::{Mat4, Quat};
    use render_engine::headless::Headless;
    use worldgen_meadow::Quality as MeadowQuality;
    use worldgen_scene::meadow::field_view;

    use super::*;

    /// A 2 × 2 cell chunk with a pond, an overhang triangle and one of each
    /// scenery kind.
    fn payload(x: f32) -> ChunkPayload {
        let mut positions = Vec::new();
        for z in 0..3 {
            for column in 0..3 {
                positions.extend([x + column as f32, 0.5, z as f32]);
            }
        }
        let normals = [0.0, 1.0, 0.0].repeat(9);
        let colors = [0.3, 0.5, 0.2].repeat(9);
        let indices = vec![
            0, 3, 1, 1, 3, 4, 1, 4, 2, 2, 4, 5, 3, 6, 4, 4, 6, 7, 4, 7, 5, 5, 7, 8,
        ];
        ChunkPayload::from_arrays(
            &positions,
            &normals,
            &colors,
            indices,
            &[
                x,
                1.0,
                0.0,
                x + 2.0,
                1.0,
                0.0,
                x,
                1.0,
                2.0,
                x + 9.0,
                1.0,
                9.0,
            ],
            &[1.5, 6.0, 0.0, 9.0],
            &[],
            &[0, 2, 1],
            &[x, 0.0, 0.0, x, 1.0, 0.0, x, 0.0, 1.0],
            &[0, 1, 2],
            &[x, 0.5, 1.0, 0.3, 1.0],
            &[x + 1.0, 0.5, 1.0, 0.0, 0.8],
            &rock(x),
            &[],
            &[],
        )
    }

    /// One packed rock (`worldgen_rocks::pack`): the first river boulder.
    fn rock(x: f32) -> Vec<f32> {
        let at = Vec3::new(x + 2.0, 0.5, 1.0);
        let transform =
            Mat4::from_scale_rotation_translation(Vec3::splat(1.2), Quat::from_rotation_y(1.0), at);
        let mut packed = vec![0.0, 13.0, 1.2, at.x, at.y, at.z];
        packed.extend(transform.to_cols_array());
        packed
    }

    #[test]
    fn payloads_carry_every_layer() {
        let chunk = payload(0.0);
        assert_eq!(chunk.triangles(), 8 + 1 + 1);
        let water = chunk.water.as_ref().unwrap();
        // The unreferenced fourth vertex is dropped; depth becomes alpha.
        assert_eq!(water.positions.len(), 3);
        assert_eq!(
            water.colors.iter().map(|c| c.w).collect::<Vec<_>>(),
            [0.5, 0.0, 1.0]
        );
        let overhang = chunk.overhang.as_ref().unwrap();
        assert_eq!(overhang.normals, [Vec3::X; 3]);
        assert_eq!((chunk.trees.len(), chunk.shrubs.len()), (1, 1));
        // A crown stands 2.5 m × scale above its root.
        let crown = chunk.trees[0].transform(2.5);
        assert!((crown.w_axis.y - 3.0).abs() < 1e-6);
        // The rock is its piece at its transform.
        assert_eq!(chunk.rocks.len(), 1);
        assert_eq!(
            worldgen_rocks::PIECES[chunk.rocks[0].piece].key,
            "river-stones.kit.boulder-1"
        );
        assert_eq!(chunk.rocks[0].world_from_local.w_axis.x, 2.0);
    }

    /// Handles live exactly while a chunk is shown, and another chunk's
    /// edits leave them alone.
    #[test]
    fn chunk_handles_follow_what_the_page_shows() {
        let Ok(gpu) = Headless::new() else {
            eprintln!("no GPU adapter: skipped");
            return;
        };
        let mut scene = ChunkScene::new(gpu.renderer());
        let upload = scene.add(1, &payload(0.0));
        assert_eq!(upload.meshes, 3);
        assert_eq!(upload.instances, 3 + 4);
        assert!(upload.bytes > 0);
        let first = scene.handles(1).unwrap();
        scene.add(2, &payload(64.0));
        assert_eq!(scene.handles(1), Some(first.clone()));
        assert_eq!(scene.instances()[&Layer::Rock], 2);
        assert!(scene.remove(2));
        assert!(!scene.remove(2));
        assert_eq!(scene.handles(1), Some(first));
        assert_eq!(scene.chunks(), 1);
        // Showing a chunk again replaces its handles.
        scene.add(1, &payload(0.0));
        assert_eq!(scene.chunks(), 1);
        assert_eq!(scene.instances().values().sum::<u64>(), 7);
        assert!(scene.remove(1));
        assert_eq!(scene.triangles_and_bytes().0, 0);
        assert!(scene.instances().is_empty());
    }

    /// A chunk with a cover grows its field on its own lattice; tiles live
    /// while the chunk is shown and the field is on (#156), as natively.
    #[test]
    fn grass_tiles_follow_the_shown_chunks_with_the_field_on() {
        let with_grass = |x: f32, coord: [i32; 2]| {
            let mut positions = Vec::new();
            for z in 0..3 {
                for column in 0..3 {
                    positions.extend([x + column as f32, 0.5, z as f32]);
                }
            }
            payload(x).with_grass(&positions, &[200, 0, 0, 40].repeat(9), coord, 2.0, 2)
        };
        let chunk = with_grass(0.0, [0, 0]);
        let tile = chunk.grass.as_ref().unwrap();
        assert_eq!(
            (tile.origin, tile.size, tile.samples),
            (Vec2::splat(-1.0), 2.0, 3)
        );
        assert_eq!(tile.split, render_engine::grass::TileSplit::AntiDiagonal);
        assert_eq!((tile.heights[4], tile.coverage[4]), (0.5, [200, 0, 0, 40]));
        assert!(
            payload(0.0)
                .with_grass(&[], &[], [0, 0], 2.0, 2)
                .grass
                .is_none()
        );

        let Ok(gpu) = Headless::new() else {
            eprintln!("no GPU adapter: skipped");
            return;
        };
        let mut scene = ChunkScene::new(gpu.renderer());
        scene.add(1, &chunk);
        scene.add(2, &with_grass(64.0, [32, 0]));
        scene.add(3, &payload(128.0));
        // The kit draws the grass: no tiles, no view.
        assert_eq!((scene.grass_tiles(), scene.grass_view()), (0, None));
        scene.set_grass_field(Some(MeadowQuality::Medium));
        assert_eq!(scene.grass_tiles(), 2);
        assert_eq!(scene.grass_view(), Some(field_view(MeadowQuality::Medium)));
        assert!(scene.remove(2));
        assert_eq!(scene.grass_tiles(), 1);
        scene.add(2, &with_grass(64.0, [32, 0]));
        assert_eq!(scene.grass_tiles(), 2);
        scene.set_grass_field(None);
        assert_eq!((scene.grass_tiles(), scene.grass_view()), (0, None));
    }
}
