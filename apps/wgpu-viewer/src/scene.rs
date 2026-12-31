//! The viewer's scene in one render-engine `World` (#123).
//!
//! render-engine owns the GPU resources and the drawing; this module owns the
//! scene's composition. Each streamed chunk's terrain and water meshes are
//! uploaded when the runtime accepts the chunk and removed when it evicts it
//! ([`ChunkScene::accept`], [`ChunkScene::evict`]): those mesh handles live
//! exactly as long as the chunk is resident. A resident chunk is drawn through
//! retained instances, which exist while it is the LOD shown for a desired
//! chunk ([`ChunkScene::show`]): its own meshes and its kits' plants, rocks
//! and buildings. Every
//! layer has its own material, so later material work (#124–#129) changes a
//! layer without touching the chunk lifecycle. A shown chunk's meadow
//! patches (#125) are retained instances too, which the camera's distance
//! keeps per tile ([`ChunkScene::update_meadow`], `worldgen_scene::meadow`),
//! or, with the grass field (#142), a grass tile of render-engine's procedural
//! grass while shown ([`ChunkScene::set_grass_field`]), the kit keeping its
//! flowers.
//! With the Greyhaven tree, pine and nature kits (#155), the trees and shrubs
//! are the kits' plants (`worldgen_forest`): each chunk's plants are retained
//! instances at the levels of detail the camera's distance keeps, cross-faded
//! ([`ChunkScene::update_forest`]). The kits are required (#194): nothing
//! stands in for one that is not fetched (`crate::kits`).
//!
//! The frame's lighting is the outdoor light's (#128, `worldgen_light`): a
//! preset at the viewer's day clock, within the quality profile
//! ([`world_scene`]); the valley benchmark keeps a plain sky colour so its
//! image comparisons can find holes ([`plain_scene`]).

use std::{
    collections::{BTreeSet, HashMap},
    ops::{Deref, DerefMut},
    sync::mpsc,
    time::Instant,
};

use glam::{Vec3, Vec4};
use render_engine::{
    mesh::MeshData,
    quality::ResolvedQuality,
    renderer::Renderer,
    scene::{Ambient, Camera, Scene, ShadowFilter, ShadowMapSizes, Sun, Tonemapping},
};
use worldgen_core::{ChunkCoord, FarKey, FarTerrain, FarTerrainMesh, ShownChunk};
use worldgen_runtime::{ChunkKey, PlannedChunk};
pub use worldgen_scene::layers::{Layer, apply_water_reflections};

use crate::mesh::{ChunkPayload, vectors};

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

/// The far terrain (#150): one mesh, rebuilt on its own thread when the shown
/// chunks change, and uploaded when it arrives.
struct Far {
    requests: mpsc::Sender<FarKey>,
    results: mpsc::Receiver<(FarKey, FarTerrainMesh, f64)>,
    /// The last key asked for and the one drawn.
    asked: Option<FarKey>,
    drawn_key: Option<FarKey>,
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
    /// Desired positions without a displayed near chunk, including deferred swaps.
    pub absent: Vec<ChunkCoord>,
    /// Desired chunks shown at another resident LOD meanwhile.
    pub fallback: u32,
}

impl Selection {
    fn at(&self, coord: ChunkCoord) -> Option<ChunkKey> {
        let ChunkCoord { x, z } = coord;
        self.keys
            .range(ChunkKey::new(x, z, 0)..=ChunkKey::new(x, z, u32::MAX))
            .next()
            .copied()
    }
}

/// The viewer's chunks: `worldgen-scene`'s lifecycle and layers
/// ([`worldgen_scene::chunks::ChunkScene`], which it derefs to), keyed by the
/// runtime's chunk keys, with the far terrain built on its own thread.
pub struct ChunkScene {
    scene: worldgen_scene::chunks::ChunkScene<ChunkKey>,
    /// The far terrain (#150), when it is drawn.
    far: Option<Far>,
}

impl Deref for ChunkScene {
    type Target = worldgen_scene::chunks::ChunkScene<ChunkKey>;

    fn deref(&self) -> &Self::Target {
        &self.scene
    }
}

impl DerefMut for ChunkScene {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.scene
    }
}

impl ChunkScene {
    pub fn new(renderer: &Renderer) -> Self {
        Self {
            scene: worldgen_scene::chunks::ChunkScene::new(renderer),
            far: None,
        }
    }

    /// Draws `terrain` beyond the shown chunks (#150), from the next
    /// [`Self::update_far`] on. Its own thread builds it.
    pub fn set_far_terrain(&mut self, terrain: FarTerrain) {
        self.scene.clear_far();
        self.scene.keep_borders = true;
        let (requests, asked) = mpsc::channel();
        let (built, results) = mpsc::channel();
        std::thread::Builder::new()
            .name("far terrain".into())
            // Each part over its normal map (#158).
            .spawn(move || far_thread(terrain.with_normal_maps(), asked, built))
            .expect("start the far terrain's thread");
        self.far = Some(Far {
            requests,
            results,
            asked: None,
            drawn_key: None,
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
            .flat_map(|chunk| {
                self.scene
                    .border(ChunkKey::new(
                        chunk.coord.x,
                        chunk.coord.z,
                        chunk.resolution,
                    ))
                    .iter()
                    .copied()
            })
            .collect();
        let mut bytes = 0;
        let mut uploaded = 0;
        for (index, part) in built.parts.iter().enumerate() {
            // Only the parts that changed (#152): usually a quadrant or two.
            if self.scene.far_part_hash(index) == Some(part.hash) {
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
            bytes += self.scene.set_far_part(
                index,
                Some(&mesh),
                part.compact_quantum(),
                part.hash,
                part.normal_map.as_deref(),
            );
            uploaded += 1;
        }
        let far = self.far.as_mut().expect("far terrain");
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

    /// Shows the shown chunks' buildings at their levels of detail seen
    /// from `eye` (#146); returns the instance edits. An unchanged view edits
    /// nothing.
    pub fn update_buildings(&mut self, eye: Vec3) -> u32 {
        self.scene.update_buildings(eye, FOV_Y_DEGREES.to_radians())
    }

    /// Uploads an accepted chunk's meshes, replacing what `key` held. Nothing
    /// is drawn until [`Self::show`] shows it.
    pub fn accept(&mut self, key: ChunkKey, payload: &ChunkPayload) -> UploadStats {
        let started = Instant::now();
        let upload = self.scene.accept(key, payload);
        UploadStats {
            ms: started.elapsed().as_secs_f64() * 1000.0,
            bytes: upload.bytes,
        }
    }

    /// The resident chunk to show for `key`: `key` itself, otherwise the
    /// finest other resident LOD of the same chunk, so the ground has no holes
    /// while a new LOD generates.
    pub fn resident_for(&self, key: ChunkKey) -> Option<ChunkKey> {
        if self.scene.contains(key) {
            return Some(key);
        }
        self.scene
            .resident_in(ChunkKey::new(key.x, key.z, 0)..=ChunkKey::new(key.x, key.z, u32::MAX))
            .max_by_key(|candidate| candidate.resolution)
    }

    /// Commit the near footprint and its far cutouts together. Only captures
    /// wait. During a flight the camera keeps moving over the previous mesh.
    pub fn present<'a>(
        &mut self,
        center: ChunkCoord,
        desired: impl IntoIterator<Item = &'a PlannedChunk> + Clone,
        wait: bool,
    ) -> (Selection, worldgen_scene::chunks::ShowStats) {
        let mut selection = self.select(desired.clone());
        self.update_far(center, &selection.keys, wait);
        if self.far.as_ref().is_some_and(|f| f.asked != f.drawn_key) {
            self.align_to_drawn(&mut selection, desired);
        }
        let shown = self.show(&selection.keys);
        (selection, shown)
    }

    fn align_to_drawn<'a>(
        &self,
        selection: &mut Selection,
        desired: impl IntoIterator<Item = &'a PlannedChunk>,
    ) {
        let Some(key) = self.far.as_ref().and_then(|f| f.drawn_key.as_ref()) else {
            return;
        };
        let mut matched = BTreeSet::new();
        for cutout in &key.shown {
            let ChunkCoord { x, z } = cutout.coord;
            // Border resolutions control stitching. Interior cutouts can take
            // the current LOD even if the boundary is still being rebuilt.
            let border = ChunkKey::new(x, z, cutout.resolution);
            let resident = if cutout.resolution == 0 {
                selection
                    .at(cutout.coord)
                    .or_else(|| self.resident_for(border))
            } else {
                self.resident_for(border)
            };
            if let Some(k) = resident {
                matched.insert(k);
            }
        }
        selection.keys = matched;
        selection.fallback = 0;
        selection.absent.clear();
        for planned in desired {
            match selection.at(planned.coord) {
                None => selection.absent.push(planned.coord),
                Some(k) => selection.fallback += u32::from(k != planned.key),
            }
        }
    }

    /// Count unfilled footprints, including holes left behind by a moving ring.
    /// Only the uploaded far mesh counts. Its requested replacement may still be
    /// on the worker. FarKey keeps every cutout even for interior LOD changes.
    pub fn uncovered(&self, selection: &Selection) -> u32 {
        let Some(key) = self.far.as_ref().and_then(|f| f.drawn_key.as_ref()) else {
            return selection.missing;
        };
        let holes = key
            .shown
            .iter()
            .filter(|chunk| selection.at(chunk.coord).is_none())
            .count();
        let beyond = selection
            .absent
            .iter()
            .filter(|c| {
                let distance = c.x.abs_diff(key.center.x).max(c.z.abs_diff(key.center.z));
                (distance as f32 + 0.5) * worldgen_runtime::CHUNK_SIZE
                    > worldgen_runtime::WORLD_HORIZON
            })
            .count();
        (holes + beyond) as u32
    }

    /// The chunks to show for the `desired` ones.
    pub fn select<'a>(&self, desired: impl IntoIterator<Item = &'a PlannedChunk>) -> Selection {
        let mut selection = Selection::default();
        for planned in desired {
            match self.resident_for(planned.key) {
                None => {
                    selection.missing += 1;
                    selection.absent.push(planned.coord)
                }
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
        up: Vec3::Y,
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
            up: Vec3::Y,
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
    use worldgen_meadow::Quality as MeadowQuality;
    use worldgen_scene::meadow::field_view;

    use super::*;

    fn payload(coord: ChunkCoord, resolution: u32) -> ChunkPayload {
        let world = WorldConfig::from_seed_text("green hills");
        let config = ChunkConfig::new(64.0, resolution).unwrap();
        crate::mesh::from_chunk(
            generate_chunk(world, coord, config).unwrap(),
            Some(&crate::mesh::test_fit()),
        )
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

    /// Without the kits no rock is drawn (#194); with them the kit pieces
    /// follow the camera, and go when the chunk is hidden.
    #[test]
    fn rocks_are_kit_pieces_and_nothing_without_them() {
        use worldgen_scene::rocks::{KitPart, KitPiece, RockKit, RockMaterial, RockWork};
        let Some(headless) = headless() else { return };
        let key = ChunkKey::new(0, 0, 16);
        let chunk = payload(ChunkCoord::new(0, 0), 16);
        let count = chunk.rocks.len() as u64;
        assert!(count > 0);

        let mut bare = ChunkScene::new(headless.renderer());
        bare.accept(key, &chunk);
        bare.show(&BTreeSet::from([key]));
        assert_eq!(bare.update_rocks(Vec3::ZERO), RockWork::default());
        assert_eq!(bare.shown_instances().get(&Layer::Rocks), None);
        // Its terrain and water alone.
        assert!(
            bare.shown_instances()
                .keys()
                .all(|layer| matches!(layer, Layer::Terrain | Layer::Water))
        );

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
                name: "limestone".into(),
                material: render_engine::material::StandardMaterial {
                    metallic: 0.0,
                    ..Default::default()
                },
                base_color_texture: None,
                metallic_roughness_texture: None,
                normal_texture: None,
                occlusion_texture: None,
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
            ChunkSource::World(
                worldgen_core::TerrainSurface::new(WorldConfig::from_seed_text("green hills")),
                Some(Box::leak(Box::new(crate::mesh::test_fit()))),
            ),
            StreamingProfile::WORLD,
            2,
            PoolPolicy::CURRENT,
        );
        for step in 0..10 {
            streamer.update_view(step as f32 * CHUNK_SIZE, 0.0);
            if step > 0 {
                // Before polling even one new result, the previous warm ring
                // already covers this step. No extra active instances.
                assert_eq!(scene.select(streamer.desired()).missing, 0);
            }
            loop {
                for event in streamer.poll() {
                    match event {
                        StreamEvent::Loaded { key, payload, .. } => {
                            scene.accept(key, &payload);
                        }
                        StreamEvent::Evicted(key) => {
                            scene.evict(key);
                        }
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

    #[test]
    fn handover_keeps_ground_under_the_uploaded_cutout() {
        let Some(headless) = headless() else { return };
        let mut scene = ChunkScene::new(headless.renderer());
        scene.set_far_terrain(FarTerrain::new(
            worldgen_core::TerrainSurface::new(WorldConfig::from_seed_text("green hills")),
            worldgen_runtime::FAR_RING,
            worldgen_runtime::CHUNK_SIZE,
        ));
        // This camera looks straight through the cutout. Read back the
        // centre pixel independently of selection accounting.
        let camera = plain_scene(Vec3::new(0.0, 150.0, 1.0), Vec3::new(0.0, -1.0, -0.01));
        let sample = |chunks: &ChunkScene| {
            let mut viewport = render_engine::renderer::Viewport::new(headless.renderer(), 96, 96);
            let image = headless
                .render(&mut viewport, chunks.world(), &camera, &[])
                .unwrap();
            let offset = 4 * (48 * 96 + 48);
            image.rgba[offset..offset + 3].to_vec()
        };
        let empty = sample(&scene);
        let plan = |x| PlannedChunk {
            key: ChunkKey::new(x, 0, 32),
            coord: ChunkCoord::new(x, 0),
            config: ChunkConfig::new(64.0, 32).unwrap(),
            lod: 0,
            collision: false,
            distance: 0,
            priority: 0.0,
            fallback: None,
        };
        let old = plan(0);
        let incoming = plan(1);
        let coarse = ChunkKey::new(0, 0, 8);
        for key in [coarse, old.key, incoming.key] {
            scene.accept(key, &payload(ChunkCoord::new(key.x, key.z), key.resolution));
        }
        let current = scene.select([&old]);
        scene.update_far(old.coord, &current.keys, true);
        scene.show(&current.keys);
        assert_eq!(scene.uncovered(&current), 0);

        let original = sample(&scene);
        assert_ne!(original, empty);

        // A ready replacement on the worker cannot cover a cutout yet.
        let mut next = scene.select([&incoming]);
        assert_eq!(scene.uncovered(&next), 1);
        scene.align_to_drawn(&mut next, [&incoming]);
        scene.show(&next.keys);
        assert_eq!(scene.uncovered(&next), 0);
        assert_eq!(next.keys, BTreeSet::from([old.key]));
        assert_eq!(sample(&scene), original);

        // Withhold the central chunk, then its fallback too. Keep the actual
        // far mesh unchanged so the second removal exposes its hole.
        scene.evict(old.key);
        let fallback = scene.select([&old]);
        scene.show(&fallback.keys);
        assert_eq!((fallback.fallback, scene.uncovered(&fallback)), (1, 0));
        assert_ne!(sample(&scene), empty);
        scene.evict(coarse);
        let gap = scene.select([&old]);
        scene.show(&gap.keys);
        assert_eq!(scene.uncovered(&gap), 1);
        assert_eq!(sample(&scene), empty);
        let next = scene.select([&incoming]);
        scene.update_far(incoming.coord, &next.keys, true);
        scene.show(&next.keys);
        assert_eq!(scene.uncovered(&next), 0);
        assert_ne!(sample(&scene), empty);
    }

    /// Who falls into water throws it up: on a device the drops and the froth are simulated by the
    /// step each frame records, and gone once they have fallen back and faded.
    #[test]
    fn a_fall_into_water_makes_particles_that_go_again() {
        use worldgen_scene::figure::Walker;
        let Some(headless) = headless() else { return };
        let renderer = headless.renderer();
        let mut scene = worldgen_scene::chunks::ChunkScene::new(renderer);
        let lake = MeshData {
            positions: [(-9.0, -9.0), (9.0, -9.0), (-9.0, 9.0), (9.0, 9.0)]
                .map(|(x, z)| Vec3::new(x, 0.0, z))
                .to_vec(),
            normals: vec![Vec3::Y; 4],
            uvs: vec![glam::Vec2::ZERO; 4],
            colors: vec![Vec4::ONE; 4],
            indices: vec![0, 2, 1, 1, 2, 3],
            ..MeshData::default()
        };
        let chunk = worldgen_scene::chunks::Chunk {
            water: Some(lake),
            ..Default::default()
        };
        scene.accept(0, &chunk);
        scene.set_shown(0, true);
        let mut frame = |height: f32| {
            let walker = Walker {
                feet: Vec3::Y * height,
                velocity: Vec3::NEG_Y * 9.0,
                grounded: false,
                climbing: None,
                swims: None,
            };
            scene.update_figures(&[walker], 1.0 / 30.0);
            let mut encoder = renderer
                .device()
                .create_command_encoder(&Default::default());
            scene.record_particles(&mut encoder);
            renderer.queue().submit([encoder.finish()]);
            let alive = pollster::block_on(scene.world().read_alive_particles());
            alive.iter().map(|(_, count)| count).sum::<u32>()
        };
        assert_eq!(frame(0.2), 0);
        assert!(frame(-0.1) > 300);
        for _ in 0..40 {
            frame(-1.0);
        }
        assert_eq!(frame(-1.0), 0);
    }
}
