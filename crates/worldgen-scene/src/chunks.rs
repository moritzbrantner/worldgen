//! The chunk lifecycle in one render-engine `World` (#123), for the native viewer and both of the
//! browser's lanes alike: on a device natively and on WebGPU, mirrored for three-lighting on
//! WebGL 2 ([`ChunkScene::mirrored`], #193).
//!
//! A consumer hands each generated chunk over once as a [`Chunk`]: its terrain and water
//! meshes and its kit content. [`ChunkScene::accept`] uploads its meshes, which live exactly as
//! long as the chunk is resident ([`ChunkScene::evict`]). A resident chunk is drawn through
//! retained instances, which exist while it is shown ([`ChunkScene::set_shown`],
//! [`ChunkScene::show`]): its own meshes and, from the kits, its plants, rocks, meadow patches
//! and buildings at the levels of detail the camera's distance keeps (`update_*`). What a kit
//! that is not here would draw is not drawn (#194): the consumer reports the kit as an error
//! ([`ChunkScene::load_kits`]). Every layer has its own material ([`crate::layers`]), so
//! material work changes a layer without touching the lifecycle.
//!
//! The native viewer shows the resident chunk its streaming selects for each desired one; the
//! page shows every chunk it hands over until it takes it back. The far terrain beyond the
//! shown chunks is drawn in parts ([`ChunkScene::set_far_part`]), however the consumer builds
//! them.

use std::{
    collections::{BTreeMap, BTreeSet},
    ops::RangeBounds,
};

use glam::{Mat4, Vec3, Vec4};
use render_engine::{
    grass::{GrassInteractor, GrassTile, GrassView},
    material::WaterVolume,
    mesh::MeshData,
    quality::ResolvedQuality,
    renderer::{Renderer, ViewSettings, Warmup},
    wgpu,
    wind::Wind,
    world::{GrassTileId, Instance, InstanceId, MaterialId, MeshId, TextureId, World},
};
use render_engine_kits::{Files, Kit, Loader};
use worldgen_core::{NormalMap, settlements::WaySurface};
use worldgen_forest::{Model, Plant};
use worldgen_meadow::{MeadowChunk, Quality as MeadowQuality};
use worldgen_outpost::{BuildingPlacement, Tier};
use worldgen_rocks::Rock;

use crate::{
    figure::{BODY, CLOTHING, FigureLayer, Walker},
    forest::{ForestKit, ForestLayer, ForestWork, ShownForest, declared_materials},
    kits::{KitLayer, Kits},
    layers::{
        Dressing, GroundLayers, Layer, Layers, POSITION_QUANTUM, casting, far_material, mapped,
        normal_texture, terrain_material, with_map_uvs,
    },
    meadow::{
        Kit as MeadowKit, MeadowLayer, MeadowWork, ShownMeadow, field_species, field_view,
        tint_ground,
    },
    outpost::{BuildingLayer, LodView, ShownBuildings},
    rocks::{RockKit, RockLayer, RockWork, ShownRocks},
    splash::SplashLayer,
    water::{WaterSurface, water_volume},
    ways::WayLayer,
};

/// One generated chunk as the scene draws it, from either consumer's payload.
#[derive(Debug, Default)]
pub struct Chunk {
    /// The ground (LOD skirts included), its colours tinted.
    pub terrain: Option<MeshData>,
    /// Triangles of `terrain` that are LOD skirts, not source geometry.
    pub skirt_triangles: u32,
    /// The leaf litter under the crowns at every terrain vertex (#155,
    /// `worldgen_forest::canopy`): while the forests are drawn from their kits it tints the
    /// ground and masks the textured ground's litter. Empty where the consumer tinted already.
    pub canopy: Vec<u8>,
    /// The grass's cover at every terrain vertex (#142), which tints the ground under the grass
    /// field while it is on. Empty where the consumer tinted already.
    pub grass_cover: Vec<worldgen_meadow::field::Cover>,
    /// The textured ground's masks (#127), RGBA8 a terrain vertex
    /// ([`GroundLayers::masks`]); empty ones mask nothing.
    pub surface_mask: Vec<u8>,
    /// The drawn ground's object-space normal map (#158), for a level coarser than the finest:
    /// with the textured ground the chunk draws with its own material over it, so its layers
    /// keep the source heights' shading. `None` draws the vertex normals.
    pub normal_map: Option<NormalMap>,
    /// The water surface.
    pub water: Option<MeshData>,
    /// The trees, shrubs and understory as the kits' plants (#155).
    pub plants: Vec<Plant>,
    /// Its rocks as kit pieces at their transforms (`docs/rocks.md`).
    pub rocks: Vec<Rock>,
    /// Grass Lab's meadow patches (#125); `None` for chunks too coarse to carry one.
    pub meadow: Option<MeadowChunk>,
    /// Its grass field tile (#142, #156); `None` where it grows no field.
    pub grass: Option<GrassTile>,
    /// Its buildings (#126), drawn from the outpost kit. Their collision massing stays with
    /// the consumer's collision; it is not drawn.
    pub buildings: Vec<BuildingPlacement>,
    /// The ways' own surfaces over its ground (#266, [`crate::ways::way_meshes`]), one mesh a
    /// surface; drawn once the textured ground is here.
    pub ways: Vec<(WaySurface, MeshData)>,
}

impl Chunk {
    /// Nothing to draw (a valley chunk outside the scene).
    pub fn is_empty(&self) -> bool {
        self.terrain.as_ref().is_none_or(|t| t.indices.is_empty())
            && self.water.is_none()
            && self.plants.is_empty()
            && self.rocks.is_empty()
            && self.meadow.is_none()
            && self.grass.is_none()
            && self.buildings.is_empty()
            && self.ways.is_empty()
    }

    /// Its own meshes by layer.
    pub fn meshes(&self) -> impl Iterator<Item = (Layer, &MeshData)> {
        [
            (Layer::Terrain, self.terrain.as_ref()),
            (Layer::Water, self.water.as_ref()),
        ]
        .into_iter()
        .filter_map(|(layer, mesh)| mesh.map(|mesh| (layer, mesh)))
        .chain(self.ways.iter().map(|(_, mesh)| (Layer::Ways, mesh)))
    }

    /// Its own meshes' triangles.
    pub fn triangles(&self) -> u64 {
        self.meshes()
            .map(|(_, mesh)| mesh.indices.len() as u64 / 3)
            .sum()
    }

    /// The plants and rocks the kits' layers draw (#155, `docs/rocks.md`); without its kit, a
    /// plant or rock is not drawn (#194).
    fn scenery(
        &self,
        forest: Option<&ForestLayer>,
        rock_layer: Option<&RockLayer>,
    ) -> (Vec<Plant>, Vec<Rock>) {
        let plants = self
            .plants
            .iter()
            .filter(|plant| forest.is_some_and(|f| f.draws(plant)))
            .copied()
            .collect();
        let rocks = self
            .rocks
            .iter()
            .filter(|rock| rock_layer.is_some_and(|layer| layer.draws(rock)))
            .copied()
            .collect();
        (plants, rocks)
    }
}

/// The colours of a chunk's terrain on its border (its outermost vertices), by whole-metre
/// position.
fn border_colors(terrain: &MeshData) -> Vec<([i32; 2], Vec4)> {
    let (mut x, mut z) = ((f32::MAX, f32::MIN), (f32::MAX, f32::MIN));
    for p in &terrain.positions {
        x = (x.0.min(p.x), x.1.max(p.x));
        z = (z.0.min(p.z), z.1.max(p.z));
    }
    terrain
        .positions
        .iter()
        .zip(&terrain.colors)
        .filter(|(p, _)| {
            (p.x == x.0 || p.x == x.1 || p.z == z.0 || p.z == z.1)
                && p.x.fract() == 0.0
                && p.z.fract() == 0.0
        })
        .map(|(p, color)| ([p.x as i32, p.z as i32], *color))
        .collect()
}

/// One resident chunk: its own meshes from acceptance to eviction, every instance it draws,
/// and their handles while it is shown.
struct Resident {
    meshes: Vec<(Layer, MeshId)>,
    instances: Vec<(Layer, Instance)>,
    shown: Option<Vec<(Layer, InstanceId)>>,
    triangles: u64,
    skirt_triangles: u64,
    /// Bytes its meshes uploaded.
    bytes: u64,
    /// Its meadow patches (#125) and, while shown, their instances.
    meadow: Option<MeadowChunk>,
    meadow_shown: ShownMeadow,
    /// Its grass field tile (#142) and, while shown with the field on, its handle.
    grass: Option<GrassTile>,
    grass_shown: Option<GrassTileId>,
    /// Its buildings (#126) and, while shown, their instances at their levels of detail (#146).
    buildings: Vec<BuildingPlacement>,
    buildings_shown: ShownBuildings,
    /// Its trees and shrubs the forest layer draws (#155) and, while shown, their instances at
    /// their levels of detail.
    plants: Vec<Plant>,
    forest_shown: ShownForest,
    /// Its rocks the rock layer draws (`docs/rocks.md`) and, while shown, their instances at
    /// their levels of detail.
    rocks: Vec<Rock>,
    rocks_shown: ShownRocks,
    /// The colours its terrain drew on its border, by whole-metre position, which the far
    /// terrain takes where it meets it (#150), when the scene keeps them.
    border: Vec<([i32; 2], Vec4)>,
    /// Its terrain's own material over its normal map, and the map (#158).
    mapped: Option<(MaterialId, TextureId)>,
    /// Its water, to look up the level the camera is under ([`ChunkScene::water_volume`]).
    water: Option<WaterSurface>,
}

impl Resident {
    /// Removes its kit layers' instances and its grass tile; returns the instance edits.
    fn hide_kits(&mut self, world: &mut World) -> u32 {
        let mut edits = self.meadow_shown.clear(world);
        edits += self.buildings_shown.clear(world);
        edits += self.forest_shown.clear(world);
        edits += self.rocks_shown.clear(world);
        if let Some(tile) = self.grass_shown.take() {
            world.remove_grass_tile(tile);
        }
        edits
    }
}

/// A resident chunk's handles: its meshes and, while shown, its instances.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChunkHandles {
    pub meshes: Vec<(Layer, MeshId)>,
    pub instances: Option<Vec<(Layer, InstanceId)>>,
}

/// One chunk's upload.
#[derive(Debug, Clone, Copy, Default)]
pub struct UploadStats {
    pub bytes: u64,
    pub meshes: u32,
    pub instances: u32,
}

/// What [`ChunkScene::show`] changed.
#[derive(Debug, Clone, Copy, Default)]
pub struct ShowStats {
    pub shown_chunks: u32,
    pub hidden_chunks: u32,
    /// Retained instances added and removed.
    pub instance_edits: u32,
    /// Skirt triangles of the shown chunks (before culling).
    pub skirt_triangles: u64,
}

/// One part of the far terrain (#150, #152): its mesh and instance, the consumer's hash of
/// what it drew and its triangles.
#[derive(Clone, Copy, Debug)]
struct FarPart {
    mesh: MeshId,
    instance: InstanceId,
    hash: u64,
    triangles: u64,
    /// Its own material over its normal map, and the map (#158), with the map's origin, size
    /// and texel.
    mapped: Option<(MaterialId, TextureId)>,
    map_extent: Option<([f32; 2], [u32; 2], f32)>,
}

/// The water's level at `x`, `z` in the shown chunks, where it has any.
fn water_level<K>(chunks: &BTreeMap<K, Resident>, x: f32, z: f32) -> Option<f32> {
    chunks
        .values()
        .filter(|resident| resident.shown.is_some())
        .find_map(|resident| resident.water.as_ref()?.level(x, z))
}

/// The error a kit of `layer` that could not be read gives (#194): what failed and the command
/// that fetches it, for the native viewer's standard error and the page alike.
pub fn missing_kit(layer: KitLayer, error: &str) -> String {
    format!(
        "{layer:?}: {error}; fetch it with `bash apps/web-three/scripts/{}`",
        layer.fetch_script()
    )
}

/// The scene's chunks, keyed by the consumer's chunk key, and the layers they draw with.
pub struct ChunkScene<K> {
    world: World,
    layers: Layers,
    chunks: BTreeMap<K, Resident>,
    /// Bytes the layers' shared materials uploaded.
    shared_bytes: u64,
    /// The meadow kit's meshes and materials (#125), when grass is drawn.
    meadow: Option<MeadowLayer>,
    /// The grass field's quality (#142), when it draws the grass.
    field: Option<MeadowQuality>,
    /// The bodies pushing the grass field aside this frame (#254), as the `World` has them.
    interactors: Vec<GrassInteractor>,
    /// The outpost kit (#126), once it is here; until then no building is drawn.
    buildings: Option<BuildingLayer>,
    /// The kit tier the buildings' levels of detail follow (#146).
    pub building_tier: Tier,
    /// The Greyhaven kits' trees and bushes (#155), once they are here; until then no tree or
    /// shrub is drawn.
    forest: Option<ForestLayer>,
    /// The rock kits' pieces (`docs/rocks.md`), once they are here; until then no rock is
    /// drawn.
    rocks: Option<RockLayer>,
    /// The people, once their kits are here.
    figures: Option<FigureLayer>,
    /// The water they throw up.
    splashes: SplashLayer,
    /// How far the particles on a device are behind (s, [`Self::record_particles`]).
    particle_step: f32,
    /// The detail maps the ground, rocks and trunks draw with (#127).
    dressing: Dressing,
    /// render-engine's kit reader in this world: each kit texture uploaded once.
    loader: Loader,
    /// The textured ground's layers (#127), once the terrain kit is here; until then the ground
    /// keeps its vertex colours.
    ground: Option<GroundLayers>,
    /// The ways' surfaces (#266), with the textured ground; until then the ways are the ground's
    /// worn colour alone.
    ways: Option<WayLayer>,
    /// The far terrain (#150), per part (#152).
    far: Vec<Option<FarPart>>,
    /// Whether [`Self::warmup`] declares the forests' materials and the textured ground before their
    /// kits arrive.
    pub warm_kits: bool,
    /// Whether accepted chunks keep their border colours, for a far terrain that meets them
    /// ([`Self::border`]).
    pub keep_borders: bool,
}

impl<K: Ord + Copy> ChunkScene<K> {
    /// The scene in a `World` on `renderer`'s device.
    pub fn new(renderer: &Renderer) -> Self {
        let mut scene = Self::with_world(World::new(renderer));
        let bc7 = render_engine_kits::texture::Encoding::Bc7;
        if bc7.supported(renderer.device().features()) {
            scene.set_kit_encoding(bc7);
        }
        scene
    }

    /// The same scene in a mirrored `World` (render-engine#551): no GPU resources, its edits
    /// kept as changes that three-lighting's `WorldMirror` draws on WebGL 2
    /// (`World::mirror_frame`).
    pub fn mirrored() -> Self {
        Self::with_world(World::mirrored())
    }

    fn with_world(mut world: World) -> Self {
        let layers = Layers::new(&mut world);
        let splashes = SplashLayer::new(&mut world);
        let shared_bytes = world.work().upload_bytes;
        Self {
            world,
            layers,
            chunks: BTreeMap::new(),
            shared_bytes,
            meadow: None,
            field: None,
            interactors: Vec::new(),
            buildings: None,
            building_tier: Tier::High,
            forest: None,
            rocks: None,
            figures: None,
            splashes,
            particle_step: 0.0,
            dressing: Dressing::default(),
            loader: Loader::default(),
            ground: None,
            ways: None,
            far: Vec::new(),
            warm_kits: false,
            keep_borders: false,
        }
    }

    pub fn world(&self) -> &World {
        &self.world
    }

    /// Encoding for separately decoded atlases on this device.
    pub fn kit_encoding(&self) -> render_engine_kits::texture::Encoding {
        self.loader.encoding
    }

    /// What the kits' KTX2 maps are transcoded to (render-engine's kit reader, `Loader::new`):
    /// RGBA8 by default, BC7 on supporting devices (including WebGL 2 with
    /// `EXT_texture_compression_bptc`), a quarter of the memory and upload. Set it before the
    /// first kit loads: maps already read keep theirs.
    pub fn set_kit_encoding(&mut self, encoding: render_engine_kits::texture::Encoding) {
        self.loader = Loader::new(encoding);
    }

    pub fn world_mut(&mut self) -> &mut World {
        &mut self.world
    }

    /// Textures the ground with the terrain kit's layers (#127). Chunks accepted before keep
    /// their plain colours.
    pub fn set_ground(&mut self, ground: GroundLayers) {
        self.world.set_material(
            self.layers.materials[&Layer::Terrain],
            &terrain_material(self.dressing.terrain, Some(&ground)),
        );
        if self.ways.is_none() {
            self.ways = Some(WayLayer::new(&mut self.world, &ground));
        }
        self.ground = Some(ground);
        self.remap_terrain();
    }

    /// The pipeline variants the scene draws (#157), for `Renderer::warm_up`: the world's
    /// materials, water, the grass field and the dressed ground (#127), declared before its
    /// maps arrive (its layers, with [`Self::warm_kits`]), so detail maps arriving mid-flight
    /// compile nothing on the frame that first
    /// draws them, and the forests' foliage materials (#155), with their kits or, with
    /// [`Self::warm_kits`], before them.
    pub fn warmup(&self) -> Warmup {
        let mut warmup = Warmup::of(&self.world).materials(&[terrain_material(
            self.dressing.terrain,
            self.ground.as_ref(),
        )]);
        if self.warm_kits && self.ground.is_none() {
            warmup = warmup.layered();
        }
        if self.warm_kits || self.forest.is_some() {
            warmup = warmup.materials(&declared_materials());
        }
        Warmup {
            water: true,
            underwater: true,
            // The grass field's placement and blades, declared while it is on, before the first
            // tile arrives.
            grass: warmup.grass || self.field.is_some(),
            ..warmup
        }
    }

    /// Draws the ground with `dressing`'s detail normal maps (#127), and the kits' bark and
    /// stone with theirs. Materials change in place, so shown chunks take them too.
    pub fn set_dressing(&mut self, dressing: Dressing) {
        self.dressing = dressing;
        if let Some(forest) = &mut self.forest {
            forest.set_bark(&mut self.world, self.dressing.bark());
        }
        if let Some(rocks) = &mut self.rocks {
            rocks.set_detail(&mut self.world, self.dressing.rock_detail());
        }
        self.layers
            .dress(&mut self.world, &self.dressing, self.ground.as_ref());
        self.remap_terrain();
    }

    /// Draws what `layers` read of `kits` (`docs/ownership.md`: render-engine's kit reader
    /// reads every kit): the textured ground, the surface detail, the buildings at `tier`'s
    /// levels of detail, the forests and the rocks at the kits' switch distances times
    /// `lod_scale`. Returns what could not be read, each with why and the script that fetches
    /// it: the kits are required (#194), so the consumer reports each as an error. A layer
    /// whose kits are not in `kits` draws nothing; no shape stands in for them. The meadow's
    /// kit is read once by the consumer ([`MeadowKit::read`], [`Self::set_meadow`]). Chunks
    /// accepted before keep what they drew.
    pub fn load_kits(
        &mut self,
        kits: &Kits,
        layers: &[KitLayer],
        lod_scale: f32,
        tier: Tier,
    ) -> Vec<String> {
        let mut failed = Vec::new();
        let mut note = |layer: KitLayer, error: String| {
            failed.push(missing_kit(layer, &error));
        };
        // The dressing and the ground first: the kits' bark and stone take the detail.
        for layer in [
            KitLayer::SurfaceDetail,
            KitLayer::Ground,
            KitLayer::Buildings,
        ] {
            if !layers.contains(&layer) {
                continue;
            }
            let Some(kit) = layer.releases().first().and_then(|r| kits.get(r)) else {
                note(layer, "not fetched".into());
                continue;
            };
            let loaded = match layer {
                KitLayer::SurfaceDetail => Dressing::load(&mut self.world, &mut self.loader, kit)
                    .map(|dressing| self.set_dressing(dressing)),
                KitLayer::Ground => {
                    GroundLayers::load(&mut self.world, kit).map(|ground| self.set_ground(ground))
                }
                _ => self.load_buildings(kit, tier),
            };
            if let Err(error) = loaded {
                note(layer, error);
            }
        }
        if layers.contains(&KitLayer::Forest) {
            if kits.has(KitLayer::Forest) {
                let (kit, missing) = ForestKit::load(&mut self.world, &mut self.loader, kits);
                missing.into_iter().for_each(|m| note(KitLayer::Forest, m));
                if !kit.models.is_empty() {
                    self.set_forest(kit, lod_scale);
                }
            } else {
                note(KitLayer::Forest, "not fetched".into());
            }
        }
        if layers.contains(&KitLayer::Rocks) {
            if kits.has(KitLayer::Rocks) {
                let (kit, missing) = RockKit::load(kits, self.loader.encoding);
                missing.into_iter().for_each(|m| note(KitLayer::Rocks, m));
                if !kit.pieces.is_empty() {
                    self.set_rocks(&kit, lod_scale);
                }
            } else {
                note(KitLayer::Rocks, "not fetched".into());
            }
        }
        if layers.contains(&KitLayer::Figures) {
            let loaded = match (kits.get(BODY), kits.get(CLOTHING)) {
                (Some(body), Some(clothing)) => self.load_figures(body, clothing),
                _ => Err("not fetched".into()),
            };
            if let Err(error) = loaded {
                note(KitLayer::Figures, error);
            }
        }
        failed
    }

    /// Draws the people from the humanoid kits ([`FigureLayer::load`]).
    pub fn load_figures<B: Files, F: Files>(
        &mut self,
        body: &Kit<B>,
        clothing: &Kit<F>,
    ) -> Result<(), String> {
        if let Some(layer) = self.figures.take() {
            layer.remove(&mut self.world);
        }
        let layer = FigureLayer::load(&mut self.world, &mut self.loader, body, clothing)?;
        self.figures = Some(layer);
        Ok(())
    }

    /// Shows a figure for each of `walkers`, animated `dt` seconds on ([`crate::figure`]); none
    /// until their kits are here. In water they splash ([`crate::splash`]): a device's frame then
    /// records [`Self::record_particles`].
    pub fn update_figures(&mut self, walkers: &[Walker], dt: f32) {
        if let Some(layer) = &mut self.figures {
            layer.update(&mut self.world, walkers, dt);
        }
        let level = |x, z| water_level(&self.chunks, x, z);
        let splashing = self.splashes.update(&mut self.world, walkers, level, dt);
        if splashing && self.world.is_mirrored() {
            self.world.mirror_step_particles(dt);
        } else if splashing {
            self.particle_step += dt;
        }
    }

    /// Records the particles' step since the last frame, before the frame that draws them; for a
    /// world on a device.
    pub fn record_particles(&mut self, encoder: &mut wgpu::CommandEncoder) {
        let dt = std::mem::take(&mut self.particle_step);
        if dt > 0.0 {
            self.world.step_particles(encoder, dt, None);
        }
    }

    /// The splashes made so far.
    pub fn splashes(&self) -> u64 {
        self.splashes.made()
    }

    /// The people, once their kits are here.
    pub fn figures(&self) -> Option<&FigureLayer> {
        self.figures.as_ref()
    }

    /// Draws the buildings from the outpost kit (#126), at `tier`'s levels of detail (#146).
    /// Chunks accepted before keep what they drew.
    pub fn load_buildings<F: Files>(&mut self, kit: &Kit<F>, tier: Tier) -> Result<(), String> {
        self.building_tier = tier;
        if let Some(layer) = self.buildings.take() {
            for resident in self.chunks.values_mut() {
                resident.buildings_shown.clear(&mut self.world);
            }
            layer.remove(&mut self.world);
        }
        self.buildings = Some(BuildingLayer::load(&mut self.world, &mut self.loader, kit)?);
        Ok(())
    }

    pub fn draws_buildings(&self) -> bool {
        self.buildings.is_some()
    }

    /// Draws the trees and shrubs from the Greyhaven kits' models in the world (#155,
    /// [`ForestKit::load`]), their levels switching at the kits' distances times `lod_scale`
    /// (`worldgen_forest::lod_scale` of the quality profile). Chunks accepted before keep what
    /// they drew.
    pub fn set_forest(&mut self, kit: ForestKit, lod_scale: f32) {
        if let Some(layer) = self.forest.take() {
            for resident in self.chunks.values_mut() {
                resident.forest_shown.clear(&mut self.world);
            }
            layer.remove(&mut self.world);
        }
        self.forest = Some(ForestLayer::new(
            &mut self.world,
            kit,
            self.dressing.bark(),
            lod_scale,
        ));
    }

    /// Draws `models` of the forests' `kits` beside those drawn before, their levels switching at
    /// the kits' distances times `lod_scale`: a page fetches a plant when a chunk first grows it.
    /// Returns what could not be read, as [`Self::load_kits`]. Chunks accepted before take the new
    /// models with [`Self::refresh_plants`].
    pub fn load_plants(
        &mut self,
        kits: &Kits,
        models: &BTreeSet<Model>,
        lod_scale: f32,
    ) -> Vec<String> {
        let (kit, missing) =
            ForestKit::load_models(&mut self.world, &mut self.loader, kits, models);
        let bark = self.dressing.bark();
        match &mut self.forest {
            Some(layer) => layer.extend(&mut self.world, kit, bark),
            None => {
                self.forest = Some(ForestLayer::new(&mut self.world, kit, bark, lod_scale));
            }
        }
        missing
            .iter()
            .map(|error| missing_kit(KitLayer::Forest, error))
            .collect()
    }

    /// Draws the plants of `chunk`, accepted under `key`, whose models are here by now; its
    /// meshes and everything else it shows stay.
    pub fn refresh_plants(&mut self, key: K, chunk: &Chunk) {
        let (plants, _) = chunk.scenery(self.forest.as_ref(), None);
        if let Some(resident) = self.chunks.get_mut(&key) {
            resident.forest_shown.clear(&mut self.world);
            resident.plants = plants;
        }
    }

    /// Whether the trees and shrubs are drawn from the kits (#155).
    pub fn has_forest(&self) -> bool {
        self.forest.is_some()
    }

    /// Switches the forests' levels at the kits' distances times `lod_scale` (another quality
    /// profile's).
    pub fn set_forest_lod_scale(&mut self, lod_scale: f32) {
        if let Some(forest) = &mut self.forest {
            forest.set_lod_scale(lod_scale);
        }
    }

    /// Shows the shown chunks' plants at their levels of detail seen from `eye` (#155),
    /// cross-fading across each switch. An unchanged view edits nothing.
    pub fn update_forest(&mut self, eye: Vec3) -> ForestWork {
        let mut work = ForestWork::default();
        let Some(layer) = &self.forest else {
            return work;
        };
        for resident in self.chunks.values_mut() {
            if resident.shown.is_some() && !resident.plants.is_empty() {
                work += resident
                    .forest_shown
                    .update(&mut self.world, layer, &resident.plants, eye);
            }
        }
        work
    }

    /// The shown plants per level of detail, and how many are cross-fading between two (#155).
    pub fn forest_levels(&self) -> ([u32; 3], u32) {
        let mut levels = [0; 3];
        let mut fading = 0;
        for state in self.chunks.values().flat_map(|r| r.forest_shown.states()) {
            levels[usize::from(state.level).min(2)] += 1;
            fading += u32::from(state.step > 0);
        }
        (levels, fading)
    }

    /// Draws the rocks from asset-tooling's rock kits (`docs/rocks.md`), their levels switching
    /// at the kits' distances times `lod_scale`. Chunks accepted before draw none.
    pub fn set_rocks(&mut self, kit: &RockKit, lod_scale: f32) {
        if let Some(layer) = self.rocks.take() {
            for resident in self.chunks.values_mut() {
                resident.rocks_shown.clear(&mut self.world);
            }
            layer.remove(&mut self.world);
        }
        self.rocks = Some(RockLayer::new(
            &mut self.world,
            kit,
            self.dressing.rock_detail(),
            lod_scale,
        ));
    }

    /// Whether the rocks are drawn from their kits.
    pub fn has_rocks(&self) -> bool {
        self.rocks.is_some()
    }

    /// The rock pieces drawn from the kits; 0 without them.
    pub fn rock_pieces(&self) -> usize {
        self.rocks.as_ref().map_or(0, RockLayer::pieces)
    }

    /// Switches the rocks' levels at the kits' distances times `lod_scale`.
    pub fn set_rocks_lod_scale(&mut self, lod_scale: f32) {
        if let Some(rocks) = &mut self.rocks {
            rocks.set_lod_scale(lod_scale);
        }
    }

    /// Shows the shown chunks' rocks at their levels of detail seen from `eye`. An unchanged
    /// view edits nothing.
    pub fn update_rocks(&mut self, eye: Vec3) -> RockWork {
        let mut work = RockWork::default();
        let Some(layer) = &self.rocks else {
            return work;
        };
        for resident in self.chunks.values_mut() {
            if resident.shown.is_some() && !resident.rocks.is_empty() {
                work += resident
                    .rocks_shown
                    .update(&mut self.world, layer, &resident.rocks, eye);
            }
        }
        work
    }

    /// The shown kit rocks per level of detail (finest first, the fourth counting every coarser
    /// one), and those not drawn (beyond a scatter piece's distance).
    pub fn rock_levels(&self) -> ([u32; 4], u32) {
        let mut levels = [0; 4];
        let mut hidden = 0;
        for level in self.chunks.values().flat_map(|r| r.rocks_shown.levels()) {
            match level {
                Some(level) => levels[level.min(3)] += 1,
                None => hidden += 1,
            }
        }
        (levels, hidden)
    }

    /// Draws the meadow from `kit` at `quality` (#125), or no grass for `None`. Replaces the kit
    /// and quality drawn before.
    pub fn set_meadow(&mut self, meadow: Option<(&MeadowKit, MeadowQuality)>) {
        for resident in self.chunks.values_mut() {
            resident.meadow_shown.clear(&mut self.world);
        }
        if let Some(layer) = self.meadow.take() {
            layer.remove(&mut self.world);
        }
        self.meadow = meadow.map(|(kit, quality)| {
            let mut layer = MeadowLayer::new(&mut self.world, kit, quality);
            layer.set_grass(self.field.is_none());
            layer
        });
    }

    /// Draws the meadow's grass as render-engine's grass field at `quality` (#142), the kit
    /// keeping only its flowers, or leaves the grass to the kit for `None`. The viewport draws
    /// the field at [`Self::grass_view`]. Chunks accepted from now on tint their ground under
    /// the grass ([`Chunk::grass_cover`]); set it before the first chunk arrives.
    pub fn set_grass_field(&mut self, quality: Option<MeadowQuality>) {
        self.field = quality;
        if quality.is_some() {
            self.world.set_grass_species(&field_species());
        }
        for resident in self.chunks.values_mut() {
            resident.meadow_shown.clear(&mut self.world);
            if let Some(tile) = resident.grass_shown.take() {
                self.world.remove_grass_tile(tile);
            }
            if let (Some(_), Some(_), Some(tile)) = (quality, &resident.shown, &resident.grass) {
                resident.grass_shown = Some(self.world.add_grass_tile(tile));
            }
        }
        if let Some(layer) = &mut self.meadow {
            layer.set_grass(quality.is_none());
        }
        if quality.is_none() {
            self.set_grass_interactors(&[]);
        }
    }

    /// The grass view the viewport draws the field with, when it is on.
    pub fn grass_view(&self) -> Option<GrassView> {
        self.field.map(field_view)
    }

    /// What moves through the grass field this frame (#254, [`crate::trample`]): the player's
    /// body, a ball. Call it once a frame, before the frame is prepared (or mirrored), on the
    /// native viewer and both browser lanes alike; the `World` gets the list when it changed
    /// (render-engine's `World::set_grass_interactors`), and nothing while the field is off.
    /// Blades the bodies reach bend away, lie flat behind them and stand up again over their
    /// species' `recovery` (`meadow::field_species`). Rendering only: nothing feeds back.
    pub fn set_grass_interactors(&mut self, interactors: &[GrassInteractor]) {
        let interactors = if self.field.is_some() {
            interactors
        } else {
            &[]
        };
        if self.interactors != interactors {
            self.interactors = interactors.to_vec();
            self.world.set_grass_interactors(interactors);
        }
    }

    /// The bodies the `World` has (#254, [`Self::set_grass_interactors`]).
    pub fn grass_interactors(&self) -> &[GrassInteractor] {
        &self.interactors
    }

    /// The height of the drawn ground at world `x`, `z` under the grass field (#254): where a
    /// shown chunk's grass tile covers it, the ground its blades root on, else `None`. For a
    /// consumer placing a body on the grass without physics of its own (the native viewer's
    /// test ball).
    pub fn grass_ground_at(&self, x: f32, z: f32) -> Option<f32> {
        let at = glam::Vec2::new(x, z);
        self.chunks
            .values()
            .filter(|resident| resident.grass_shown.is_some())
            .filter_map(|resident| resident.grass.as_ref())
            .find(|tile| {
                let local = at - tile.origin;
                local.min_element() >= 0.0 && local.max_element() <= tile.size
            })
            .map(|tile| tile.height_at(at))
    }

    /// The viewport's settings this scene draws with (render-engine#551), one value for the
    /// native viewer and both browser lanes (`Viewport::set_view_settings` on a device,
    /// `World::mirror_frame` on WebGL 2): the grass field's view while it is on, a light breeze
    /// for the grass and the kits' foliage (#142, #155), `quality`'s water effects (#124) and, with
    /// `dither`, the outdoor light's debanding (#128). Water reflections are a device's
    /// ([`crate::layers::apply_water_reflections`]).
    pub fn view_settings(&self, quality: &ResolvedQuality, dither: bool) -> ViewSettings {
        let grass = self.grass_view();
        let mut view = ViewSettings {
            wind: (grass.is_some() || self.has_forest()).then(Wind::default),
            grass,
            deband_dither: dither,
            ..ViewSettings::default()
        };
        quality.apply_view(&mut view);
        view
    }

    /// The water `eye` is in or just over (`crate::water`): what a device's viewport draws the
    /// view from inside it with (`Viewport::set_water_volume`), every frame. WebGL 2 has no such
    /// view and takes [`crate::water::murk`].
    pub fn water_volume(&self, eye: Vec3) -> Option<WaterVolume> {
        water_level(&self.chunks, eye.x, eye.z).and_then(|level| water_volume(eye, level))
    }

    /// The grass field's quality, when it draws the grass.
    pub fn grass_field(&self) -> Option<MeadowQuality> {
        self.field
    }

    /// Grass tiles shown.
    pub fn grass_tiles(&self) -> usize {
        self.chunks
            .values()
            .filter(|resident| resident.grass_shown.is_some())
            .count()
    }

    /// The meadow's quality, when grass is drawn.
    pub fn meadow_quality(&self) -> Option<MeadowQuality> {
        self.meadow.as_ref().map(MeadowLayer::quality)
    }

    /// Shows the shown chunks' meadow as seen from `eye`: per tile, the patches its distance
    /// keeps (#125). An unchanged view edits nothing.
    pub fn update_meadow(&mut self, eye: Vec3) -> MeadowWork {
        let mut work = MeadowWork::default();
        let Some(layer) = &self.meadow else {
            return work;
        };
        for resident in self.chunks.values_mut() {
            if let (Some(_), Some(meadow)) = (&resident.shown, &resident.meadow) {
                work +=
                    resident
                        .meadow_shown
                        .update(&mut self.world, layer, meadow, eye.to_array());
            }
        }
        work
    }

    /// Shows the shown chunks' buildings at their levels of detail seen from `eye` through a
    /// vertical field of view of `fov_y` radians (#146); returns the instance edits. An
    /// unchanged view edits nothing.
    pub fn update_buildings(&mut self, eye: Vec3, fov_y: f32) -> u32 {
        let Some(layer) = &self.buildings else {
            return 0;
        };
        let view = LodView {
            eye,
            tan_half_fov: (fov_y * 0.5).tan(),
            tier: self.building_tier,
        };
        let mut edits = 0;
        for resident in self.chunks.values_mut() {
            if resident.shown.is_some() && !resident.buildings.is_empty() {
                edits += resident.buildings_shown.update(
                    &mut self.world,
                    layer,
                    &resident.buildings,
                    &view,
                );
            }
        }
        edits
    }

    /// How many shown buildings are drawn at each level of detail (#146).
    pub fn building_levels(&self) -> [u32; worldgen_outpost::LEVELS.len()] {
        let mut levels = [0; worldgen_outpost::LEVELS.len()];
        for resident in self.chunks.values() {
            for level in resident.buildings_shown.levels() {
                levels[level] += 1;
            }
        }
        levels
    }

    /// Uploads a chunk's meshes, replacing what `key` held. Nothing is drawn until it is shown
    /// ([`Self::set_shown`], [`Self::show`]).
    pub fn accept(&mut self, key: K, chunk: &Chunk) -> UploadStats {
        self.evict(key);
        if chunk.is_empty() {
            return UploadStats::default();
        }
        let before = self.world.work().upload_bytes;
        let mut meshes = Vec::new();
        let mut border = Vec::new();
        let mut mapped_terrain = None;
        if let Some(source) = chunk.terrain.as_ref().filter(|t| !t.indices.is_empty()) {
            // With the grass field, the ground under the grass takes its colour (#142), at
            // every level of detail so the rings meet. Under the kits' trees, their leaf litter
            // over it (#155).
            let litter = self.forest.is_some() && !chunk.canopy.is_empty();
            let grass = self.field.is_some() && !chunk.grass_cover.is_empty();
            let tinted = (litter || grass).then(|| {
                let mut terrain = source.clone();
                let canopy: &[u8] = if litter { &chunk.canopy } else { &[] };
                if grass {
                    tint_ground(&mut terrain.colors, &chunk.grass_cover, canopy);
                }
                if litter {
                    for (color, &canopy) in terrain.colors.iter_mut().zip(&chunk.canopy) {
                        let [r, g, b] =
                            worldgen_forest::litter(color.truncate().to_array(), canopy);
                        *color = Vec4::new(r, g, b, color.w);
                    }
                }
                terrain
            });
            let terrain = tinted.as_ref().unwrap_or(source);
            if self.keep_borders {
                border = border_colors(terrain);
            }
            let mesh = match &self.ground {
                // The textured ground (#127): its masks, and its colours as the layers' tints.
                // Compact vertices carry no masks. Without the kits' trees, no litter.
                Some(ground) => {
                    let dressed = if !litter && !chunk.canopy.is_empty() {
                        let mut mask = chunk.surface_mask.clone();
                        mask.iter_mut().step_by(4).for_each(|litter| *litter = 0);
                        ground.dress(terrain, &mask)
                    } else {
                        ground.dress(terrain, &chunk.surface_mask)
                    };
                    // A coarse level over its normal map (#158): its own material, the layers
                    // building on the map's normals.
                    match &chunk.normal_map {
                        Some(map) => {
                            let texture = self.world.add_texture(&normal_texture(map));
                            let material = self.world.add_material(&mapped(
                                terrain_material(self.dressing.terrain, Some(ground)),
                                texture,
                            ));
                            mapped_terrain = Some((material, texture));
                            self.world.add_mesh(&with_map_uvs(dressed, map))
                        }
                        None => self.world.add_mesh(&dressed),
                    }
                }
                // Compact vertices where the chunk fits the quantum's range.
                None => self
                    .world
                    .add_compact_mesh(terrain, POSITION_QUANTUM)
                    .unwrap_or_else(|_| self.world.add_mesh(terrain)),
            };
            meshes.push((Layer::Terrain, mesh));
        }
        if let Some(water) = &chunk.water {
            meshes.push((Layer::Water, self.world.add_mesh(water)));
        }
        let instance = |material: MaterialId, layer: Layer, mesh: MeshId| Instance {
            mesh,
            material,
            world_from_local: Mat4::IDENTITY,
            previous_world_from_local: None,
            skin: None,
            shadow: casting(layer),
            appearance: Default::default(),
        };
        let mut instances: Vec<(Layer, Instance)> = meshes
            .iter()
            .map(|&(layer, mesh)| {
                let material = match (layer, mapped_terrain) {
                    (Layer::Terrain, Some((material, _))) => material,
                    _ => self.layers.materials[&layer],
                };
                (layer, instance(material, layer, mesh))
            })
            .collect();
        // The ways' surfaces over the ground (#266), each with its surface's material.
        if let Some(ways) = &self.ways {
            for (surface, mesh) in &chunk.ways {
                let Some(material) = ways.material(*surface) else {
                    continue;
                };
                let mesh = self.world.add_mesh(mesh);
                meshes.push((Layer::Ways, mesh));
                instances.push((Layer::Ways, instance(material, Layer::Ways, mesh)));
            }
        }
        // The plants and rocks whose kits are here, which follow the camera
        // ([`Self::update_forest`], [`Self::update_rocks`]), as the buildings' modules do
        // ([`Self::update_buildings`], #146).
        let (plants, rocks) = chunk.scenery(self.forest.as_ref(), self.rocks.as_ref());
        let bytes = self.world.work().upload_bytes - before;
        let stats = UploadStats {
            bytes,
            meshes: meshes.len() as u32,
            instances: instances.len() as u32,
        };
        self.chunks.insert(
            key,
            Resident {
                meshes,
                instances,
                shown: None,
                triangles: chunk.triangles(),
                skirt_triangles: u64::from(chunk.skirt_triangles),
                bytes,
                meadow: chunk.meadow.clone(),
                meadow_shown: ShownMeadow::default(),
                grass: chunk.grass.clone(),
                grass_shown: None,
                buildings: chunk.buildings.clone(),
                buildings_shown: ShownBuildings::default(),
                plants,
                forest_shown: ShownForest::default(),
                rocks,
                rocks_shown: ShownRocks::default(),
                border,
                mapped: mapped_terrain,
                water: chunk.water.as_ref().map(WaterSurface::new),
            },
        );
        stats
    }

    /// Removes a chunk's instances and meshes; true if it was resident.
    pub fn evict(&mut self, key: K) -> bool {
        let Some(mut resident) = self.chunks.remove(&key) else {
            return false;
        };
        resident.hide_kits(&mut self.world);
        for (_, instance) in resident.shown.into_iter().flatten() {
            self.world.remove_instance(instance);
        }
        for (_, mesh) in resident.meshes {
            self.world.remove_mesh(mesh);
        }
        if let Some((material, texture)) = resident.mapped {
            self.world.remove_material(material);
            self.world.remove_texture(texture);
        }
        true
    }

    /// The resident chunks whose terrain draws over its normal map (#158).
    pub fn mapped_chunks(&self) -> usize {
        self.chunks.values().filter(|r| r.mapped.is_some()).count()
    }

    /// Sets the coarse levels' own terrain materials (#158) to the ground's, each over its map.
    fn remap_terrain(&mut self) {
        let Some(ground) = &self.ground else {
            return;
        };
        let base = terrain_material(self.dressing.terrain, Some(ground));
        for (material, texture) in self.chunks.values().filter_map(|r| r.mapped) {
            self.world
                .set_material(material, &mapped(base.clone(), texture));
        }
    }

    /// Shows or hides a resident chunk: adds or removes its retained instances. A chunk that
    /// stays shown keeps its handles. Returns the instance edits.
    pub fn set_shown(&mut self, key: K, shown: bool) -> u32 {
        let Some(resident) = self.chunks.get_mut(&key) else {
            return 0;
        };
        match (&resident.shown, shown) {
            (None, true) => {
                let handles = resident
                    .instances
                    .iter()
                    .map(|(layer, instance)| (*layer, self.world.add_instance(*instance)))
                    .collect::<Vec<_>>();
                let edits = handles.len() as u32;
                resident.shown = Some(handles);
                if let (Some(_), Some(tile)) = (self.field, &resident.grass) {
                    resident.grass_shown = Some(self.world.add_grass_tile(tile));
                }
                edits
            }
            (Some(_), false) => {
                let mut edits = 0;
                for (_, handle) in resident.shown.take().into_iter().flatten() {
                    self.world.remove_instance(handle);
                    edits += 1;
                }
                edits + resident.hide_kits(&mut self.world)
            }
            _ => 0,
        }
    }

    /// Shows exactly `keys` of the resident chunks: adds the retained instances of the chunks
    /// newly shown and removes those of the chunks no longer shown.
    pub fn show(&mut self, keys: &BTreeSet<K>) -> ShowStats {
        let mut stats = ShowStats::default();
        let resident: Vec<(K, bool)> = self
            .chunks
            .iter()
            .map(|(key, r)| (*key, r.shown.is_some()))
            .collect();
        for (key, was_shown) in resident {
            let wanted = keys.contains(&key);
            if wanted != was_shown {
                stats.instance_edits += self.set_shown(key, wanted);
                if wanted {
                    stats.shown_chunks += 1;
                } else {
                    stats.hidden_chunks += 1;
                }
            }
            if wanted {
                stats.skirt_triangles += self.chunks[&key].skirt_triangles;
            }
        }
        stats
    }

    /// Whether `key` is resident.
    pub fn contains(&self, key: K) -> bool {
        self.chunks.contains_key(&key)
    }

    /// The resident keys in `range`.
    pub fn resident_in(&self, range: impl RangeBounds<K>) -> impl Iterator<Item = K> + '_ {
        self.chunks.range(range).map(|(key, _)| *key)
    }

    /// The colours a resident chunk's terrain drew on its border, by whole-metre position
    /// ([`Self::keep_borders`]).
    pub fn border(&self, key: K) -> &[([i32; 2], Vec4)] {
        self.chunks.get(&key).map_or(&[], |r| &r.border)
    }

    /// A resident chunk's handles.
    pub fn handles(&self, key: K) -> Option<ChunkHandles> {
        self.chunks.get(&key).map(|resident| ChunkHandles {
            meshes: resident.meshes.clone(),
            instances: resident.shown.clone(),
        })
    }

    pub fn resident_chunks(&self) -> usize {
        self.chunks.len()
    }

    /// Chunks whose instances are drawn.
    pub fn shown_chunks(&self) -> usize {
        self.chunks.values().filter(|r| r.shown.is_some()).count()
    }

    /// The resident chunks' own triangles and the bytes every mesh uploaded, the layers'
    /// shared materials included once.
    pub fn resident_triangles_and_bytes(&self) -> (u64, u64) {
        self.chunks
            .values()
            .fold((0, self.shared_bytes), |(triangles, bytes), resident| {
                (triangles + resident.triangles, bytes + resident.bytes)
            })
    }

    /// The retained instances drawn, per layer.
    pub fn shown_instances(&self) -> BTreeMap<Layer, u64> {
        let mut counts = BTreeMap::new();
        for (layer, _) in self.chunks.values().flat_map(|r| r.shown.iter().flatten()) {
            *counts.entry(*layer).or_insert(0) += 1;
        }
        for (layer, count) in [
            (
                Layer::Building,
                self.chunks
                    .values()
                    .map(|r| r.buildings_shown.instances())
                    .sum::<usize>(),
            ),
            (
                Layer::Forest,
                self.chunks
                    .values()
                    .map(|r| r.forest_shown.instances())
                    .sum(),
            ),
            (
                Layer::Rocks,
                self.chunks
                    .values()
                    .map(|r| r.rocks_shown.instances())
                    .sum(),
            ),
        ] {
            if count > 0 {
                *counts.entry(layer).or_insert(0) += count as u64;
            }
        }
        counts
    }

    /// Draws `mesh` as part `index` of the far terrain beyond the shown chunks (#150, #152), in
    /// compact vertices on a grid of `quantum` metres where it fits, replacing what that part
    /// drew; `None` draws nothing there. `hash` is the consumer's hash of the part
    /// ([`Self::far_part_hash`]). With `normal_map` (#158) the part draws over it with its own
    /// material, in full vertices (compact ones carry no UVs); a part keeping its map's extent
    /// keeps its texture. Returns the bytes uploaded.
    pub fn set_far_part(
        &mut self,
        index: usize,
        mesh: Option<&MeshData>,
        quantum: f32,
        hash: u64,
        normal_map: Option<&NormalMap>,
    ) -> u64 {
        if self.far.len() <= index {
            self.far.resize(index + 1, None);
        }
        let Some(data) = mesh else {
            if let Some(part) = self.far[index].take() {
                self.world.remove_instance(part.instance);
                self.world.remove_mesh(part.mesh);
                self.drop_far_map(part.mapped);
            }
            return 0;
        };
        let before = self.world.work().upload_bytes;
        let old = self.far[index];
        let kept = old.and_then(|part| part.mapped.zip(part.map_extent));
        let (mesh, mapped, map_extent) = match normal_map {
            Some(map) => {
                let extent = (map.origin, map.size, map.texel);
                let mapped = match kept {
                    Some((mapped, old_extent)) if old_extent == extent => mapped,
                    _ => {
                        let texture = self.world.add_texture(&normal_texture(map));
                        let material = self.world.add_material(&mapped(far_material(), texture));
                        (material, texture)
                    }
                };
                let mesh = self.world.add_mesh(&with_map_uvs(data.clone(), map));
                (mesh, Some(mapped), Some(extent))
            }
            None => (
                self.world
                    .add_compact_mesh(data, quantum)
                    .unwrap_or_else(|_| self.world.add_mesh(data)),
                None,
                None,
            ),
        };
        if let Some(old) = old.and_then(|part| part.mapped)
            && Some(old) != mapped
        {
            self.drop_far_map(Some(old));
        }
        let drawn = Instance {
            mesh,
            material: mapped.map_or(self.layers.materials[&Layer::Far], |(material, _)| material),
            world_from_local: Mat4::IDENTITY,
            previous_world_from_local: None,
            skin: None,
            shadow: casting(Layer::Far),
            appearance: Default::default(),
        };
        let instance = match old {
            // The part's instance stays; only its mesh is new.
            Some(old) => {
                self.world.set_instance(old.instance, drawn);
                self.world.remove_mesh(old.mesh);
                old.instance
            }
            None => self.world.add_instance(drawn),
        };
        self.far[index] = Some(FarPart {
            mesh,
            instance,
            hash,
            triangles: data.indices.len() as u64 / 3,
            mapped,
            map_extent,
        });
        self.world.work().upload_bytes - before
    }

    /// Frees a far part's own material and normal map (#158).
    fn drop_far_map(&mut self, mapped: Option<(MaterialId, TextureId)>) {
        if let Some((material, texture)) = mapped {
            self.world.remove_material(material);
            self.world.remove_texture(texture);
        }
    }

    /// The far terrain's parts drawn over their normal maps (#158).
    pub fn mapped_far_parts(&self) -> usize {
        self.far
            .iter()
            .flatten()
            .filter(|p| p.mapped.is_some())
            .count()
    }

    /// The hash part `index` of the far terrain was drawn with, if it is drawn.
    pub fn far_part_hash(&self, index: usize) -> Option<u64> {
        self.far.get(index).copied().flatten().map(|part| part.hash)
    }

    /// Draws no far terrain.
    pub fn clear_far(&mut self) {
        for index in 0..self.far.len() {
            self.set_far_part(index, None, 1.0, 0, None);
        }
        self.far.clear();
    }

    /// The far terrain's triangles, when it is drawn.
    pub fn far_triangles(&self) -> Option<u64> {
        let parts = self.far.iter().flatten();
        (parts.clone().count() > 0).then(|| parts.map(|part| part.triangles).sum())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small flat terrain with one tree, one rock and one building, as a consumer hands a
    /// chunk over.
    fn tree_chunk() -> Chunk {
        let at = Vec3::new(0.5, 0.0, 0.5);
        Chunk {
            terrain: Some(MeshData {
                positions: vec![Vec3::ZERO, Vec3::X, Vec3::Z],
                normals: vec![Vec3::Y; 3],
                colors: vec![Vec4::ONE; 3],
                indices: vec![0, 2, 1],
                ..MeshData::default()
            }),
            plants: vec![Plant {
                model: worldgen_forest::Model::all().next().unwrap(),
                world_from_local: Mat4::from_translation(at),
                origin: at,
                scale: 1.0,
                tint: Vec3::ONE,
            }],
            rocks: vec![Rock {
                piece: 13,
                world_from_local: Mat4::from_translation(Vec3::X * 2.0),
                origin: Vec3::X * 2.0,
                scale: 1.0,
            }],
            buildings: worldgen_outpost::unpack(&[0.0; worldgen_outpost::BUILDING_FLOATS]),
            ..Chunk::default()
        }
    }

    /// Without the kits nothing stands in for them (#194): the chunk draws its terrain and no
    /// tree, rock or building, before and after the camera moves.
    #[test]
    fn without_the_kits_a_chunk_draws_its_terrain_alone() {
        let chunk = tree_chunk();
        assert!(!chunk.is_empty());
        assert!(Chunk::default().is_empty());
        assert_eq!(chunk.scenery(None, None), (vec![], vec![]));
        let mut scene = ChunkScene::<u32>::mirrored();
        scene.accept(1, &chunk);
        scene.set_shown(1, true);
        let eye = Vec3::new(0.0, 2.0, 0.0);
        assert_eq!(scene.update_forest(eye), ForestWork::default());
        assert_eq!(scene.update_rocks(eye), RockWork::default());
        assert_eq!(scene.update_buildings(eye, 1.0), 0);
        let shown = scene.shown_instances();
        assert_eq!(shown, BTreeMap::from([(Layer::Terrain, 1)]));
        assert_eq!(
            scene.handles(1).unwrap().meshes.len(),
            1,
            "the terrain's mesh alone"
        );
    }

    /// The same composition on a mirrored `World` (#193, render-engine#551): no device, and the
    /// page's three-lighting receives what the chunk lifecycle did, in order.
    #[test]
    fn a_mirrored_scene_hands_the_chunk_lifecycle_to_the_page() {
        let mut scene = ChunkScene::<u32>::mirrored();
        let layers = scene.world_mut().mirror_changes(&[]);
        assert!(
            layers.commands.contains(r#""material""#),
            "the layers' materials"
        );
        scene.accept(1, &tree_chunk());
        scene.set_shown(1, true);
        let shown = scene.world_mut().mirror_changes(&[]);
        for op in ["mesh", "batch", "rows"] {
            assert!(shown.commands.contains(&format!(r#""op":"{op}""#)), "{op}");
        }
        // Its terrain.
        assert!(shown.work.rows >= 1);
        assert_eq!(scene.world_mut().mirror_changes(&[]).commands, "[]");
        assert!(scene.evict(1));
        let evicted = scene.world_mut().mirror_changes(&[]);
        assert!(evicted.commands.contains(r#""op":"dropMesh""#));
    }

    /// The ways' surfaces (#266): drawn once the textured ground is here, each with its
    /// surface's material, kept from acceptance to eviction like the chunk's other meshes; a
    /// surface the terrain set lacks draws nothing.
    #[test]
    fn a_chunk_draws_its_ways_with_their_surfaces_materials() {
        use render_engine::{
            layered::{LayerLibrary, SurfaceLayer},
            material::TextureData,
            wgpu,
        };
        let mut scene = ChunkScene::<u32>::mirrored();
        let texel = TextureData {
            width: 1,
            height: 1,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            levels: vec![vec![200; 4]],
            sampler: Default::default(),
        };
        let library = LayerLibrary {
            colors: scene.world_mut().add_texture_array(&[texel.clone(), texel]),
            normals: None,
        };
        let layer = SurfaceLayer::new(0, 2.0);
        let mut ground = GroundLayers::new(library, [layer; 4], [Vec3::splat(0.5); 4]);
        ground.ways[usize::from(WaySurface::Gravel.index())] = Some(SurfaceLayer::new(1, 2.0));
        ground.ways[usize::from(WaySurface::Earth.index())] = Some(layer);
        let piece = |surface| {
            (
                surface,
                MeshData {
                    positions: vec![Vec3::ZERO, Vec3::X, Vec3::Z],
                    normals: vec![Vec3::Y; 3],
                    colors: vec![Vec4::ONE; 3],
                    indices: vec![0, 2, 1],
                    ..MeshData::default()
                },
            )
        };
        let chunk = Chunk {
            ways: vec![
                piece(WaySurface::Gravel),
                piece(WaySurface::Earth),
                piece(WaySurface::Cobble),
            ],
            ..tree_chunk()
        };
        let ways = |scene: &ChunkScene<u32>| {
            scene
                .handles(1)
                .unwrap()
                .meshes
                .iter()
                .filter(|(layer, _)| *layer == Layer::Ways)
                .count()
        };
        // Before the textured ground, the ways are its worn colour alone.
        scene.accept(1, &chunk);
        assert_eq!(ways(&scene), 0);
        scene.set_ground(ground);
        scene.accept(1, &chunk);
        assert_eq!(ways(&scene), 2);
        scene.set_shown(1, true);
        assert_eq!(scene.shown_instances()[&Layer::Ways], 2);
        assert!(scene.evict(1));
    }

    /// A coarse level's normal map (#158): with the textured ground its terrain draws with its
    /// own material over the map, its mesh reading the map at its world position, and eviction
    /// frees both; the far terrain's parts likewise, a part keeping its map's extent keeping its
    /// texture. On a mirrored world the page receives the map and the object-space material.
    #[test]
    fn coarse_levels_draw_over_their_normal_maps() {
        use render_engine::{
            layered::{LayerLibrary, SurfaceLayer},
            material::TextureData,
            wgpu,
        };
        let mut scene = ChunkScene::<u32>::mirrored();
        let texel = TextureData {
            width: 1,
            height: 1,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            levels: vec![vec![200; 4]],
            sampler: Default::default(),
        };
        let library = LayerLibrary {
            colors: scene.world_mut().add_texture_array(&[texel.clone(), texel]),
            normals: None,
        };
        let ground = GroundLayers::new(
            library,
            [SurfaceLayer::new(0, 2.0); 4],
            [Vec3::splat(0.5); 4],
        );
        let map = NormalMap::bake([0.0, 0.0], [4.0, 4.0], 1.0, |x, _| x * 0.5);
        let chunk = Chunk {
            normal_map: Some(map.clone()),
            ..tree_chunk()
        };
        // Before the textured ground, the shared material: no layers to build on the map.
        scene.accept(1, &chunk);
        assert_eq!(scene.mapped_chunks(), 0);
        scene.set_ground(ground);
        scene.world_mut().mirror_changes(&[]);
        scene.accept(1, &chunk);
        scene.accept(2, &tree_chunk());
        assert_eq!(scene.mapped_chunks(), 1);
        scene.set_shown(1, true);
        let changes = scene.world_mut().mirror_changes(&[]).commands;
        assert!(changes.contains(r#""op":"texture""#), "{changes}");
        assert!(changes.contains("bject"), "an object-space map: {changes}");
        let materials = |scene: &ChunkScene<u32>, key| {
            scene.chunks[&key]
                .instances
                .iter()
                .find(|(layer, _)| *layer == Layer::Terrain)
                .map(|(_, instance)| instance.material)
                .unwrap()
        };
        assert_ne!(materials(&scene, 1), materials(&scene, 2));
        assert_eq!(
            materials(&scene, 2),
            scene.layers.materials[&Layer::Terrain]
        );
        assert!(scene.evict(1));
        let evicted = scene.world_mut().mirror_changes(&[]).commands;
        assert!(evicted.contains(r#""op":"dropMaterial""#), "{evicted}");
        assert_eq!(scene.mapped_chunks(), 0);

        let part = chunk.terrain.clone().unwrap();
        scene.set_far_part(0, Some(&part), 1.0 / 128.0, 7, Some(&map));
        assert_eq!(scene.mapped_far_parts(), 1);
        let first = scene.far[0].unwrap().mapped;
        scene.set_far_part(0, Some(&part), 1.0 / 128.0, 8, Some(&map));
        assert_eq!(
            scene.far[0].unwrap().mapped,
            first,
            "the same extent keeps its map"
        );
        scene.set_far_part(0, Some(&part), 1.0 / 128.0, 9, None);
        assert_eq!(scene.mapped_far_parts(), 0);
        scene.clear_far();
    }

    /// The frame's bodies reach the `World` once, while the field is on (#254): on a mirrored
    /// world they cross to the page when they changed, and the field turning off clears them.
    /// The ground under the field is its tile's.
    #[test]
    fn bodies_reach_the_world_while_the_field_is_on() {
        let interactors = |commands: &str| commands.matches(r#""op":"grassInteractors""#).count();
        let mut scene = ChunkScene::<u32>::mirrored();
        scene.world_mut().mirror_changes(&[]);
        let player = crate::trample::upright_body(Vec3::new(1.0, 1.45, 1.0), 0.55, 0.35);
        // No field, no bodies.
        scene.set_grass_interactors(&[player]);
        assert!(scene.grass_interactors().is_empty());
        assert_eq!(
            interactors(&scene.world_mut().mirror_changes(&[]).commands),
            0
        );

        let field = worldgen_meadow::field::GrassField {
            origin: [0.0, 0.0],
            size: 2.0,
            samples: 3,
            heights: vec![0.0, 0.0, 0.0, 0.5, 0.5, 0.5, 1.0, 1.0, 1.0],
            coverage: vec![[255, 0, 0, 0, 0]; 9],
        };
        scene.set_grass_field(Some(MeadowQuality::Medium));
        scene.accept(
            1,
            &Chunk {
                grass: Some(crate::meadow::field_tile(&field)),
                ..tree_chunk()
            },
        );
        assert_eq!(scene.grass_ground_at(1.0, 1.0), None, "not shown yet");
        scene.set_shown(1, true);
        assert!((scene.grass_ground_at(1.0, 1.0).unwrap() - 0.5).abs() < 1e-6);
        assert_eq!(scene.grass_ground_at(3.0, 1.0), None);
        scene.world_mut().mirror_changes(&[]);

        scene.set_grass_interactors(&[player]);
        assert_eq!(scene.grass_interactors(), [player]);
        assert_eq!(
            interactors(&scene.world_mut().mirror_changes(&[]).commands),
            1
        );
        // The same body again: nothing crosses.
        scene.set_grass_interactors(&[player]);
        assert_eq!(
            interactors(&scene.world_mut().mirror_changes(&[]).commands),
            0
        );
        // The field off: the bodies are cleared, and stay cleared.
        scene.set_grass_field(None);
        assert!(scene.grass_interactors().is_empty());
        assert_eq!(
            interactors(&scene.world_mut().mirror_changes(&[]).commands),
            1
        );
        scene.set_grass_interactors(&[player]);
        assert!(scene.grass_interactors().is_empty());
    }

    /// One `ViewSettings` for every lane: the grass field's view while it is on, a breeze for
    /// the grass, the profile's water effects and the debanding as asked.
    #[test]
    fn the_view_settings_follow_the_scene() {
        let capabilities = render_engine::quality::Capabilities {
            max_texture_size: 8192,
            max_texture_array_layers: 256,
            msaa_samples: 4,
            clustered_lighting: false,
            gpu_culling: false,
            gpu_cut: false,
            sky: true,
            unclipped_depth: false,
            timestamps: false,
            max_shadowed_point_lights: 4,
            max_shadowed_spot_lights: 4,
            max_anisotropy: 16,
            light_shafts: false,
            bloom: false,
            ambient_occlusion: false,
            water_reflections: false,
            underwater: false,
            render_scale: false,
            overlay: false,
        };
        let mut scene = ChunkScene::<u32>::mirrored();
        for profile in render_engine::quality::QualityProfile::ALL {
            let quality = profile.resolve(&capabilities);
            let view = scene.view_settings(&quality, true);
            assert_eq!((view.grass, view.wind), (None, None));
            assert_eq!(view.water_effects, quality.settings.water);
            assert!(view.deband_dither);
            assert!(!scene.view_settings(&quality, false).deband_dither);
        }
        let quality = render_engine::quality::QualityProfile::High.resolve(&capabilities);
        scene.set_grass_field(Some(MeadowQuality::Medium));
        let view = scene.view_settings(&quality, true);
        assert_eq!(view.grass, Some(field_view(MeadowQuality::Medium)));
        assert_eq!(view.wind, Some(Wind::default()));
        // No light shafts on a device without them, nor height fog to draw them in.
        assert_eq!(
            view.light_shafts,
            render_engine::height_fog::LightShafts::Off
        );
    }
}
