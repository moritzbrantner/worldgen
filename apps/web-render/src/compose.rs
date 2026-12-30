//! The page's composition, the same for both browser lanes (#193, `docs/ownership.md`): the shown
//! chunks' payloads, the kits as the page fetches them (read through render-engine's kit reader),
//! the meadow, the far terrain and the light, over one [`ChunkScene`] (`worldgen-scene`'s layers
//! and chunk lifecycle). On WebGPU the scene's `World` is on a device and render-engine draws it
//! (`page.rs`); on WebGL 2 it is mirrored and three-lighting draws it (`mirror.rs`). Only the
//! world's constructor and the frame's last step differ.
//!
//! The composition keeps a CPU copy of every shown chunk, the far terrain and the whole kits, so a
//! new scene (a new WebGPU device) is filled again by [`Composition::fill`].

use std::{
    borrow::Cow,
    cell::RefCell,
    collections::{BTreeMap, BTreeSet, HashMap},
};

use glam::Vec3;
use render_engine::{grass::GrassInteractor, mesh::MeshData, quality::QualityProfile};
use render_engine_kits::{
    Error, Files, Kit as ReadKit,
    texture::{Decoded, Encoding},
};
use worldgen_forest::{KitName as ForestKitName, Model, PieceFit};
use worldgen_light::SceneLight;
use worldgen_meadow::Quality as MeadowQuality;
use worldgen_scene::{
    chunks::missing_kit,
    figure::Walker,
    kits::{KitLayer, Kits},
    meadow::{Kit, MeadowWork},
};

use crate::scene::{ChunkPayload, ChunkScene, Layer, NormalMap, View};

/// One kit's files as the page fetches them (#193), until it is whole; then it is read through
/// render-engine's kit reader and kept in [`Composition::kits`], so a new scene draws it again.
#[derive(Default)]
struct KitStage {
    files: HashMap<String, Vec<u8>>,
    /// Its KTX2 maps a worker transcoded.
    maps: HashMap<String, Decoded>,
    /// Files the page could not fetch.
    missing: BTreeSet<String>,
    done: bool,
}

/// A whole kit's files. The reader takes each transcoded map once and then its texture is the
/// `World`'s: a new device, or one that samples another encoding, transcodes the file again.
struct WholeKit {
    files: HashMap<String, Vec<u8>>,
    maps: RefCell<HashMap<String, Decoded>>,
}

impl Files for WholeKit {
    fn read(&self, path: &str) -> Result<Cow<'_, [u8]>, Error> {
        self.files.read(path)
    }

    fn decoded(&self, path: &str, encoding: Encoding) -> Option<Decoded> {
        let mut maps = self.maps.borrow_mut();
        (maps.get(path)?.encoding() == encoding)
            .then(|| maps.remove(path))
            .flatten()
    }
}

/// The meadow (#125): its kit once read, and the qualities the page set.
#[derive(Default)]
pub struct MeadowSource {
    pub kit: Option<Kit>,
    pub quality: Option<MeadowQuality>,
    /// The grass field's quality (#156), when it draws the grass; the kit
    /// then draws only its flowers.
    pub field: Option<MeadowQuality>,
}

/// Counters of the uploads and the last frame's updates.
#[derive(Default)]
pub struct Stats {
    pub uploads: u64,
    pub upload_bytes: u64,
    pub last_upload_ms: f64,
    pub max_upload_ms: f64,
    /// The far terrain's hand-overs (#152): how many, and the total milliseconds
    /// of building its mesh data and of handing it to the `World`, and the most.
    pub far_uploads: u64,
    pub far_convert_ms: f64,
    pub far_set_ms: f64,
    pub far_max_set_ms: f64,
    /// The last frame's meadow patches and instance edits (#125).
    pub meadow: MeadowWork,
    /// The last frame's forest instance edits (#155).
    pub forest_edits: u32,
    /// The last frame's rock instance edits.
    pub rock_edits: u32,
}

/// The page's composition over one [`ChunkScene`] (see the module).
pub struct Composition {
    payloads: BTreeMap<u32, ChunkPayload>,
    pub meadow: MeadowSource,
    /// The outdoor light (#128) the page set.
    pub light: SceneLight,
    /// render-engine's quality profile.
    pub profile: QualityProfile,
    /// The profile whose levels of detail the forests, rocks and buildings take: the lane's
    /// choice (WebGL 2 keeps the medium profile's, `mirrorLane.ts`).
    pub lod_profile: QualityProfile,
    /// The far terrain (#150) per part with its grid (#152) and its normal map (#158), kept for a
    /// new scene like the chunks.
    far: Vec<Option<(MeshData, f32, Option<NormalMap>)>>,
    /// The kits' files as they arrive, by release (#193).
    kit_files: BTreeMap<String, KitStage>,
    /// The whole kits, read through render-engine's kit reader; kept for a new scene.
    kits: Kits,
    /// The layers the page asked for, and those whose kits are all here (drawn, and drawn
    /// again in a new scene).
    kit_layers: BTreeSet<KitLayer>,
    whole_layers: BTreeSet<KitLayer>,
    /// The kits the page asked for that could not be read, each with its fetch script: the kits
    /// are required (#194), so the page shows them as an error ([`Self::kit_errors`]).
    kit_errors: BTreeSet<String>,
    /// The fits each forest release declares (#205), read from its manifest and descriptor
    /// as soon as they are here, before its models: the plants' fit the page hands its
    /// generation worker ([`Self::plant_fit`]). Errors for a release that is not there or
    /// declares none.
    forest_footprints: BTreeMap<ForestKitName, Result<Vec<(Model, PieceFit)>, Vec<String>>>,
    /// The bodies moving through the grass field (#254): the page's player, handed to the scene
    /// every frame ([`Self::update`]).
    bodies: Vec<GrassInteractor>,
    /// The people walking, drawn as figures ([`Self::update`]).
    walkers: Vec<Walker>,
    /// The last frame's time (s).
    time: f32,
    pub stats: Stats,
    /// The page's clock (ms): `performance.now()` in the browser.
    now: fn() -> f64,
}

/// A warning on the page's console (natively, standard error).
pub fn warn(message: &str) {
    #[cfg(target_arch = "wasm32")]
    web_sys::console::warn_1(&message.into());
    #[cfg(not(target_arch = "wasm32"))]
    eprintln!("{message}");
}

impl Composition {
    pub fn new(profile: QualityProfile, lod_profile: QualityProfile, now: fn() -> f64) -> Self {
        Self {
            payloads: BTreeMap::new(),
            meadow: MeadowSource::default(),
            light: worldgen_light::scene_light(
                worldgen_light::Preset::Daylight,
                worldgen_light::DAYLIGHT_HOUR,
                worldgen_runtime::WORLD_HORIZON,
            ),
            profile,
            lod_profile,
            far: Vec::new(),
            kit_files: BTreeMap::new(),
            kits: Kits::default(),
            kit_layers: BTreeSet::new(),
            whole_layers: BTreeSet::new(),
            kit_errors: BTreeSet::new(),
            forest_footprints: BTreeMap::new(),
            bodies: Vec::new(),
            walkers: Vec::new(),
            time: 0.0,
            stats: Stats::default(),
            now,
        }
    }

    /// The plants' fit the forests' kits declare (#205), as the floats the page hands its
    /// generation worker (`worldgen_forest::PlantFit::to_floats`): `None` until every forest
    /// release's manifest and descriptor are here, then the fit, or empty when the page draws
    /// no forests (`?forest=off`) or a forest kit is not there or declares none (each an error,
    /// [`Self::kit_errors`]); generation then plants nothing.
    pub fn plant_fit(&mut self) -> Option<Vec<f32>> {
        if !self.kit_layers.contains(&KitLayer::Forest) {
            return Some(Vec::new());
        }
        if self.forest_footprints.len() < ForestKitName::ALL.len() {
            return None;
        }
        let mut footprints = BTreeMap::new();
        let mut errors = Vec::new();
        for read in self.forest_footprints.values() {
            match read {
                Ok(found) => footprints.extend(found.iter().copied()),
                Err(missing) => errors.extend(missing.iter().cloned()),
            }
        }
        for error in errors {
            self.kit_error(error);
        }
        Some(
            worldgen_scene::forest::fit_of(&footprints)
                .map(|fit| fit.to_floats())
                .unwrap_or_default(),
        )
    }

    /// The shown chunks.
    pub fn shown_chunks(&self) -> usize {
        self.payloads.len()
    }

    /// Fills a new `scene` with everything the page handed over: the layers whose kits are
    /// here, the meadow, the far terrain and the shown chunks.
    pub fn fill(&mut self, scene: &mut ChunkScene) {
        scene.building_tier = worldgen_outpost::Tier::of_quality(self.lod_profile.name());
        let layers: Vec<KitLayer> = self
            .whole_layers
            .iter()
            .copied()
            .filter(|l| *l != KitLayer::Meadow)
            .collect();
        self.load_kits(scene, &layers);
        self.read_meadow(scene);
        self.apply_meadow(scene);
        for (index, part) in self.far.iter().enumerate() {
            let (mesh, quantum, map) = part.as_ref().map_or((None, 1.0, None), |(mesh, q, map)| {
                (Some(mesh), *q, map.as_ref())
            });
            scene.set_far_part(index, mesh, quantum, map);
        }
        let ids: Vec<u32> = self.payloads.keys().copied().collect();
        for id in ids {
            self.upload(scene, id);
        }
    }

    /// Rebuild from source when the device changes, including its compression support.
    fn read_meadow(&mut self, scene: &ChunkScene) {
        if self.whole_layers.contains(&KitLayer::Meadow) {
            let read = match self.kits.get(worldgen_scene::kits::MEADOW) {
                Some(kit) => Kit::read_with_encoding(kit, scene.kit_encoding()),
                None => Err("not fetched".to_owned()),
            };
            self.meadow.kit = match read {
                Ok(kit) => Some(kit),
                Err(error) => {
                    self.kit_error(missing_kit(KitLayer::Meadow, &error));
                    None
                }
            };
        }
    }

    /// Hands the grass field's and the kit's qualities to the scene (no kit grass until the kit
    /// is here); the scene's view settings then draw the field.
    fn apply_meadow(&self, scene: &mut ChunkScene) {
        if scene.grass_field() != self.meadow.field {
            scene.set_grass_field(self.meadow.field);
        }
        scene.set_meadow(self.meadow.kit.as_ref().zip(self.meadow.quality));
    }

    /// Draws the meadow kit at `quality` and the grass field at `field` (#156), each `low`,
    /// `medium`, `high` or `off`: with the field on, the kit keeps only its flowers.
    pub fn set_meadow(
        &mut self,
        quality: &str,
        field: &str,
        scene: Option<&mut ChunkScene>,
    ) -> Result<(), String> {
        let parse = |name: &str| match name {
            "off" => Ok(None),
            name => MeadowQuality::from_name(name)
                .map(Some)
                .ok_or_else(|| format!("unknown grass quality {name}")),
        };
        self.meadow.quality = parse(quality)?;
        self.meadow.field = parse(field)?;
        if let Some(scene) = scene {
            self.apply_meadow(scene);
        }
        Ok(())
    }

    /// Draws `layers` from the whole kits in `scene`, and keeps what could not be read as kit
    /// errors.
    fn load_kits(&mut self, scene: &mut ChunkScene, layers: &[KitLayer]) {
        let failed = scene.load_kits(
            &self.kits,
            layers,
            worldgen_forest::lod_scale(self.lod_profile.name()),
            worldgen_outpost::Tier::of_quality(self.lod_profile.name()),
        );
        for failed in failed {
            self.kit_error(failed);
        }
    }

    /// A kit the page asked for that could not be read: on the console and in
    /// [`Self::kit_errors`].
    fn kit_error(&mut self, error: String) {
        if self.kit_errors.insert(error.clone()) {
            warn(&format!("kits: {error}"));
        }
    }

    /// The kits the page asked for that could not be read, each naming its fetch script, once
    /// they are known (#194): nothing stands in for them, so the page shows them as an error.
    pub fn kit_errors(&self) -> Vec<String> {
        self.kit_errors.iter().cloned().collect()
    }

    /// The kit releases the scene reads (`docs/ownership.md`: render-engine's kit reader reads
    /// them in the wasm): the buildings, surface detail, meadow, people and, as asked, the forests
    /// (`?forest=off` draws none), the rocks (`?rocks=off` draws none) and the textured ground
    /// (`?ground=plain` keeps the vertex colours). The page fetches each one's files as
    /// [`Self::kit_needs`] asks; every one is required (#194).
    pub fn kit_releases(&mut self, forest: bool, rocks: bool, ground: bool) -> Vec<String> {
        let mut layers = vec![
            KitLayer::Buildings,
            KitLayer::SurfaceDetail,
            KitLayer::Meadow,
            KitLayer::Figures,
        ];
        layers.extend(forest.then_some(KitLayer::Forest));
        layers.extend(rocks.then_some(KitLayer::Rocks));
        layers.extend(ground.then_some(KitLayer::Ground));
        self.kit_layers = layers.iter().copied().collect();
        worldgen_scene::kits::releases(layers)
            .into_iter()
            .map(str::to_owned)
            .collect()
    }

    /// The kit-relative files of `release` to fetch next (from the kit's directory beside the
    /// page): its `manifest.json`, then its descriptor, then every file the scene's layers read
    /// of it (`worldgen_scene::kits::wanted`); none once it is whole, when the layers that read
    /// it are drawn in `scene` as soon as all their kits are here. The second value says whether
    /// that drew new layers (a WebGPU page warms their pipelines up).
    pub fn kit_needs(
        &mut self,
        release: &str,
        scene: Option<&mut ChunkScene>,
    ) -> (Vec<String>, bool) {
        let needs = self.kit_stage(release);
        if !needs.is_empty() {
            return (needs, false);
        }
        (needs, self.draw_whole_layers(scene))
    }

    /// A file of `release` the page fetched.
    pub fn add_kit_file(&mut self, release: &str, path: &str, bytes: Vec<u8>) {
        let stage = self.kit_files.entry(release.to_owned()).or_default();
        stage.files.insert(path.to_owned(), bytes);
    }

    /// The KTX2 map `path` of `release` as a worker transcoded it, beside its file
    /// ([`Self::add_kit_file`]).
    pub fn add_kit_map(&mut self, release: &str, path: &str, map: Decoded) {
        let stage = self.kit_files.entry(release.to_owned()).or_default();
        stage.maps.insert(path.to_owned(), map);
    }

    /// A file of `release` the page could not fetch: without its manifest the kit is not
    /// there, an error ([`Self::kit_errors`]) once its layers are drawn without it.
    pub fn kit_file_missing(&mut self, release: &str, path: &str) {
        let stage = self.kit_files.entry(release.to_owned()).or_default();
        stage.missing.insert(path.to_owned());
    }

    /// Whether the trees and shrubs are drawn from their kits (#155): the page then tints the
    /// ground under them with their litter.
    pub fn has_forest(&self, scene: Option<&ChunkScene>) -> bool {
        match scene {
            Some(scene) => scene.has_forest(),
            None => self.whole_layers.contains(&KitLayer::Forest),
        }
    }

    /// The files of `release` still to fetch; none once it is whole (then read into
    /// [`Self::kits`]) or not there.
    fn kit_stage(&mut self, release: &str) -> Vec<String> {
        let layers: Vec<KitLayer> = self.kit_layers.iter().copied().collect();
        // A forest release whose footprints are still to be noted ([`Self::plant_fit`]).
        let forest = ForestKitName::ALL
            .into_iter()
            .find(|name| name.release() == release)
            .filter(|name| !self.forest_footprints.contains_key(name));
        let footprints = &mut self.forest_footprints;
        let mut unread = |error: &str| {
            if let Some(name) = forest {
                let error = missing_kit(KitLayer::Forest, &format!("{release}: {error}"));
                footprints.insert(name, Err(vec![error]));
            }
        };
        let stage = self.kit_files.entry(release.to_owned()).or_default();
        if stage.done {
            return Vec::new();
        }
        let pending = |paths: Vec<String>, stage: &KitStage| -> Vec<String> {
            paths
                .into_iter()
                .filter(|p| !stage.files.contains_key(p) && !stage.missing.contains(p))
                .collect()
        };
        let warn = |error: String| warn(&format!("{release}: {error}"));
        let Some(manifest) = stage.files.get("manifest.json") else {
            if stage.missing.contains("manifest.json") {
                stage.done = true;
                unread("not fetched");
                warn("not fetched".into());
                return Vec::new();
            }
            return vec!["manifest.json".to_owned()];
        };
        let next = match ReadKit::<HashMap<String, Vec<u8>>>::descriptor_paths(manifest) {
            Ok(paths) => pending(paths, stage),
            Err(error) => {
                stage.done = true;
                unread(&error.to_string());
                warn(error.to_string());
                return Vec::new();
            }
        };
        if !next.is_empty() {
            return next;
        }
        let next = match ReadKit::open(&stage.files) {
            Ok(kit) => {
                // The manifest and descriptor are here: the plants' fit needs no more (#205).
                if let Some(name) = forest {
                    let read = worldgen_scene::forest::kit_footprints(name, &kit);
                    footprints.insert(name, read);
                }
                pending(worldgen_scene::kits::wanted(release, &kit, &layers), stage)
            }
            Err(error) => {
                stage.done = true;
                unread(&error.to_string());
                warn(error.to_string());
                return Vec::new();
            }
        };
        if !next.is_empty() {
            return next;
        }
        stage.done = true;
        let files = WholeKit {
            files: std::mem::take(&mut stage.files),
            maps: RefCell::new(std::mem::take(&mut stage.maps)),
        };
        if let Err(error) = self.kits.insert(release, files) {
            warn(error.to_string());
        }
        Vec::new()
    }

    /// Draws each layer the page asked for once all its kits are here (or known not to be),
    /// and adds the shown chunks again so they draw it too. True when it drew any.
    fn draw_whole_layers(&mut self, scene: Option<&mut ChunkScene>) -> bool {
        let whole: Vec<KitLayer> = self
            .kit_layers
            .iter()
            .copied()
            .filter(|layer| !self.whole_layers.contains(layer))
            .filter(|layer| {
                layer
                    .releases()
                    .iter()
                    .all(|r| self.kit_files.get(*r).is_some_and(|s| s.done))
            })
            .collect();
        if whole.is_empty() {
            return false;
        }
        self.whole_layers.extend(whole.iter().copied());
        let Some(scene) = scene else {
            return true;
        };
        let layers: Vec<KitLayer> = whole
            .iter()
            .copied()
            .filter(|l| *l != KitLayer::Meadow)
            .collect();
        self.load_kits(scene, &layers);
        if whole.contains(&KitLayer::Meadow) {
            self.read_meadow(scene);
        }
        self.apply_meadow(scene);
        let ids: Vec<u32> = self.payloads.keys().copied().collect();
        for id in ids {
            self.upload(scene, id);
        }
        true
    }

    /// What the scenery collides as, keyed by model IDs from the packed scene: `rock:<piece>`,
    /// `tree:<entry>:<individual>` and `wood:<entry>:<individual>`.
    pub fn scenery_collisions(&self) -> String {
        use serde_json::json;
        use worldgen_scene::kits::{Collision, rock_collisions, tree_collisions, wood_collisions};
        let rocks = rock_collisions(&self.kits)
            .into_iter()
            .map(|(i, collision)| (format!("rock:{i}"), collision));
        let plants = [
            ("tree", tree_collisions(&self.kits)),
            ("wood", wood_collisions(&self.kits)),
        ]
        .into_iter()
        .flat_map(|(kind, models)| {
            models.into_iter().map(move |(model, collision)| {
                let key = format!("{kind}:{}:{}", model.entry, model.individual);
                (key, collision)
            })
        });
        let shapes = rocks.chain(plants).map(|(key, collision)| {
            let shape = match collision {
                Collision::Pieces { vertices, pieces } => {
                    json!({"vertices": vertices, "pieces": pieces})
                }
                Collision::Mesh {
                    vertices,
                    triangles,
                    convex,
                } => {
                    json!({"vertices": vertices, "triangles": triangles, "convex": convex})
                }
            };
            (key, shape)
        });
        serde_json::Value::Object(shapes.collect()).to_string()
    }

    /// Shows `payload` under `id`, replacing what `id` showed; uploaded at once into `scene`.
    pub fn add_chunk(&mut self, id: u32, payload: ChunkPayload, scene: Option<&mut ChunkScene>) {
        self.payloads.insert(id, payload);
        if let Some(scene) = scene {
            self.upload(scene, id);
        }
    }

    /// Stops showing a chunk and drops its meshes and instances. True if it was shown.
    pub fn remove_chunk(&mut self, id: u32, scene: Option<&mut ChunkScene>) -> bool {
        if let Some(scene) = scene {
            scene.remove(id);
        }
        self.payloads.remove(&id).is_some()
    }

    fn upload(&mut self, scene: &mut ChunkScene, id: u32) {
        let Some(payload) = self.payloads.get(&id) else {
            return;
        };
        let started = (self.now)();
        let upload = scene.add(id, payload);
        let ms = (self.now)() - started;
        self.stats.uploads += 1;
        self.stats.upload_bytes += upload.bytes;
        self.stats.last_upload_ms = ms;
        self.stats.max_upload_ms = self.stats.max_upload_ms.max(ms);
    }

    /// Draws part `index` of the far terrain (#150, #152) from `worldgen-wasm`'s
    /// `FarTerrainBuilder` arrays, in compact vertices on a grid of `quantum` metres, replacing
    /// what that part drew, over `normal_map` when it has one (#158); empty `indices` draw nothing
    /// there. Returns the milliseconds.
    pub fn set_far_part(
        &mut self,
        index: usize,
        arrays: (&[f32], &[f32], &[f32], Vec<u32>),
        quantum: f32,
        normal_map: Option<NormalMap>,
        scene: Option<&mut ChunkScene>,
    ) -> f64 {
        let entered = (self.now)();
        let (positions, normals, colors, indices) = arrays;
        let mesh = (!indices.is_empty())
            .then(|| crate::scene::channels(positions, normals, colors, indices));
        let converted = (self.now)();
        if self.far.len() <= index {
            self.far.resize(index + 1, None);
        }
        self.far[index] = mesh.map(|mesh| (mesh, quantum, normal_map));
        self.stats.far_uploads += 1;
        self.stats.far_convert_ms += converted - entered;
        let Some(scene) = scene else {
            return 0.0;
        };
        let started = (self.now)();
        let part = self.far[index].as_ref();
        let bytes = scene.set_far_part(
            index,
            part.map(|(mesh, _, _)| mesh),
            quantum,
            part.and_then(|(_, _, map)| map.as_ref()),
        );
        self.stats.upload_bytes += bytes;
        let ms = (self.now)() - started;
        self.stats.far_set_ms += ms;
        self.stats.far_max_set_ms = self.stats.far_max_set_ms.max(ms);
        (self.now)() - entered
    }

    /// Draws no far terrain.
    pub fn clear_far(&mut self, scene: Option<&mut ChunkScene>) {
        self.far.clear();
        if let Some(scene) = scene {
            scene.clear_far();
        }
    }

    /// The bodies moving through the grass field from the next frame on (#254): packed
    /// [`worldgen_scene::trample::BODY_FLOATS`] floats each (the player's Rapier capsule: centre,
    /// half height, radius); empty for none.
    pub fn set_bodies(&mut self, packed: &[f32]) {
        self.bodies = worldgen_scene::trample::unpack_bodies(packed);
    }

    /// The people walking from the next frame on (`docs/player.md`): packed
    /// [`worldgen_scene::figure::WALKER_FLOATS`] floats each (feet, velocity, grounded, the face it climbs); empty for
    /// none, as while the player looks through its own eyes.
    pub fn set_walkers(&mut self, packed: &[f32]) {
        self.walkers = worldgen_scene::figure::unpack_walkers(packed);
    }

    /// The updates of the frame at `time` (s) as seen from `view`: per tile the meadow patches its
    /// distance keeps, the buildings', forests' and rocks' levels of detail, the bodies pushing
    /// the grass field aside (#254) and the people's poses.
    pub fn update(&mut self, scene: &mut ChunkScene, view: &View, time: f32) {
        // A long or backward step (a hidden tab, a still's held clock) moves no legs.
        let dt = (time - self.time).clamp(0.0, 0.1);
        self.time = time;
        scene.update_figures(&self.walkers, dt);
        scene.set_grass_interactors(&self.bodies);
        self.stats.meadow = scene.update_meadow(view.eye);
        scene.update_buildings(view.eye, view.fov_y);
        self.stats.forest_edits = scene.update_forest(view.eye).edits;
        self.stats.rock_edits = scene.update_rocks(view.eye).edits;
    }

    /// What the scene shows, for the diagnostics overlay and the evidence scripts.
    pub fn scene_report(&self, scene: &ChunkScene) -> serde_json::Value {
        let (triangles, bytes) = scene.triangles_and_bytes();
        let instances: serde_json::Map<String, serde_json::Value> = scene
            .instances()
            .into_iter()
            .map(|(layer, count)| (layer.name().to_owned(), count.into()))
            .collect();
        serde_json::json!({
            "chunks": scene.chunks(),
            "triangles": triangles,
            "residentBytes": bytes,
            "instances": instances,
            "layers": Layer::ALL.iter().map(|layer| layer.name()).collect::<Vec<_>>(),
            "farTriangles": scene.far_triangles(),
            // The trees and shrubs (#155): from the kits or none, the plants per level of
            // detail and how many cross-fade.
            "forest": {
                "source": if scene.has_forest() { "kits" } else { "none" },
                "levels": scene.forest_levels().0,
                "crossFading": scene.forest_levels().1,
                "edits": self.stats.forest_edits,
            },
            // The rocks (`docs/rocks.md`): from the kits or none, the kit pieces read and
            // the shown rocks per level of detail.
            "rocks": {
                "source": if scene.has_rocks() { "kits" } else { "none" },
                "pieces": scene.rock_pieces(),
                "levels": scene.rock_levels().0,
                "hidden": scene.rock_levels().1,
                "edits": self.stats.rock_edits,
            },
            // The people (`docs/player.md`): from the kits or none, and what each plays now.
            "splashes": scene.splashes(),
            "figures": {
                "source": if scene.figures().is_some() { "kits" } else { "none" },
                "walkers": scene.figures().map_or_else(Vec::new, |figures| {
                    figures.gaits().enumerate().map(|(i, gait)| serde_json::json!({
                        "speed": gait.speed,
                        "facing": gait.facing,
                        "plays": figures.plays(i),
                    })).collect()
                }),
            },
        })
    }

    /// The uploads and the meadow, for the report.
    pub fn stats_report(&self, scene: Option<&ChunkScene>) -> serde_json::Value {
        let stats = &self.stats;
        let grass = scene.map(|scene| {
            serde_json::json!({
                "quality": scene.grass_field().map(MeadowQuality::name),
                "tiles": scene.grass_tiles(),
            })
        });
        serde_json::json!({
            "uploads": stats.uploads,
            "uploadBytes": stats.upload_bytes,
            "lastUploadMs": stats.last_upload_ms,
            "maxUploadMs": stats.max_upload_ms,
            "farUploads": {
                "count": stats.far_uploads,
                "convertMs": stats.far_convert_ms,
                "setMs": stats.far_set_ms,
                "maxSetMs": stats.far_max_set_ms,
            },
            "shownChunks": self.payloads.len(),
            "meadow": {
                "quality": scene.and_then(|scene| scene.meadow_quality()).map(MeadowQuality::name),
                "patches": stats.meadow.patches,
                "edits": stats.meadow.edits,
                "field": grass,
            },
            "light": {
                "preset": self.light.preset.name(),
                "hour": self.light.hour,
                "ev100": self.light.ev100,
            },
        })
    }
}

/// The page's camera of a frame (metres, radians), its direction normalised.
pub fn view(eye: [f32; 3], forward: [f32; 3], fov_y: f32, near: f32) -> View {
    View {
        eye: Vec3::from_array(eye),
        forward: Vec3::from_array(forward).normalize_or(Vec3::NEG_Z),
        fov_y,
        near,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::PagePayload;

    fn clock() -> f64 {
        0.0
    }

    /// A 1 × 1 cell chunk of bare ground.
    fn payload() -> ChunkPayload {
        ChunkPayload::from_arrays(
            &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0],
            &[0.0, 1.0, 0.0].repeat(4),
            &[0.3, 0.5, 0.2].repeat(4),
            vec![0, 2, 1, 1, 2, 3],
            &[],
            &[],
            &[],
            &[],
            &[],
            &[],
            &[],
        )
    }

    #[test]
    fn rebuilding_the_scene_reselects_the_meadow_texture_format() {
        use render_engine::wgpu::TextureFormat;

        let root = worldgen_scene::kits::fetched_dir();
        let (kits, missing) = worldgen_scene::kits::Kits::dir(&root, [KitLayer::Meadow]);
        if !missing.is_empty() {
            eprintln!("meadow not fetched: {missing:?}");
            return;
        }
        let mut composition = Composition::new(QualityProfile::High, QualityProfile::Medium, clock);
        composition.kits = kits;
        composition.whole_layers.insert(KitLayer::Meadow);
        for (encoding, expected) in [
            (Encoding::Bc7, TextureFormat::Bc7RgbaUnormSrgb),
            (Encoding::Rgba8, TextureFormat::Rgba8UnormSrgb),
        ] {
            let mut scene = ChunkScene::mirrored();
            scene.set_kit_encoding(encoding);
            composition.fill(&mut scene);
            assert_eq!(
                composition.meadow.kit.as_ref().unwrap().atlas.format,
                expected
            );
        }
    }

    /// A map a worker transcoded is taken once, in the encoding it is in; the file stays for
    /// the next device.
    #[test]
    fn transcoded_maps_are_taken_once() {
        let map = Decoded::from_bytes(4, 4, Encoding::Bc7, &[7; 16]).unwrap();
        let mut composition = Composition::new(QualityProfile::High, QualityProfile::Medium, clock);
        composition.kit_releases(false, true, false);
        let release = "river-stones";
        composition.add_kit_map(release, "a.ktx2", map.clone());
        composition.add_kit_file(release, "a.ktx2", vec![1]);
        composition.add_kit_file(release, "manifest.json", br#"{"assets":[]}"#.to_vec());
        assert!(composition.kit_needs(release, None).0.is_empty());
        let kit = composition.kits.get(release).expect("a whole kit");
        assert_eq!(kit.files().decoded("a.ktx2", Encoding::Rgba8), None);
        assert_eq!(kit.files().decoded("a.ktx2", Encoding::Bc7), Some(map));
        assert_eq!(kit.files().decoded("a.ktx2", Encoding::Bc7), None);
        assert_eq!(kit.read("a.ktx2").unwrap().as_ref(), [1]);
    }

    /// The page's composition fills a mirrored scene as a device's (the WebGL 2 lane's
    /// `MirroredWorld`): chunks in and out, kits that are not there, the meadow's names.
    #[test]
    fn the_composition_drives_a_mirrored_scene() {
        let mut composition = Composition::new(QualityProfile::High, QualityProfile::Medium, clock);
        let mut scene = ChunkScene::mirrored();
        composition.fill(&mut scene);
        composition.add_chunk(7, payload(), Some(&mut scene));
        assert_eq!((scene.chunks(), composition.shown_chunks()), (1, 1));
        let changes = scene.world_mut().mirror_changes(&[]);
        assert!(changes.commands.contains(r#""op":"batch""#));
        // A kit whose manifest is not there is an error naming its fetch script (#194), and
        // nothing stands in for it.
        let releases = composition.kit_releases(false, true, false);
        assert!(releases.iter().any(|r| r == "river-stones"));
        assert!(composition.kit_errors().is_empty());
        for release in &releases {
            assert_eq!(composition.kit_needs(release, None).0, ["manifest.json"]);
            composition.kit_file_missing(release, "manifest.json");
        }
        for release in &releases {
            assert!(
                composition
                    .kit_needs(release, Some(&mut scene))
                    .0
                    .is_empty()
            );
        }
        assert!(!composition.has_forest(Some(&scene)));
        assert_eq!(composition.scenery_collisions(), "{}");
        let errors = composition.kit_errors();
        for script in [
            "fetch-rock-kits.sh",
            "fetch-outpost-kit.sh",
            "fetch-surface-detail.sh",
            "fetch-meadow-kit.sh",
            "fetch-figure-kits.sh",
        ] {
            assert!(
                errors.iter().any(|e| e.contains(script)),
                "{script}: {errors:?}"
            );
        }
        assert!(!errors.iter().any(|e| e.contains("fetch-forest-kits.sh")));
        composition
            .set_meadow("medium", "high", Some(&mut scene))
            .unwrap();
        assert_eq!(scene.grass_field(), Some(MeadowQuality::High));
        assert!(composition.set_meadow("lush", "off", None).is_err());
        // A new scene (a new device) is filled again with what the page handed over.
        let mut again = ChunkScene::mirrored();
        composition.fill(&mut again);
        assert_eq!(again.chunks(), 1);
        assert_eq!(again.grass_field(), Some(MeadowQuality::High));
        assert!(composition.remove_chunk(7, Some(&mut scene)));
        assert_eq!(scene.chunks(), 0);
    }
}
