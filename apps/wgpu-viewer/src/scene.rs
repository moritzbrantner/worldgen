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
//! keeps per tile ([`ChunkScene::update_meadow`], `worldgen_meadow::render`).
//!
//! The frame's lighting is also the viewer's: the sun from a day clock, the
//! haze sky the ring's edge fogs into and the quality profile
//! ([`world_scene`]); the valley benchmark keeps a plain sky colour so its
//! image comparisons can find holes ([`plain_scene`]).

use std::{
    collections::{BTreeMap, BTreeSet},
    time::Instant,
};

use glam::{EulerRot, Mat4, Quat, Vec2, Vec3, Vec4};
use render_engine::{
    material::{FlowSpace, StandardMaterial, WaterMaterial, WaterReflections},
    quality::{QualityProfile, ResolvedQuality},
    renderer::{Renderer, Viewport},
    scene::{
        Ambient, Camera, DayCycle, Fog, FogFalloff, Scene, ShadowFilter, ShadowMapSizes, Sun,
        SunShadows, Tonemapping,
    },
    world::{Instance, InstanceId, MaterialId, MeshId, ShadowCasting, World},
};
use worldgen_core::WorldInstance;
use worldgen_meadow::{
    MeadowChunk, Quality as MeadowQuality,
    render::{Kit, MeadowLayer, MeadowWork, ShownMeadow},
};
use worldgen_runtime::{ChunkKey, PlannedChunk};

use crate::{
    mesh::{ChunkPayload, POSITION_QUANTUM, WATER_FALLBACK_DEPTH},
    outpost_kit::OutpostKit,
    props,
};
use render_engine::mesh::MeshData;
use worldgen_core::BuildingPlacement;

/// The valley benchmark's clear colour (linear), which its hole detection
/// takes for "no terrain".
pub const SKY: [f32; 3] = [0.42, 0.62, 0.86];
/// The day clock's default hour: mid-morning, the sun high in the south-east.
pub const DEFAULT_HOUR: f32 = 10.5;
pub const FOV_Y_DEGREES: f32 = 60.0;
pub const NEAR: f32 = 0.5;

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
}

impl Layer {
    #[cfg(test)]
    /// The layers with one material each.
    pub const ALL: [Self; 7] = [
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
}

/// The outpost kit in the world (#126): every module's primitives as meshes
/// and materials, and the compositions that place them.
struct BuildingLayer {
    modules: BTreeMap<(String, String), Vec<(MeshId, MaterialId)>>,
    compositions: BTreeMap<&'static str, Vec<crate::outpost_kit::Item>>,
    stone: MaterialId,
}

impl BuildingLayer {
    fn new(world: &mut World, kit: &OutpostKit) -> Self {
        let textures: Vec<_> = kit.textures.iter().map(|t| world.add_texture(t)).collect();
        let materials: Vec<MaterialId> = kit
            .materials
            .iter()
            .map(|m| {
                world.add_material(&StandardMaterial {
                    base_color: m.base_color,
                    base_color_texture: m.base_color_texture.map(|i| textures[i]),
                    normal_map_texture: m.normal_texture.map(|i| textures[i]),
                    metallic_roughness_texture: m.metallic_roughness_texture.map(|i| textures[i]),
                    metallic: m.metallic,
                    perceptual_roughness: m.roughness,
                    ..StandardMaterial::default()
                })
            })
            .collect();
        let modules = kit
            .modules
            .iter()
            .map(|(key, primitives)| {
                let meshes = primitives
                    .iter()
                    .map(|p| (world.add_mesh(&p.mesh), materials[p.material]))
                    .collect();
                (key.clone(), meshes)
            })
            .collect();
        Self {
            modules,
            compositions: kit.compositions.clone(),
            stone: materials[kit.stone],
        }
    }

    /// A building's module instances, and its foundation's mesh where the
    /// ground falls away under it.
    fn instances(&self, building: &BuildingPlacement) -> (Vec<Instance>, Option<MeshData>) {
        let mut instances = Vec::new();
        for (key, transform) in crate::outpost_kit::placed(&self.compositions, building, |key| {
            self.modules.contains_key(key)
        }) {
            for &(mesh, material) in &self.modules[&key] {
                instances.push(Instance {
                    mesh,
                    material,
                    world_from_local: transform,
                    skin: None,
                    shadow: ShadowCasting::ALL,
                });
            }
        }
        let foundation = (building.foundation > 0.02).then(|| props::foundation(building));
        (instances, foundation)
    }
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
    let reflections = (quality.profile != QualityProfile::Low).then(WaterReflections::default);
    viewport.set_water_reflections(renderer, reflections);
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
            (Layer::Terrain, world.add_material(&lit(Vec4::ONE, 0.92))),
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
            (Layer::Trunk, world.add_material(&lit(srgb(0x5a3b22), 1.0))),
            (Layer::Crown, world.add_material(&lit(srgb(0x245b2c), 0.94))),
            (Layer::Shrub, world.add_material(&lit(srgb(0x3e6f2e), 1.0))),
            (Layer::Rock, world.add_material(&lit(srgb(0x77756f), 0.98))),
        ]);
        let shared = BTreeMap::from([
            (
                Layer::Trunk,
                world.add_mesh(&props::cylinder(0.28, 0.18, 2.1, 7)),
            ),
            (Layer::Crown, world.add_mesh(&props::cone(1.05, 2.9, 8))),
            (Layer::Shrub, world.add_mesh(&props::sphere(1.0))),
            (Layer::Rock, world.add_mesh(&props::rock(0.72))),
        ]);
        Self { materials, shared }
    }
}

/// The scenery's placements, as the browser places them.
fn scenery(payload: &ChunkPayload) -> Vec<(Layer, Mat4)> {
    let upright = |instance: &WorldInstance, lift: f32| {
        let [x, y, z] = instance.position;
        Mat4::from_scale_rotation_translation(
            Vec3::splat(instance.scale),
            Quat::from_rotation_y(instance.rotation),
            Vec3::new(x, y + lift * instance.scale, z),
        )
    };
    let mut placements = Vec::new();
    for tree in &payload.trees {
        placements.push((Layer::Trunk, upright(tree, 1.05)));
        placements.push((Layer::Crown, upright(tree, 2.5)));
    }
    for shrub in &payload.shrubs {
        placements.push((Layer::Shrub, upright(shrub, 0.0)));
    }
    for rock in &payload.rocks {
        let turn = rock.rotation;
        placements.push((
            Layer::Rock,
            Mat4::from_scale_rotation_translation(
                Vec3::new(1.2, 0.68, 1.0) * rock.scale,
                Quat::from_euler(EulerRot::XYZ, turn * 0.17, turn, turn * 0.31),
                Vec3::from_array(rock.position),
            ),
        ));
    }
    placements
}

/// Which shadow views a layer casts into: scenery small enough to vanish in
/// the far cascades stays out of them.
fn casting(layer: Layer) -> ShadowCasting {
    match layer {
        Layer::Water => ShadowCasting::NONE,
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
        }
    }

    /// Draws the buildings from `kit` (#126). Set it before chunks are
    /// accepted: chunks accepted earlier keep what they drew.
    pub fn set_buildings(&mut self, kit: &OutpostKit) {
        self.buildings = Some(BuildingLayer::new(&mut self.world, kit));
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
        self.meadow = meadow.map(|(kit, quality)| MeadowLayer::new(&mut self.world, kit, quality));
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
        if !payload.terrain.indices.is_empty() {
            // Compact vertices where the chunk fits the quantum's range.
            let terrain = self
                .world
                .add_compact_mesh(&payload.terrain, POSITION_QUANTUM)
                .unwrap_or_else(|_| self.world.add_mesh(&payload.terrain));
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
            skin: None,
            shadow: casting(layer),
        };
        let mut instances: Vec<(Layer, Instance)> = meshes
            .iter()
            .map(|&(layer, mesh)| (layer, instance(layer, mesh, Mat4::IDENTITY)))
            .collect();
        instances.extend(scenery(payload).into_iter().map(|(layer, transform)| {
            (
                layer,
                instance(layer, self.layers.shared[&layer], transform),
            )
        }));
        if let Some(buildings) = &self.buildings {
            for building in &payload.buildings {
                let (parts, foundation) = buildings.instances(building);
                instances.extend(parts.into_iter().map(|part| (Layer::Building, part)));
                if let Some(foundation) = foundation {
                    let mesh = self.world.add_mesh(&foundation);
                    meshes.push((Layer::Building, mesh));
                    instances.push((
                        Layer::Building,
                        Instance {
                            mesh,
                            material: buildings.stone,
                            world_from_local: Mat4::IDENTITY,
                            skin: None,
                            shadow: ShadowCasting::ALL,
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
                }
                (Some(_), false) => {
                    for (_, handle) in resident.shown.take().into_iter().flatten() {
                        self.world.remove_instance(handle);
                        stats.instance_edits += 1;
                    }
                    stats.instance_edits += resident.meadow_shown.clear(&mut self.world);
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
        counts
    }
}

/// The ordinary world's frame: the day clock's sun with shadows, a haze sky
/// that the fog over the streaming ring's edge at `far` fades into, and the
/// quality profile. `time` drives the water.
///
/// The ring is 7 chunks of 64 m across, so a physically based atmosphere
/// would show its planet's ground below the horizon beyond it; the viewer
/// owns the sky and keeps the fogged clear colour the ring fades into.
pub fn world_scene(
    eye: Vec3,
    forward: Vec3,
    far: f32,
    hour: f32,
    time: f32,
    quality: &ResolvedQuality,
) -> Scene {
    let to_sun = DayCycle::default().to_sun(hour);
    let mut scene = Scene {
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
        // Daylight: the sun is up between 06:00 and 18:00.
        sun: (to_sun.y > 0.0).then(|| Sun {
            direction: -to_sun,
            color: Vec3::ONE,
            illuminance: 80_000.0 * to_sun.y.min(0.5).sqrt() / 0.5f32.sqrt(),
            shadows: Some(SunShadows {
                max_distance: far.min(200.0),
                ..SunShadows::DEFAULT
            }),
        }),
        moon: None,
        sky: None,
        point_lights: Vec::new(),
        spot_lights: Vec::new(),
        shadow_maps: ShadowMapSizes::default(),
        ambient: Ambient {
            color: Vec3::new(0.6, 0.7, 1.0),
            brightness: 3_000.0,
        },
        environment: None,
        fog: Some(Fog {
            color: Vec3::from_array(SKY).extend(1.0),
            falloff: FogFalloff::Linear {
                start: far * 0.55,
                end: far,
            },
            ..Fog::default()
        }),
        overlay: Vec::new(),
        time,
    };
    quality.apply(&mut scene);
    scene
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
