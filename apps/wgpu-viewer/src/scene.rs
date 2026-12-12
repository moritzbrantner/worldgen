//! The viewer's scene in one render-engine `World` (#123).
//!
//! render-engine owns the GPU resources and the drawing; this module owns the
//! scene's composition. Each streamed chunk's terrain, overhang and water
//! meshes are uploaded when the runtime accepts the chunk and removed when it
//! evicts it ([`ChunkScene::accept`], [`ChunkScene::evict`]): those mesh
//! handles live exactly as long as the chunk is resident. A resident chunk is
//! drawn through retained instances, which exist while it is the LOD shown
//! for a desired chunk ([`ChunkScene::show`]): its own meshes and its trees,
//! shrubs and rocks as instances of meshes the whole world shares. Every
//! layer has its own material, so later material work (#124–#129) changes a
//! layer without touching the chunk lifecycle. A shown chunk's meadow
//! patches (#125) are retained instances too, which the camera's distance
//! keeps per tile ([`ChunkScene::update_meadow`], `worldgen_meadow::render`),
//! or, with the grass field (#142), a grass tile of render-engine's procedural
//! grass while shown ([`ChunkScene::set_grass_field`]), the kit keeping its
//! flowers.
//! With the Greyhaven tree, pine and nature kits (#155), the trees and shrubs
//! are the kits' plants (`worldgen_forest`): each chunk's plants are retained
//! instances at the levels of detail the camera's distance keeps, cross-faded
//! ([`ChunkScene::update_forest`]); a plant whose kit is not fetched keeps its
//! primitive.
//!
//! The frame's lighting is the outdoor light's (#128, `worldgen_light`): a
//! preset at the viewer's day clock, within the quality profile
//! ([`world_scene`]); the valley benchmark keeps a plain sky colour so its
//! image comparisons can find holes ([`plain_scene`]).

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::mpsc,
    time::Instant,
};

use glam::{Mat4, Quat, Vec2, Vec3, Vec4};
use render_engine::{
    grass::{GrassTile, GrassView},
    layered::{Cover, LayerProjection, LayeredSurface, Overlay, SurfaceLayer},
    material::{
        Channel, DetailNormal, FlowSpace, Mapping, Moss, Sampling, StandardMaterial, SurfaceMask,
        WaterMaterial, WaterReflections, Wetness,
    },
    mesh::MeshData,
    quality::{QualityProfile, ResolvedQuality},
    renderer::{Renderer, Viewport, Warmup},
    scene::{Ambient, Camera, Scene, ShadowFilter, ShadowMapSizes, Sun, Tonemapping},
    world::{
        GrassTileId, Instance, InstanceId, MaterialId, MeshId, ShadowCasting, TextureId, World,
    },
};
use worldgen_core::{
    BuildingPlacement, ChunkCoord, FarKey, FarTerrain, FarTerrainMesh, ShownChunk, WorldInstance,
};
use worldgen_forest::{
    Plant, plant_shrub, plant_tree,
    render::{Bark, ForestKit, ForestLayer, ForestWork, ShownForest, declared_materials},
};
use worldgen_meadow::{
    MeadowChunk, Quality as MeadowQuality,
    render::{Kit, MeadowLayer, MeadowWork, ShownMeadow, field_species, field_view, tint_ground},
};
use worldgen_outpost::{
    Tier,
    render::{BuildingLayer, Kit as OutpostKit, LodView, ShownBuildings},
};
use worldgen_rocks::{
    Rock,
    render::{Detail as RockDetail, RockKit, RockLayer, RockWork, ShownRocks},
};
use worldgen_runtime::{ChunkKey, PlannedChunk};

use crate::{
    mesh::{ChunkPayload, POSITION_QUANTUM, WATER_FALLBACK_DEPTH, vectors},
    props,
};

/// The valley benchmark's clear colour (linear), which its hole detection
/// takes for "no terrain".
pub const SKY: [f32; 3] = [0.42, 0.62, 0.86];
pub const FOV_Y_DEGREES: f32 = 60.0;
pub const NEAR: f32 = 0.5;

/// What draws the meadow's grass (#142).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GrassSource {
    /// render-engine's procedural grass field; the kit draws the flowers.
    #[default]
    Field,
    /// The kit's card patches (#125).
    Kit,
}

impl GrassSource {
    pub fn name(self) -> &'static str {
        match self {
            Self::Field => "field",
            Self::Kit => "kit",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        [Self::Field, Self::Kit]
            .into_iter()
            .find(|source| source.name() == name)
    }
}

/// The layers a chunk draws, each with its own material.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Layer {
    Terrain,
    Overhang,
    Water,
    Trunk,
    Crown,
    Shrub,
    Rock,
    /// The outpost kit's buildings (#126): many materials, so not in
    /// [`Layer::ALL`].
    Building,
    /// The forests' kit plants (#155): many materials, so not in
    /// [`Layer::ALL`].
    Forest,
    /// The rock kits' pieces (`docs/rocks.md`): many materials, so not in
    /// [`Layer::ALL`].
    Rocks,
    /// The simplified far terrain beyond the shown chunks (#150).
    Far,
}

impl Layer {
    #[cfg(test)]
    /// The layers with one material each.
    pub const ALL: [Self; 8] = [
        Self::Far,
        Self::Terrain,
        Self::Overhang,
        Self::Water,
        Self::Trunk,
        Self::Crown,
        Self::Shrub,
        Self::Rock,
    ];
}

/// The world's per-layer materials and the scenery's shared meshes.
struct Layers {
    materials: BTreeMap<Layer, MaterialId>,
    shared: BTreeMap<Layer, MeshId>,
    /// Each rock piece's stand-in (`worldgen_rocks::primitive`), by index
    /// into `worldgen_rocks::PIECES`, for pieces whose kit is not fetched.
    rocks: Vec<MeshId>,
}

/// A linear colour from an sRGB hex value.
fn srgb(hex: u32) -> Vec4 {
    let channel = |shift: u32| {
        let encoded = ((hex >> shift) & 0xff) as f32 / 255.0;
        if encoded <= 0.040_45 {
            encoded / 12.92
        } else {
            ((encoded + 0.055) / 1.055).powf(2.4)
        }
    };
    Vec4::new(channel(16), channel(8), channel(0), 1.0)
}

/// The river and lakes' water (#124; `apps/web-render` and the browser's
/// WebGL 2 lane take the same values). The mesh carries the flow plane as
/// UVs in metres, u downstream, and the local current and the foam its shore
/// allows as vertex colour ([`crate::mesh`]): a clear stream, fastest
/// mid-river, slack at the banks and still on the lakes, with small waves,
/// foam only in the shallowest margins and caustics on the visible bed.
pub fn water_material() -> WaterMaterial {
    WaterMaterial {
        flow: Vec2::new(0.6, 0.0),
        flow_space: FlowSpace::Uv,
        vertex_inputs: true,
        ripple_scale: 0.9,
        ripple_strength: 0.05,
        waves: 0.04,
        wave_length: 0.6,
        foam: 0.45,
        foam_depth: 0.15,
        foam_width: 0.5,
        caustics: 0.15,
        caustic_scale: 0.6,
        fallback_depth: WATER_FALLBACK_DEPTH,
        ..WaterMaterial::default()
    }
}

/// The water's quality tier on `viewport` (#124): the profile's effects, and
/// local reflections of the banks and trees unless the profile is low.
pub fn apply_water(renderer: &Renderer, viewport: &mut Viewport, quality: &ResolvedQuality) {
    quality.apply_water(viewport);
    // Every plane draws: render-engine's hidden-water skip (`skip_hidden`, #307) begins
    // occlusion queries in a main-pass part without a query set on WebGPU, which invalidates
    // the frame's command buffer (a black frame).
    let reflections = (quality.profile != QualityProfile::Low).then(|| WaterReflections {
        skip_hidden: false,
        ..WaterReflections::default()
    });
    viewport.set_water_reflections(renderer, reflections);
}

/// A layer's detail normal map from asset-tooling's surface-detail set
/// (#127): its texture in the `World`, the metres one repeat covers, the
/// descriptor's strength and fade.
#[derive(Clone, Copy, Debug)]
pub struct Detail {
    pub texture: TextureId,
    pub tile_metres: f32,
    pub strength: f32,
    pub fade: [f32; 2],
}

/// The detail maps of the dressed layers (#127): `None` until they are set.
#[derive(Clone, Copy, Debug, Default)]
struct Dressing {
    terrain: Option<Detail>,
    rock: Option<Detail>,
    trunk: Option<Detail>,
    /// The broadleaves' bark (#155); the conifers' is `trunk`'s.
    bark_broadleaf: Option<Detail>,
}

impl Dressing {
    /// The bark the forests' kits draw with (#155).
    fn bark(&self) -> Bark {
        Bark {
            broadleaf: self.bark_broadleaf.map(|d| d.texture),
            conifer: self.trunk.map(|d| d.texture),
        }
    }

    /// The stone detail the rock kits' pieces draw with (`docs/rocks.md`).
    fn rock_detail(&self) -> Option<RockDetail> {
        self.rock.map(|d| RockDetail {
            texture: d.texture,
            tile_metres: d.tile_metres,
            strength: d.strength,
            fade: d.fade,
        })
    }
}

/// World-mapped sampling of the detail map: the layers have no UVs, and the
/// ground's mapping runs on across chunks and instances. Triplanar, so slopes,
/// boulders and trunks do not smear; flat ground reads one projection.
fn world_mapped(detail: Option<Detail>) -> (Option<Sampling>, Option<DetailNormal>) {
    let Some(detail) = detail else {
        return (None, None);
    };
    let sampling = Sampling {
        mapping: Mapping::Triplanar {
            metres_per_tile: detail.tile_metres,
            sharpness: 4.0,
            skip_below: 0.05,
        },
        ..Sampling::default()
    };
    let normal = DetailNormal {
        texture: detail.texture,
        uv_scale: 1.0,
        strength: detail.strength,
        fade_start: detail.fade[0],
        fade_end: detail.fade[1],
    };
    (Some(sampling), Some(normal))
}

/// The ground (#127; `apps/web-render` and the WebGL 2 lane take the same
/// values): the chunk's vertex colours, soil and litter detail, and wet
/// banks from the vertex alpha (`ChunkSnapshot::wetness`). Wet ground is
/// already darkened in the colours, so wetness only smooths it to a sheen.
/// With the terrain kit's layers (`ground`), the ground is textured instead:
/// the layers bring their own normals, so it takes no detail normal.
pub fn terrain_material(detail: Option<Detail>, ground: Option<&GroundLayers>) -> StandardMaterial {
    let (sampling, detail_normal) = match ground {
        Some(_) => (None, None),
        None => world_mapped(detail),
    };
    StandardMaterial {
        base_color: Vec4::ONE,
        perceptual_roughness: 0.92,
        sampling,
        detail_normal,
        layered: ground.map(|ground| ground.surface),
        wetness: Some(Wetness {
            darkening: 0.0,
            perceptual_roughness: 0.3,
            mask: SurfaceMask::VertexColor(Channel::A),
            ..Wetness::SOAKED
        }),
        ..StandardMaterial::default()
    }
}

/// The textured ground (#127; `apps/web-render` and the WebGL 2 lane take
/// the same): asset-tooling's scanned ground materials as render-engine
/// layers, mapped in the world so they run on across chunks. Grass lies
/// everywhere; the forests' litter covers by each vertex's red mask, the
/// banks' gravel by its blue and exposed rock by its green ([`Self::mask`]).
#[derive(Clone, Copy, Debug)]
pub struct GroundLayers {
    pub surface: LayeredSurface,
    /// Each layer's mean colour (linear), in the blend's order.
    pub means: [Vec3; 4],
}

impl GroundLayers {
    /// Grass, forest litter, gravel and rock (`terrain_kit::USED`'s order).
    pub fn new(layers: [SurfaceLayer; 4], means: [Vec3; 4]) -> Self {
        let [grass, forest, gravel, rock] = layers;
        let overlay = |layer, channel| {
            Some(Overlay {
                layer,
                cover: Cover::mask(channel),
            })
        };
        Self {
            surface: LayeredSurface {
                overlays: [
                    overlay(forest, Channel::R),
                    overlay(gravel, Channel::B),
                    overlay(rock, Channel::G),
                ],
                projection: LayerProjection::World,
                ..LayeredSurface::new(grass)
            },
            means,
        }
    }

    /// A vertex's masks: the litter under the crowns (`worldgen_forest::canopy`)
    /// as red, then its exposed rock and bank gravel (`ChunkSnapshot::ground`).
    pub fn mask(litter: u8, ground: [u8; 2]) -> [u8; 4] {
        [litter, ground[0], ground[1], 0]
    }

    /// The vertex colour `color` as a tint of the layers: the colour over the
    /// mean colour the blend has there. The textured ground keeps its colour
    /// on average, so it meets the far terrain, which draws the colours alone.
    pub fn tint(&self, color: Vec4, mask: [u8; 4]) -> Vec4 {
        let mask = Vec4::from_array(mask.map(|m| f32::from(m) / 255.0));
        let mean = self
            .surface
            .shares(mask, Vec3::Y)
            .color(self.means, Vec3::ONE);
        (color.truncate() / mean.max(Vec3::splat(0.01))).extend(color.w)
    }

    /// `terrain` with its masks and its colours as tints. `litter` and
    /// `ground` are per vertex (one and two bytes); empty ones mask nothing.
    pub fn dress(&self, terrain: &MeshData, litter: &[u8], ground: &[u8]) -> MeshData {
        let surface_mask: Vec<[u8; 4]> = (0..terrain.positions.len())
            .map(|vertex| {
                let at = |values: &[u8], index: usize| values.get(index).copied().unwrap_or(0);
                Self::mask(
                    at(litter, vertex),
                    [at(ground, vertex * 2), at(ground, vertex * 2 + 1)],
                )
            })
            .collect();
        let colors = terrain
            .colors
            .iter()
            .zip(&surface_mask)
            .map(|(color, mask)| self.tint(*color, *mask))
            .collect();
        MeshData {
            colors,
            surface_mask,
            ..terrain.clone()
        }
    }
}

/// The rocks (#127): rough split stone, with damp moss on their flat tops.
pub fn rock_material(detail: Option<Detail>) -> StandardMaterial {
    let (sampling, detail_normal) = world_mapped(detail);
    StandardMaterial {
        base_color: srgb(0x77756f),
        perceptual_roughness: 0.98,
        sampling,
        detail_normal,
        moss: Some(Moss {
            amount: 0.5,
            facing: 0.82,
            softness: 0.1,
            ..Moss::FOREST
        }),
        ..StandardMaterial::default()
    }
}

/// The trunks (#127): conifer bark, its plates stacking along the trunk.
pub fn trunk_material(detail: Option<Detail>) -> StandardMaterial {
    let (sampling, detail_normal) = world_mapped(detail);
    StandardMaterial {
        base_color: srgb(0x5a3b22),
        perceptual_roughness: 1.0,
        sampling,
        detail_normal,
        ..StandardMaterial::default()
    }
}

impl Layers {
    fn new(world: &mut World) -> Self {
        let lit = |base_color: Vec4, roughness: f32| StandardMaterial {
            base_color,
            perceptual_roughness: roughness,
            ..StandardMaterial::default()
        };
        let materials = BTreeMap::from([
            // Terrain colours are the chunk's vertex colours.
            (
                Layer::Terrain,
                world.add_material(&terrain_material(None, None)),
            ),
            // The far terrain's are its coarse biome tint (#150).
            (Layer::Far, world.add_material(&lit(Vec4::ONE, 0.92))),
            (
                // A building's collision massing (#126), drawn in plain plaster
                // only where the outpost kit is not fetched.
                Layer::Overhang,
                world.add_material(&StandardMaterial {
                    double_sided: true,
                    ..lit(srgb(0xb8ae9c), 0.9)
                }),
            ),
            (Layer::Water, world.add_water_material(&water_material())),
            (Layer::Trunk, world.add_material(&trunk_material(None))),
            (Layer::Crown, world.add_material(&lit(srgb(0x245b2c), 0.94))),
            (Layer::Shrub, world.add_material(&lit(srgb(0x3e6f2e), 1.0))),
            (Layer::Rock, world.add_material(&rock_material(None))),
        ]);
        let shared = BTreeMap::from([
            (
                Layer::Trunk,
                world.add_mesh(&props::cylinder(0.28, 0.18, 2.1, 7)),
            ),
            (Layer::Crown, world.add_mesh(&props::cone(1.05, 2.9, 8))),
            (Layer::Shrub, world.add_mesh(&props::sphere(1.0))),
        ]);
        let rocks = (0..worldgen_rocks::PIECES.len())
            .map(|piece| world.add_mesh(&rock_primitive(piece)))
            .collect();
        Self {
            materials,
            shared,
            rocks,
        }
    }
}

/// A rock piece's stand-in (`worldgen_rocks::primitive`) as a mesh.
fn rock_primitive(piece: usize) -> MeshData {
    let (positions, normals, indices) = worldgen_rocks::primitive(piece);
    MeshData {
        positions: positions.into_iter().map(Vec3::from_array).collect(),
        normals: normals.into_iter().map(Vec3::from_array).collect(),
        indices,
        ..MeshData::default()
    }
}

/// A chunk's scenery: the primitives' placements (as the browser places
/// them), the rocks' stand-ins by piece, and the plants and rocks the kits'
/// layers draw (#155, `docs/rocks.md`) in place of their primitives.
#[derive(Default)]
struct Scenery {
    placements: Vec<(Layer, Mat4)>,
    stand_ins: Vec<(usize, Mat4)>,
    plants: Vec<Plant>,
    rocks: Vec<Rock>,
}

fn scenery(
    payload: &ChunkPayload,
    forest: Option<&ForestLayer>,
    rock_layer: Option<&RockLayer>,
) -> Scenery {
    let upright = |instance: &WorldInstance, lift: f32| {
        let [x, y, z] = instance.position;
        Mat4::from_scale_rotation_translation(
            Vec3::splat(instance.scale),
            Quat::from_rotation_y(instance.rotation),
            Vec3::new(x, y + lift * instance.scale, z),
        )
    };
    let drawn = |plant: Option<Plant>| plant.filter(|p| forest.is_some_and(|f| f.draws(p)));
    let mut placements = Vec::new();
    let mut plants = Vec::new();
    for tree in &payload.trees {
        if let Some(plant) = drawn(plant_tree(tree)) {
            plants.push(plant);
            continue;
        }
        placements.push((Layer::Trunk, upright(tree, 1.05)));
        placements.push((Layer::Crown, upright(tree, 2.5)));
    }
    for shrub in &payload.shrubs {
        if let Some(plant) = drawn(Some(plant_shrub(shrub, &payload.trees))) {
            plants.push(plant);
            continue;
        }
        placements.push((Layer::Shrub, upright(shrub, 0.0)));
    }
    // The understory has no primitive: it is drawn from its kits or not at all.
    plants.extend(payload.understory.iter().filter_map(|p| drawn(Some(*p))));
    // Rocks whose kit is fetched are the kits' pieces, which follow the
    // camera; the rest stand in as primitives fitted to their piece.
    let mut stand_ins = Vec::new();
    let mut rocks = Vec::new();
    for (_, rock) in worldgen_rocks::rocks(&payload.rocks) {
        if rock_layer.is_some_and(|layer| layer.draws(&rock)) {
            rocks.push(rock);
        } else {
            stand_ins.push((rock.piece, rock.world_from_local));
        }
    }
    Scenery {
        placements,
        stand_ins,
        plants,
        rocks,
    }
}

/// The colours of a chunk's terrain on its border (its outermost vertices),
/// by whole-metre position.
fn border_colors(terrain: &MeshData) -> Vec<([i32; 2], Vec4)> {
    let bounds = |axis: fn(&Vec3) -> f32| {
        terrain
            .positions
            .iter()
            .map(axis)
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), v| {
                (lo.min(v), hi.max(v))
            })
    };
    let (x, z) = (bounds(|p| p.x), bounds(|p| p.z));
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

/// Which shadow views a layer casts into: scenery small enough to vanish in
/// the far cascades stays out of them.
fn casting(layer: Layer) -> ShadowCasting {
    match layer {
        // The far terrain lies beyond the sun's shadow distance.
        Layer::Water | Layer::Far => ShadowCasting::NONE,
        Layer::Shrub | Layer::Rock => ShadowCasting {
            sun_cascades: 2,
            ..ShadowCasting::ALL
        },
        _ => ShadowCasting::ALL,
    }
}

/// One resident chunk: its own meshes from acceptance to eviction, every
/// instance it draws, and their handles while it is shown.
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
    /// Its grass field tile (#142) and, while shown with the field on, its
    /// handle.
    grass: Option<GrassTile>,
    grass_shown: Option<GrassTileId>,
    /// Its buildings (#126) and, while shown, their instances at their
    /// levels of detail (#146).
    buildings: Vec<BuildingPlacement>,
    buildings_shown: ShownBuildings,
    /// Its trees and shrubs the forest layer draws (#155) and, while shown,
    /// their instances at their levels of detail.
    plants: Vec<Plant>,
    forest_shown: ShownForest,
    /// Its rocks the rock layer draws (`docs/rocks.md`) and, while shown,
    /// their instances at their levels of detail.
    rocks: Vec<Rock>,
    rocks_shown: ShownRocks,
    /// The colours its terrain drew on its border, by whole-metre position,
    /// which the far terrain takes where it meets it (#150): the grass field
    /// tints the chunks' ground (#142).
    border: Vec<([i32; 2], Vec4)>,
}

/// The far terrain (#150): one mesh, rebuilt on its own thread when the shown
/// chunks change, and uploaded when it arrives.
struct Far {
    requests: mpsc::Sender<FarKey>,
    results: mpsc::Receiver<(FarKey, FarTerrainMesh, f64)>,
    /// The last key asked for and the one drawn.
    asked: Option<FarKey>,
    drawn_key: Option<FarKey>,
    /// Each part's mesh, instance and hash (#152).
    drawn: Vec<Option<(MeshId, InstanceId, u64)>>,
    stats: FarStats,
}

/// Builds the far terrain for the latest key asked, skipping keys a newer one
/// replaced before it started.
fn far_thread(
    mut terrain: FarTerrain,
    requests: mpsc::Receiver<FarKey>,
    results: mpsc::Sender<(FarKey, FarTerrainMesh, f64)>,
) {
    while let Ok(mut key) = requests.recv() {
        while let Ok(newer) = requests.try_recv() {
            key = newer;
        }
        let started = Instant::now();
        let mesh = terrain.build(key.center, &key.shown);
        let ms = started.elapsed().as_secs_f64() * 1000.0;
        if results.send((key, mesh, ms)).is_err() {
            return;
        }
    }
}

/// The far terrain's builds so far and its current mesh.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FarStats {
    pub builds: u32,
    /// Milliseconds of the first build, which samples every vertex.
    pub first_ms: f64,
    /// Milliseconds of the builds on the far terrain's thread: the last, the
    /// most and the total.
    pub last_ms: f64,
    pub max_ms: f64,
    pub total_ms: f64,
    /// Main-thread milliseconds of the uploads: the most and the total.
    pub upload_max_ms: f64,
    pub upload_total_ms: f64,
    /// Surface samples of every build together (the rest were cached).
    pub sampled: u64,
    pub triangles: u64,
    pub vertices: u64,
    /// Bytes every upload together, and how many parts they re-uploaded
    /// (#152: only the parts that changed).
    pub bytes: u64,
    pub parts_uploaded: u64,
}

/// A resident chunk's handles: its meshes and, while shown, its instances.
#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChunkHandles {
    pub meshes: Vec<(Layer, MeshId)>,
    pub instances: Option<Vec<(Layer, InstanceId)>>,
}

/// One chunk's upload.
#[derive(Debug, Clone, Copy, Default)]
pub struct UploadStats {
    pub ms: f64,
    pub bytes: u64,
}

/// The chunks a frame shows for the runtime's desired set.
#[derive(Debug, Default)]
pub struct Selection {
    pub keys: BTreeSet<ChunkKey>,
    /// Desired chunks with no resident LOD.
    pub missing: u32,
    /// Desired chunks shown at another resident LOD meanwhile.
    pub fallback: u32,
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

pub struct ChunkScene {
    world: World,
    layers: Layers,
    chunks: BTreeMap<ChunkKey, Resident>,
    /// Bytes the shared scenery meshes uploaded.
    shared_bytes: u64,
    /// The meadow kit's meshes and materials (#125), when grass is drawn.
    meadow: Option<MeadowLayer>,
    /// The outpost kit (#126), when it was fetched; without it, the
    /// buildings' collision massing is drawn.
    buildings: Option<BuildingLayer>,
    /// The kit tier the buildings' levels of detail follow (#146).
    building_tier: Tier,
    /// The grass field's quality (#142), when it draws the grass.
    field: Option<MeadowQuality>,
    /// The far terrain (#150), when it is drawn.
    far: Option<Far>,
    /// The Greyhaven kits' trees and bushes (#155), when fetched.
    forest: Option<ForestLayer>,
    /// The rock kits' pieces (`docs/rocks.md`), when fetched.
    rocks: Option<RockLayer>,
    /// The detail maps the ground, rocks and trunks draw with (#127).
    dressing: Dressing,
    /// The textured ground's layers (#127), when the terrain kit was fetched.
    ground: Option<GroundLayers>,
}

impl ChunkScene {
    pub fn new(renderer: &Renderer) -> Self {
        let mut world = World::new(renderer);
        let layers = Layers::new(&mut world);
        let shared_bytes = world.work().upload_bytes;
        Self {
            world,
            layers,
            chunks: BTreeMap::new(),
            shared_bytes,
            meadow: None,
            buildings: None,
            building_tier: Tier::High,
            field: None,
            far: None,
            forest: None,
            rocks: None,
            dressing: Dressing::default(),
            ground: None,
        }
    }

    /// Textures the ground with `kit`'s layers (#127). Set it before chunks
    /// are accepted: chunks accepted earlier keep their plain colours.
    pub fn set_terrain_kit(&mut self, kit: &crate::terrain_kit::TerrainKit) {
        let mut layers = kit.layers.iter().map(|layer| SurfaceLayer {
            normal: Some(self.world.add_texture(&layer.normal)),
            perceptual_roughness: layer.roughness,
            ..SurfaceLayer::new(self.world.add_texture(&layer.color), layer.tile_metres)
        });
        let layers = std::array::from_fn(|_| layers.next().expect("the kit's four layers"));
        let mut means = kit.layers.iter().map(|layer| layer.mean);
        let means = std::array::from_fn(|_| means.next().expect("the kit's four layers"));
        let ground = GroundLayers::new(layers, means);
        self.world.set_material(
            self.layers.materials[&Layer::Terrain],
            &terrain_material(self.dressing.terrain, Some(&ground)),
        );
        self.ground = Some(ground);
    }

    /// The pipeline variants the scene draws (#157), for `Renderer::warm_up`:
    /// the world's materials, water, the grass field and the dressed ground,
    /// rocks and trunks (#127), declared as the browser declares them before
    /// their maps arrive, and the forests' foliage materials (#155).
    pub fn warmup(&self) -> Warmup {
        let Dressing {
            terrain,
            rock,
            trunk,
            ..
        } = self.dressing;
        let mut warmup = Warmup::of(&self.world).materials(&[
            terrain_material(terrain, self.ground.as_ref()),
            rock_material(rock),
            trunk_material(trunk),
        ]);
        if self.forest.is_some() {
            warmup = warmup.materials(&declared_materials());
        }
        Warmup {
            water: true,
            grass: warmup.grass || self.field.is_some(),
            ..warmup
        }
    }

    /// Draws `terrain` beyond the shown chunks (#150), from the next
    /// [`Self::update_far`] on. Its own thread builds it.
    pub fn set_far_terrain(&mut self, terrain: FarTerrain) {
        if let Some(far) = self.far.take() {
            for (mesh, instance, _) in far.drawn.into_iter().flatten() {
                self.world.remove_instance(instance);
                self.world.remove_mesh(mesh);
            }
        }
        let (requests, asked) = mpsc::channel();
        let (built, results) = mpsc::channel();
        std::thread::Builder::new()
            .name("far terrain".into())
            .spawn(move || far_thread(terrain, asked, built))
            .expect("start the far terrain's thread");
        self.far = Some(Far {
            requests,
            results,
            asked: None,
            drawn_key: None,
            drawn: Vec::new(),
            stats: FarStats::default(),
        });
    }

    /// Asks for the far terrain around chunk `center` with a hole for the
    /// `shown` chunks when they changed (#150), and draws the latest build
    /// that arrived. With `wait`, waits until the drawn one is the one asked
    /// for, as a capture must. Returns whether it drew a new one.
    pub fn update_far(
        &mut self,
        center: ChunkCoord,
        shown: &BTreeSet<ChunkKey>,
        wait: bool,
    ) -> bool {
        let Some(far) = self.far.as_mut() else {
            return false;
        };
        let shown: Vec<ShownChunk> = shown
            .iter()
            .map(|key| ShownChunk {
                coord: ChunkCoord::new(key.x, key.z),
                resolution: key.resolution,
            })
            .collect();
        // Only what the mesh depends on: an inner chunk's level of detail is not (#152).
        let key = FarKey::new(center, &shown);
        if far.asked.as_ref() != Some(&key) {
            far.requests
                .send(key.clone())
                .expect("the far terrain's thread runs");
            far.asked = Some(key);
        }
        let mut latest = None;
        while let Ok(result) = far.results.try_recv() {
            latest = Some(result);
        }
        while wait
            && latest
                .as_ref()
                .map_or(far.drawn_key.as_ref(), |r| Some(&r.0))
                != far.asked.as_ref()
        {
            latest = Some(far.results.recv().expect("the far terrain's thread runs"));
        }
        let Some((built_key, built, build_ms)) = latest else {
            return false;
        };
        let started = Instant::now();
        // Where it meets a chunk, the colour that chunk drew.
        let border: HashMap<[i32; 2], Vec4> = built_key
            .shown
            .iter()
            .filter_map(|chunk| {
                self.chunks.get(&ChunkKey::new(
                    chunk.coord.x,
                    chunk.coord.z,
                    chunk.resolution,
                ))
            })
            .flat_map(|resident| resident.border.iter().copied())
            .collect();
        let before = self.world.work().upload_bytes;
        let material = self.layers.materials[&Layer::Far];
        let far = self.far.as_mut().expect("far terrain");
        far.drawn.resize(built.parts.len(), None);
        let mut uploaded = 0;
        for (part, slot) in built.parts.iter().zip(&mut far.drawn) {
            // Only the parts that changed (#152): usually a quadrant or two.
            if slot.is_some_and(|(_, _, hash)| hash == part.hash) {
                continue;
            }
            let mut mesh = MeshData {
                positions: vectors(&part.positions),
                normals: vectors(&part.normals),
                colors: part
                    .colors
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .map(|[r, g, b]| Vec4::new(*r, *g, *b, 1.0))
                    .collect(),
                indices: part.indices.clone(),
                ..MeshData::default()
            };
            for (position, color) in mesh.positions.iter().zip(&mut mesh.colors) {
                if position.x.fract() == 0.0
                    && position.z.fract() == 0.0
                    && let Some(drawn) = border.get(&[position.x as i32, position.z as i32])
                {
                    *color = *drawn;
                }
            }
            // Compact vertices on the part's grid: the chunks' own for the
            // quadrants that meet them.
            let mesh_id = self
                .world
                .add_compact_mesh(&mesh, part.compact_quantum())
                .unwrap_or_else(|_| self.world.add_mesh(&mesh));
            let instance = Instance {
                mesh: mesh_id,
                material,
                world_from_local: Mat4::IDENTITY,
                previous_world_from_local: None,
                skin: None,
                shadow: casting(Layer::Far),
                appearance: Default::default(),
            };
            let instance_id = match *slot {
                Some((old_mesh, instance_id, _)) => {
                    self.world.set_instance(instance_id, instance);
                    self.world.remove_mesh(old_mesh);
                    instance_id
                }
                None => self.world.add_instance(instance),
            };
            *slot = Some((mesh_id, instance_id, part.hash));
            uploaded += 1;
        }
        let bytes = self.world.work().upload_bytes - before;
        far.drawn_key = Some(built_key);
        let upload_ms = started.elapsed().as_secs_f64() * 1000.0;
        let stats = &mut far.stats;
        if stats.builds == 0 {
            stats.first_ms = build_ms;
        }
        stats.builds += 1;
        stats.last_ms = build_ms;
        stats.max_ms = stats.max_ms.max(build_ms);
        stats.total_ms += build_ms;
        stats.upload_max_ms = stats.upload_max_ms.max(upload_ms);
        stats.upload_total_ms += upload_ms;
        stats.parts_uploaded += uploaded;
        stats.sampled += u64::from(built.sampled);
        stats.triangles = built.triangles() as u64;
        stats.vertices = built.vertices() as u64;
        stats.bytes += bytes;
        true
    }

    /// The far terrain's builds and mesh, when it is drawn.
    pub fn far_stats(&self) -> Option<FarStats> {
        self.far.as_ref().map(|far| far.stats)
    }

    /// Draws the ground, rocks and trunks with `set`'s detail normal maps
    /// (#127). Materials change in place, so chunks drawn before take them too.
    pub fn set_surface_detail(&mut self, set: &crate::surface_detail::SurfaceDetail) {
        let mut detail = |name: &str| {
            let map = &set.maps[name];
            Some(Detail {
                texture: self.world.add_texture(&map.texture),
                tile_metres: map.tile_metres,
                strength: map.strength,
                fade: set.fade,
            })
        };
        self.dressing = Dressing {
            terrain: detail("ground-soil-litter"),
            rock: detail("stone-rough"),
            trunk: detail("bark-conifer"),
            bark_broadleaf: detail("bark-broadleaf"),
        };
        if let Some(forest) = &mut self.forest {
            forest.set_bark(&mut self.world, self.dressing.bark());
        }
        if let Some(rocks) = &mut self.rocks {
            rocks.set_detail(&mut self.world, self.dressing.rock_detail());
        }
        let materials = [
            (
                Layer::Terrain,
                terrain_material(self.dressing.terrain, self.ground.as_ref()),
            ),
            (Layer::Rock, rock_material(self.dressing.rock)),
            (Layer::Trunk, trunk_material(self.dressing.trunk)),
        ];
        for (layer, material) in materials {
            self.world
                .set_material(self.layers.materials[&layer], &material);
        }
    }

    /// Draws the trees and shrubs from the Greyhaven kits (#155), their levels
    /// switching at the kits' distances times `lod_scale`
    /// (`worldgen_forest::lod_scale` of the quality profile). Set it before
    /// chunks are accepted: chunks accepted earlier keep what they drew.
    pub fn set_forest(&mut self, kit: &ForestKit, lod_scale: f32) {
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

    /// Whether the trees and shrubs are drawn from the kits (#155).
    pub fn has_forest(&self) -> bool {
        self.forest.is_some()
    }

    /// Shows the shown chunks' plants at their levels of detail seen from
    /// `eye` (#155), cross-fading across each switch. An unchanged view edits
    /// nothing.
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

    /// The shown plants per level of detail, and how many are cross-fading
    /// between two (#155).
    pub fn forest_levels(&self) -> ([u32; 3], u32) {
        let mut levels = [0; 3];
        let mut fading = 0;
        for state in self.chunks.values().flat_map(|r| r.forest_shown.states()) {
            levels[usize::from(state.level).min(2)] += 1;
            fading += u32::from(state.step > 0);
        }
        (levels, fading)
    }

    /// Draws the rocks from asset-tooling's rock kits (`docs/rocks.md`),
    /// their levels switching at the kits' distances times `lod_scale`. Set
    /// it before chunks are accepted: chunks accepted earlier keep their
    /// stand-ins.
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

    /// The rock pieces drawn from the kits; 0 with the stand-ins alone.
    pub fn rock_pieces(&self) -> usize {
        self.rocks.as_ref().map_or(0, RockLayer::pieces)
    }

    /// Shows the shown chunks' rocks at their levels of detail seen from
    /// `eye`. An unchanged view edits nothing.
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

    /// The shown kit rocks per level of detail (finest first, the fourth
    /// counting every coarser one), and those not drawn (beyond a scatter
    /// piece's distance).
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

    /// Draws the buildings from `kit` (#126). Set it before chunks are
    /// accepted: chunks accepted earlier keep what they drew.
    pub fn set_buildings(&mut self, kit: &OutpostKit, tier: Tier) {
        self.building_tier = tier;
        match BuildingLayer::new(&mut self.world, kit) {
            Ok(layer) => self.buildings = Some(layer),
            Err(error) => eprintln!("buildings: massing only ({error})"),
        }
    }

    /// Draws the meadow from `kit` at `quality` (#125), or no grass for
    /// `None`. Replaces the kit and quality drawn before.
    pub fn set_meadow(&mut self, meadow: Option<(&Kit, MeadowQuality)>) {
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

    /// Draws the meadow's grass as render-engine's grass field at `quality`
    /// (#142), the kit keeping only its flowers, or leaves the grass to the
    /// kit for `None`. The viewport draws the field at [`Self::grass_view`].
    /// Chunks accepted from now on tint their ground under the grass; set it
    /// before the first chunk arrives.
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
    }

    /// The grass view the viewport draws the field with, when it is on.
    pub fn grass_view(&self) -> Option<GrassView> {
        self.field.map(field_view)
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

    /// Shows the shown chunks' meadow as seen from `eye`: per tile, the
    /// patches its distance keeps (#125). An unchanged view edits nothing.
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

    /// Shows the shown chunks' buildings at their levels of detail seen
    /// from `eye` (#146); returns the instance edits. An unchanged view edits
    /// nothing.
    pub fn update_buildings(&mut self, eye: Vec3) -> u32 {
        let Some(layer) = &self.buildings else {
            return 0;
        };
        let view = LodView {
            eye,
            tan_half_fov: (FOV_Y_DEGREES.to_radians() * 0.5).tan(),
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

    pub fn world(&self) -> &World {
        &self.world
    }

    /// Uploads an accepted chunk's meshes, replacing what `key` held. Nothing
    /// is drawn until [`Self::show`] shows it.
    pub fn accept(&mut self, key: ChunkKey, payload: &ChunkPayload) -> UploadStats {
        let started = Instant::now();
        self.evict(key);
        if payload.is_empty() {
            return UploadStats::default();
        }
        let before = self.world.work().upload_bytes;
        let mut meshes = Vec::new();
        let mut border = Vec::new();
        if !payload.terrain.indices.is_empty() {
            // With the grass field, the ground under the grass takes its colour
            // (#142), at every level of detail so the rings meet.
            // Under the kits' trees, their leaf litter first (#155).
            let litter = self.forest.is_some() && !payload.canopy.is_empty();
            let grass = self.field.is_some() && !payload.grass_cover.is_empty();
            let tinted = (litter || grass).then(|| {
                let mut terrain = payload.terrain.clone();
                if litter {
                    for (color, &canopy) in terrain.colors.iter_mut().zip(&payload.canopy) {
                        let [r, g, b] =
                            worldgen_forest::litter(color.truncate().to_array(), canopy);
                        *color = Vec4::new(r, g, b, color.w);
                    }
                }
                if grass {
                    tint_ground(&mut terrain.colors, &payload.grass_cover);
                }
                terrain
            });
            let terrain_data = tinted.as_ref().unwrap_or(&payload.terrain);
            if self.far.is_some() {
                border = border_colors(terrain_data);
            }
            let terrain = match &self.ground {
                // The textured ground (#127): its masks, and its colours as
                // the layers' tints. Compact vertices carry no masks.
                Some(ground) => {
                    let litter = if litter { &payload.canopy[..] } else { &[] };
                    self.world
                        .add_mesh(&ground.dress(terrain_data, litter, &payload.ground))
                }
                // Compact vertices where the chunk fits the quantum's range.
                None => self
                    .world
                    .add_compact_mesh(terrain_data, POSITION_QUANTUM)
                    .unwrap_or_else(|_| self.world.add_mesh(terrain_data)),
            };
            meshes.push((Layer::Terrain, terrain));
        }
        let overhang = if self.buildings.is_some() {
            &None
        } else {
            &payload.overhang
        };
        for (layer, mesh) in [(Layer::Overhang, overhang), (Layer::Water, &payload.water)] {
            if let Some(mesh) = mesh {
                meshes.push((layer, self.world.add_mesh(mesh)));
            }
        }
        let instance = |layer: Layer, mesh: MeshId, world_from_local: Mat4| Instance {
            mesh,
            material: self.layers.materials[&layer],
            world_from_local,
            previous_world_from_local: None,
            skin: None,
            shadow: casting(layer),
            appearance: Default::default(),
        };
        let mut instances: Vec<(Layer, Instance)> = meshes
            .iter()
            .map(|&(layer, mesh)| (layer, instance(layer, mesh, Mat4::IDENTITY)))
            .collect();
        // Trees and shrubs whose kit is fetched are the kits' plants (#155),
        // which follow the camera ([`Self::update_forest`]).
        // So are the rocks whose kit is fetched (`docs/rocks.md`,
        // [`Self::update_rocks`]); the rest stand in as their piece's primitive.
        let Scenery {
            placements,
            stand_ins,
            plants,
            rocks,
        } = scenery(payload, self.forest.as_ref(), self.rocks.as_ref());
        instances.extend(placements.into_iter().map(|(layer, transform)| {
            (
                layer,
                instance(layer, self.layers.shared[&layer], transform),
            )
        }));
        instances.extend(stand_ins.into_iter().map(|(piece, transform)| {
            (
                Layer::Rock,
                instance(Layer::Rock, self.layers.rocks[piece], transform),
            )
        }));
        // The modules follow the camera ([`Self::update_buildings`], #146); a kit
        // without socles draws a plain stone foundation, which the chunk owns.
        if let Some(buildings) = &self.buildings {
            for building in &payload.buildings {
                if let Some(foundation) = buildings.foundation(building) {
                    let mesh = self.world.add_mesh(&foundation);
                    meshes.push((Layer::Building, mesh));
                    instances.push((
                        Layer::Building,
                        Instance {
                            mesh,
                            material: buildings.stone(),
                            world_from_local: Mat4::IDENTITY,
                            previous_world_from_local: None,
                            skin: None,
                            shadow: ShadowCasting::ALL,
                            appearance: Default::default(),
                        },
                    ));
                }
            }
        }
        self.chunks.insert(
            key,
            Resident {
                meshes,
                instances,
                shown: None,
                triangles: payload.triangles(),
                skirt_triangles: u64::from(payload.skirt_triangles),
                bytes: self.world.work().upload_bytes - before,
                meadow: payload.meadow.clone(),
                meadow_shown: ShownMeadow::default(),
                grass: payload.grass.clone(),
                grass_shown: None,
                buildings: payload.buildings.clone(),
                buildings_shown: ShownBuildings::default(),
                plants,
                forest_shown: ShownForest::default(),
                rocks,
                rocks_shown: ShownRocks::default(),
                border,
            },
        );
        UploadStats {
            ms: started.elapsed().as_secs_f64() * 1000.0,
            bytes: self.world.work().upload_bytes - before,
        }
    }

    /// Removes an evicted chunk's instances and meshes.
    pub fn evict(&mut self, key: ChunkKey) {
        let Some(mut resident) = self.chunks.remove(&key) else {
            return;
        };
        resident.meadow_shown.clear(&mut self.world);
        resident.buildings_shown.clear(&mut self.world);
        resident.forest_shown.clear(&mut self.world);
        resident.rocks_shown.clear(&mut self.world);
        if let Some(tile) = resident.grass_shown {
            self.world.remove_grass_tile(tile);
        }
        for (_, instance) in resident.shown.into_iter().flatten() {
            self.world.remove_instance(instance);
        }
        for (_, mesh) in resident.meshes {
            self.world.remove_mesh(mesh);
        }
    }

    /// The resident chunk to show for `key`: `key` itself, otherwise the
    /// finest other resident LOD of the same chunk, so the ground has no holes
    /// while a new LOD generates.
    pub fn resident_for(&self, key: ChunkKey) -> Option<ChunkKey> {
        if self.chunks.contains_key(&key) {
            return Some(key);
        }
        self.chunks
            .range(ChunkKey::new(key.x, key.z, 0)..=ChunkKey::new(key.x, key.z, u32::MAX))
            .map(|(candidate, _)| *candidate)
            .max_by_key(|candidate| candidate.resolution)
    }

    /// The chunks to show for the `desired` ones.
    pub fn select<'a>(&self, desired: impl IntoIterator<Item = &'a PlannedChunk>) -> Selection {
        let mut selection = Selection::default();
        for planned in desired {
            match self.resident_for(planned.key) {
                None => selection.missing += 1,
                Some(key) => {
                    if key != planned.key {
                        selection.fallback += 1;
                    }
                    selection.keys.insert(key);
                }
            }
        }
        selection
    }

    /// Shows exactly `keys` of the resident chunks: adds the retained
    /// instances of the chunks newly shown and removes those of the chunks no
    /// longer shown. A chunk that stays shown keeps its handles.
    pub fn show(&mut self, keys: &BTreeSet<ChunkKey>) -> ShowStats {
        let mut stats = ShowStats::default();
        for (key, resident) in &mut self.chunks {
            let wanted = keys.contains(key);
            match (&resident.shown, wanted) {
                (None, true) => {
                    let handles = resident
                        .instances
                        .iter()
                        .map(|(layer, instance)| (*layer, self.world.add_instance(*instance)))
                        .collect::<Vec<_>>();
                    stats.instance_edits += handles.len() as u32;
                    stats.shown_chunks += 1;
                    resident.shown = Some(handles);
                    if let (Some(_), Some(tile)) = (self.field, &resident.grass) {
                        resident.grass_shown = Some(self.world.add_grass_tile(tile));
                    }
                }
                (Some(_), false) => {
                    for (_, handle) in resident.shown.take().into_iter().flatten() {
                        self.world.remove_instance(handle);
                        stats.instance_edits += 1;
                    }
                    stats.instance_edits += resident.meadow_shown.clear(&mut self.world);
                    stats.instance_edits += resident.buildings_shown.clear(&mut self.world);
                    stats.instance_edits += resident.forest_shown.clear(&mut self.world);
                    stats.instance_edits += resident.rocks_shown.clear(&mut self.world);
                    if let Some(tile) = resident.grass_shown.take() {
                        self.world.remove_grass_tile(tile);
                    }
                    stats.hidden_chunks += 1;
                }
                _ => {}
            }
            if wanted {
                stats.skirt_triangles += resident.skirt_triangles;
            }
        }
        stats
    }

    /// A resident chunk's handles.
    #[cfg(test)]
    pub fn handles(&self, key: ChunkKey) -> Option<ChunkHandles> {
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

    /// The resident chunks' own triangles and the bytes every mesh uploaded,
    /// the shared scenery meshes included once.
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
        let buildings: usize = self
            .chunks
            .values()
            .map(|r| r.buildings_shown.instances())
            .sum();
        if buildings > 0 {
            *counts.entry(Layer::Building).or_insert(0) += buildings as u64;
        }
        let plants: usize = self
            .chunks
            .values()
            .map(|r| r.forest_shown.instances())
            .sum();
        if plants > 0 {
            *counts.entry(Layer::Forest).or_insert(0) += plants as u64;
        }
        let rocks: usize = self
            .chunks
            .values()
            .map(|r| r.rocks_shown.instances())
            .sum();
        if rocks > 0 {
            *counts.entry(Layer::Rocks).or_insert(0) += rocks as u64;
        }
        counts
    }
}

/// The ordinary world's frame under the outdoor light (#128,
/// `worldgen_light`): its sun, sky or overcast, exposure and the fade of the
/// streaming ring's edge, within the quality profile. `time` drives the
/// water.
pub fn world_scene(
    eye: Vec3,
    forward: Vec3,
    light: &worldgen_light::SceneLight,
    time: f32,
    quality: &ResolvedQuality,
) -> Scene {
    let camera = Camera {
        eye,
        target: eye + forward,
        fov_y: FOV_Y_DEGREES.to_radians(),
        near: NEAR,
        ev100: light.ev100,
        shadow_filter: ShadowFilter::Gaussian,
        tonemapping: Tonemapping::TonyMcMapface,
    };
    worldgen_light::render::scene(light, camera, time, quality)
}

/// The valley benchmark's frame (#76): one sun without shadows, no sky or
/// fog, the [`SKY`] clear colour.
pub fn plain_scene(eye: Vec3, forward: Vec3) -> Scene {
    Scene {
        camera: Camera {
            eye,
            target: eye + forward,
            fov_y: FOV_Y_DEGREES.to_radians(),
            near: NEAR,
            ev100: 14.5,
            shadow_filter: ShadowFilter::Gaussian,
            tonemapping: Tonemapping::TonyMcMapface,
        },
        clear_color: Vec3::from_array(SKY),
        sun: Some(Sun {
            direction: Vec3::new(0.6, -0.55, -0.4).normalize(),
            color: Vec3::ONE,
            illuminance: 80_000.0,
            shadows: None,
        }),
        moon: None,
        sky: None,
        ambient: Ambient {
            color: Vec3::new(0.6, 0.7, 1.0),
            brightness: 3_000.0,
        },
        point_lights: Vec::new(),
        spot_lights: Vec::new(),
        shadow_maps: ShadowMapSizes::default(),
        environment: None,
        fog: None,
        overlay: Vec::new(),
        time: 0.0,
    }
}

#[cfg(test)]
mod tests {
    use render_engine::headless::Headless;
    use worldgen_core::{ChunkConfig, ChunkCoord, WorldConfig, generate_chunk};

    use super::*;

    fn payload(coord: ChunkCoord, resolution: u32) -> ChunkPayload {
        let world = WorldConfig::from_seed_text("green hills");
        let config = ChunkConfig::new(64.0, resolution).unwrap();
        ChunkPayload::from_chunk(generate_chunk(world, coord, config).unwrap())
    }

    /// A device for the tests that need one: any wgpu adapter, lavapipe in CI.
    /// Without one they say so and pass.
    fn headless() -> Option<Headless> {
        Headless::new()
            .inspect_err(|error| eprintln!("skipped: no wgpu adapter ({error:?})"))
            .ok()
    }

    #[test]
    fn handles_follow_the_chunk_lifecycle() {
        let Some(headless) = headless() else { return };
        let mut scene = ChunkScene::new(headless.renderer());
        let (a, b) = (ChunkKey::new(0, 0, 16), ChunkKey::new(1, 0, 16));
        scene.accept(a, &payload(ChunkCoord::new(0, 0), 16));
        scene.accept(b, &payload(ChunkCoord::new(1, 0), 16));
        assert_eq!(scene.resident_chunks(), 2);
        // Accepted, not shown: meshes only.
        assert_eq!(scene.handles(a).unwrap().instances, None);

        let shown = BTreeSet::from([a, b]);
        let first = scene.show(&shown);
        assert_eq!(first.shown_chunks, 2);
        let handles = scene.handles(a).unwrap();
        assert!(handles.instances.as_ref().is_some_and(|i| !i.is_empty()));
        // An unchanged frame changes no handle.
        let again = scene.show(&shown);
        assert_eq!(again.instance_edits, 0);
        assert_eq!(scene.handles(a).unwrap(), handles);

        // Hiding keeps the meshes; eviction removes everything.
        let meshes_b = scene.handles(b).unwrap().meshes;
        scene.show(&BTreeSet::from([a]));
        assert_eq!(scene.handles(b).unwrap().instances, None);
        assert_eq!(scene.handles(b).unwrap().meshes, meshes_b);
        scene.evict(a);
        assert_eq!(scene.handles(a), None);
        assert_eq!(scene.shown_chunks(), 0);
    }

    #[test]
    fn grass_tiles_follow_the_shown_chunks_with_the_field_on() {
        let Some(headless) = headless() else { return };
        let mut scene = ChunkScene::new(headless.renderer());
        let (a, b) = (ChunkKey::new(0, 0, 16), ChunkKey::new(1, 0, 16));
        let (pa, pb) = (
            payload(ChunkCoord::new(0, 0), 16),
            payload(ChunkCoord::new(1, 0), 16),
        );
        assert!(pa.grass.is_some() && pb.grass.is_some());
        scene.accept(a, &pa);
        scene.accept(b, &pb);
        scene.show(&BTreeSet::from([a, b]));
        // The kit draws the grass: no tiles, no view.
        assert_eq!((scene.grass_tiles(), scene.grass_view()), (0, None));
        let bare = scene.world().grass_memory();
        scene.set_grass_field(Some(MeadowQuality::High));
        assert_eq!(scene.grass_tiles(), 2);
        assert_eq!(scene.grass_view(), Some(field_view(MeadowQuality::High)));
        assert!(scene.world().grass_memory() > bare);
        // Hidden chunks give their tiles back, shown ones take them again.
        scene.show(&BTreeSet::from([a]));
        assert_eq!(scene.grass_tiles(), 1);
        scene.show(&BTreeSet::from([a, b]));
        assert_eq!(scene.grass_tiles(), 2);
        scene.evict(a);
        assert_eq!(scene.grass_tiles(), 1);
        scene.set_grass_field(None);
        assert_eq!((scene.grass_tiles(), scene.grass_view()), (0, None));
    }

    #[test]
    fn a_finer_lod_replaces_its_fallback() {
        let Some(headless) = headless() else { return };
        let mut scene = ChunkScene::new(headless.renderer());
        let coarse = ChunkKey::new(2, 1, 8);
        let fine = ChunkKey::new(2, 1, 32);
        scene.accept(coarse, &payload(ChunkCoord::new(2, 1), 8));
        let planned = PlannedChunk {
            key: fine,
            coord: ChunkCoord::new(2, 1),
            config: ChunkConfig::new(64.0, 32).unwrap(),
            lod: 0,
            collision: true,
            distance: 0,
            priority: 0.0,
            fallback: Some(coarse),
        };
        let selection = scene.select([&planned]);
        assert_eq!((selection.missing, selection.fallback), (0, 1));
        scene.show(&selection.keys);
        assert!(scene.handles(coarse).unwrap().instances.is_some());

        scene.accept(fine, &payload(ChunkCoord::new(2, 1), 32));
        let selection = scene.select([&planned]);
        assert_eq!(selection.keys, BTreeSet::from([fine]));
        scene.show(&selection.keys);
        assert!(scene.handles(coarse).unwrap().instances.is_none());
        assert!(scene.handles(fine).unwrap().instances.is_some());
        assert_eq!(scene.shown_chunks(), 1);
    }

    /// Without the kits every rock stands in as its piece's primitive; with
    /// them the kit pieces follow the camera, and go when the chunk is hidden.
    #[test]
    fn rocks_are_kit_pieces_where_fetched_else_stand_ins() {
        use worldgen_rocks::render::{KitPart, KitPiece, RockMaterial};
        let Some(headless) = headless() else { return };
        let key = ChunkKey::new(0, 0, 16);
        let chunk = payload(ChunkCoord::new(0, 0), 16);
        let count = worldgen_rocks::rocks(&chunk.rocks).len() as u64;
        assert!(count > 0);

        let mut bare = ChunkScene::new(headless.renderer());
        bare.accept(key, &chunk);
        bare.show(&BTreeSet::from([key]));
        assert_eq!(bare.update_rocks(Vec3::ZERO), RockWork::default());
        assert_eq!(bare.shown_instances().get(&Layer::Rock), Some(&count));
        assert_eq!(bare.shown_instances().get(&Layer::Rocks), None);

        // A kit of two levels per piece.
        let level = |sectors| KitPart {
            mesh: MeshData::shape(render_engine::mesh::Shape::Sphere {
                radius: 1.0,
                sectors,
                stacks: 4,
            }),
            material: 0,
        };
        let kit = RockKit {
            pieces: (0..worldgen_rocks::PIECES.len())
                .map(|piece| {
                    let piece_kit = KitPiece {
                        levels: vec![vec![level(8)], vec![level(4)]],
                        switch: vec![60.0],
                        max_distance: None,
                    };
                    (piece, piece_kit)
                })
                .collect(),
            materials: vec![RockMaterial {
                kit: worldgen_rocks::KitName::Limestone,
                base_color: Vec4::ONE,
                base_color_texture: None,
                metallic_roughness_texture: None,
                normal_texture: None,
                object_space: false,
                metallic: 0.0,
                roughness: 1.0,
                double_sided: false,
            }],
            textures: Vec::new(),
        };
        let mut scene = ChunkScene::new(headless.renderer());
        scene.set_rocks(&kit, 1.0);
        assert_eq!(scene.rock_pieces(), worldgen_rocks::PIECES.len());
        scene.accept(key, &chunk);
        scene.show(&BTreeSet::from([key]));
        let work = scene.update_rocks(Vec3::ZERO);
        assert_eq!(work.changed as u64, count);
        assert_eq!(scene.shown_instances().get(&Layer::Rocks), Some(&count));
        assert_eq!(scene.shown_instances().get(&Layer::Rock), None);
        assert_eq!(
            scene.update_rocks(Vec3::ZERO),
            RockWork::default(),
            "an unchanged view edits nothing"
        );
        // Far off, every rock takes its coarser level.
        scene.update_rocks(Vec3::new(5000.0, 0.0, 0.0));
        let (levels, hidden) = scene.rock_levels();
        assert_eq!((levels, hidden), ([0, count as u32, 0, 0], 0));
        let hidden = scene.show(&BTreeSet::new());
        assert!(hidden.instance_edits as u64 >= count);
        assert_eq!(scene.shown_instances().get(&Layer::Rocks), None);
        scene.evict(key);
    }

    #[test]
    fn every_layer_has_its_own_material() {
        let Some(headless) = headless() else { return };
        let scene = ChunkScene::new(headless.renderer());
        let materials: BTreeSet<_> = scene.layers.materials.values().collect();
        assert_eq!(materials.len(), Layer::ALL.len());
    }
    #[test]
    fn residency_follows_the_runtime_over_a_traversal() {
        use std::time::Duration;

        use crate::{
            scheduler::PoolPolicy,
            streaming::{ChunkSource, ChunkStreamer, StreamEvent},
        };
        use worldgen_runtime::{CACHE_LIMIT, CHUNK_SIZE, StreamingProfile};

        let Some(headless) = headless() else { return };
        let mut scene = ChunkScene::new(headless.renderer());
        let mut streamer = ChunkStreamer::new(
            ChunkSource::World(WorldConfig::from_seed_text("green hills")),
            StreamingProfile::WORLD,
            2,
            PoolPolicy::CURRENT,
        );
        for step in 0..10 {
            streamer.update_view(step as f32 * CHUNK_SIZE, 0.0);
            loop {
                for event in streamer.poll() {
                    match event {
                        StreamEvent::Loaded { key, payload, .. } => {
                            scene.accept(key, &payload);
                        }
                        StreamEvent::Evicted(key) => scene.evict(key),
                    }
                }
                if streamer.diagnostics().in_flight_chunks == 0 {
                    break;
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            let selection = scene.select(streamer.desired());
            scene.show(&selection.keys);
            // Resident exactly as the runtime caches, every desired chunk shown.
            assert_eq!(
                scene.resident_chunks(),
                streamer.diagnostics().cached_chunks
            );
            assert!(scene.resident_chunks() <= CACHE_LIMIT);
            assert_eq!(selection.missing, 0);
            assert_eq!(scene.shown_chunks(), streamer.desired().len());
        }
    }
}
