use serde::Serialize;
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub fn generate_world(seed: &str) -> Result<JsValue, JsValue> {
    console_error_panic_hook::set_once();
    serde_wasm_bindgen::to_value(&worldgen_core::generate_world(seed))
        .map_err(|error| JsValue::from_str(&error.to_string()))
}

/// Generates one deterministic world chunk. The generation algorithm stays in
/// `worldgen-core`; this adapter only translates JavaScript values at the WASM
/// boundary. `plant_fit` is the fit the forests' kits declare
/// (`worldgen_forest::PlantFit::to_floats`, #205), which the page's composition
/// read through render-engine's kit reader and handed the generation worker;
/// empty without the forests, when the chunk has no plants, litter or shade.
#[wasm_bindgen]
pub fn generate_chunk(
    seed: &str,
    coordinate: JsValue,
    config: JsValue,
    plant_fit: &[f32],
) -> Result<JsValue, JsValue> {
    console_error_panic_hook::set_once();
    let fit = fit_of(plant_fit)?;
    let coordinate = serde_wasm_bindgen::from_value(coordinate)
        .map_err(|error| JsValue::from_str(&error.to_string()))?;
    let config = serde_wasm_bindgen::from_value(config)
        .map_err(|error| JsValue::from_str(&error.to_string()))?;
    let world = worldgen_core::WorldConfig::from_seed_text(seed);
    let chunk = worldgen_core::TerrainSurface::new(world)
        .generate_chunk_mapped(coordinate, config, normal_texel(&config))
        .map_err(|error| JsValue::from_str(&error.to_string()))?;

    chunk_to_js(&chunk, fit.as_ref())
}

/// The texel of the normal map a chunk at `config`'s resolution bakes (#158): the page streams
/// the world's bands, every one coarser than the finest over its map.
fn normal_texel(config: &worldgen_core::ChunkConfig) -> Option<f32> {
    worldgen_runtime::StreamingProfile::WORLD.normal_texel(config.resolution)
}

/// The plants' fit the page handed over as floats, `None` for none (no forests).
fn fit_of(floats: &[f32]) -> Result<Option<worldgen_forest::PlantFit>, JsValue> {
    if floats.is_empty() {
        return Ok(None);
    }
    worldgen_forest::PlantFit::from_floats(floats)
        .map(Some)
        .map_err(|error| JsValue::from_str(&error))
}

/// Generates one chunk of the opt-in geological valley surface source. It
/// goes through the same final-surface sampler as `generate_chunk`, which
/// stays the default. `plant_fit` as [`generate_chunk`]'s.
#[wasm_bindgen]
pub fn generate_valley_chunk(
    seed: &str,
    coordinate: JsValue,
    config: JsValue,
    plant_fit: &[f32],
) -> Result<JsValue, JsValue> {
    console_error_panic_hook::set_once();
    let fit = fit_of(plant_fit)?;
    let coordinate = serde_wasm_bindgen::from_value(coordinate)
        .map_err(|error| JsValue::from_str(&error.to_string()))?;
    let config = serde_wasm_bindgen::from_value(config)
        .map_err(|error| JsValue::from_str(&error.to_string()))?;
    let world = worldgen_core::WorldConfig::from_seed_text(seed);
    let chunk = worldgen_core::TerrainSurface::new(world)
        .geological_valley()
        .generate_chunk_mapped(coordinate, config, normal_texel(&config))
        .map_err(|error| JsValue::from_str(&error.to_string()))?;

    chunk_to_js(&chunk, fit.as_ref())
}

/// Generates the visual detail mesh of one geological-valley chunk. It is not
/// collision geometry.
#[wasm_bindgen]
pub fn generate_valley_detail(
    seed: &str,
    coordinate: JsValue,
    detail: JsValue,
) -> Result<JsValue, JsValue> {
    console_error_panic_hook::set_once();
    let coordinate = serde_wasm_bindgen::from_value(coordinate)
        .map_err(|error| JsValue::from_str(&error.to_string()))?;
    let detail = serde_wasm_bindgen::from_value(detail)
        .map_err(|error| JsValue::from_str(&error.to_string()))?;
    let world = worldgen_core::WorldConfig::from_seed_text(seed);
    let mesh = worldgen_core::generate_valley_detail(world, coordinate, detail)
        .map_err(|error| JsValue::from_str(&error.to_string()))?;

    serde_wasm_bindgen::to_value(&mesh).map_err(|error| JsValue::from_str(&error.to_string()))
}

/// The river route's camera poses for a text seed (#123), as
/// `[x, y, z, yaw, pitch]` per frame at `worldgen_core::RIVER_ROUTE_FPS`.
#[wasm_bindgen]
pub fn river_route(seed: &str) -> Vec<f32> {
    console_error_panic_hook::set_once();
    worldgen_core::river_route(worldgen_core::WorldConfig::from_seed_text(seed))
        .iter()
        .flat_map(|pose| {
            let [x, y, z] = pose.position;
            [x, y, z, pose.yaw, pose.pitch]
        })
        .collect()
}

/// The map tile of chunk `(x, z)` of a text seed's world (#195,
/// `worldgen_core::MapTile`): `pixels × pixels` RGBA bytes from the
/// north-west corner, for the page's minimap and `M` map.
#[wasm_bindgen]
pub fn map_tile(seed: &str, x: i32, z: i32, size: f32, pixels: u32) -> Vec<u8> {
    console_error_panic_hook::set_once();
    let world = worldgen_core::WorldConfig::from_seed_text(seed);
    worldgen_core::map_tile(world, worldgen_core::ChunkCoord::new(x, z), size, pixels).rgba
}

/// `worldgen_core::MAP_TILE_PIXELS`: the page's tiles a side.
#[wasm_bindgen]
pub fn map_tile_pixels() -> u32 {
    worldgen_core::MAP_TILE_PIXELS
}

/// `worldgen_runtime::CHUNK_SIZE`: the streamed chunks' side, metres, which
/// the page's map tiles cover one each.
#[wasm_bindgen]
pub fn map_chunk_size() -> f32 {
    worldgen_runtime::CHUNK_SIZE
}

/// The scene acceptance route's close views for a text seed (#129), as
/// `[x, y, z, yaw, pitch]` per view in `worldgen_core::ACCEPTANCE_VIEWS`
/// order, placed in the runtime's streaming chunks.
#[wasm_bindgen]
pub fn acceptance_views(seed: &str) -> Result<Vec<f32>, JsValue> {
    console_error_panic_hook::set_once();
    Ok(worldgen_core::acceptance_views(
        worldgen_core::WorldConfig::from_seed_text(seed),
        worldgen_runtime::CHUNK_SIZE,
    )
    .map_err(JsValue::from_str)?
    .iter()
    .flat_map(|view| {
        let [x, y, z] = view.pose.position;
        [x, y, z, view.pose.yaw, view.pose.pitch]
    })
    .collect())
}

/// The player's feet at the origin of a text seed's world (#200,
/// `worldgen_core::spawn_point`), as `[x, y, z]`.
#[wasm_bindgen]
pub fn spawn_point(seed: &str) -> Vec<f32> {
    console_error_panic_hook::set_once();
    let surface =
        worldgen_core::TerrainSurface::new(worldgen_core::WorldConfig::from_seed_text(seed));
    worldgen_core::spawn_point(&surface, 0.0, 0.0).to_vec()
}

/// The player's feet at the origin of a hierarchical-seed world, like
/// [`spawn_point`].
#[wasm_bindgen]
pub fn spawn_point_from_spec(spec_json: &str) -> Result<Vec<f32>, JsValue> {
    console_error_panic_hook::set_once();
    let spec: worldgen_core::SeedSpec = parse(spec_json, "seed spec")?;
    let world = worldgen_core::SeededWorld::new(&spec).map_err(js_error)?;
    Ok(worldgen_core::spawn_point(&world.surface(), 0.0, 0.0).to_vec())
}

/// A review view of any spot for a text seed (#168,
/// `worldgen_core::review_view`), as `[x, y, z, yaw, pitch]`: the eye at
/// standing height above `(x, z)`, or `height` metres up
/// (`worldgen_core::review_view_above`), looking along `yaw` and `pitch` (radians).
#[wasm_bindgen]
pub fn review_view(
    seed: &str,
    x: f32,
    z: f32,
    yaw: f32,
    pitch: f32,
    height: Option<f32>,
) -> Vec<f32> {
    console_error_panic_hook::set_once();
    let world = worldgen_core::WorldConfig::from_seed_text(seed);
    let view = match height {
        Some(height) => worldgen_core::review_view_above(world, x, z, yaw, pitch, height),
        None => worldgen_core::review_view(world, x, z, yaw, pitch),
    };
    let [x, y, z] = view.pose.position;
    vec![x, y, z, view.pose.yaw, view.pose.pitch]
}

/// Grass Lab's meadow patches of one chunk snapshot (#125), packed
/// `worldgen_meadow::PATCH_FLOATS` floats a patch; empty for a chunk too
/// coarse to carry a meadow. The placement stays in `worldgen-meadow`; the
/// page's generation worker calls this with the snapshot's own arrays.
#[wasm_bindgen]
#[allow(clippy::too_many_arguments)]
pub fn meadow_patches(
    positions: &[f32],
    normals: &[f32],
    biomes: &[u8],
    moistures: &[f32],
    water_depths: &[f32],
    x: i32,
    z: i32,
    size: f32,
    resolution: u32,
    buildings: JsValue,
    tended: &[u8],
    flowers: &[u8],
    bare: &[u8],
) -> Vec<f32> {
    let clearings = clearings(buildings);
    let source = worldgen_meadow::Source {
        coord: [x, z],
        size,
        resolution,
        positions,
        normals,
        biomes,
        moistures,
        water_depths,
        // The patches read neither.
        wetness: &[],
        shade: &[],
        clearings: &clearings,
        // The flowers keep off the gardens' lawns (#255).
        tended,
        // The front gardens' flowers bloom on their lawn (#268).
        flowers,
        // No grass on the roads, streets and houses' clearings (#259).
        bare,
    };
    worldgen_meadow::pack(&worldgen_meadow::place(&source))
}

/// The ground a chunk's buildings keep clear of grass (#146).
fn clearings(buildings: JsValue) -> Vec<[f32; 5]> {
    let buildings: Vec<worldgen_core::BuildingPlacement> =
        serde_wasm_bindgen::from_value(buildings).unwrap_or_default();
    buildings.iter().map(|b| b.grass_clearing()).collect()
}

/// The meadow's grass as a grass field (#142, #156) for one chunk snapshot,
/// from [`meadow_grass`].
#[wasm_bindgen(getter_with_clone)]
pub struct MeadowGrass {
    /// Each grass species' coverage at every lattice vertex, five bytes a
    /// vertex (`worldgen_meadow::field::SPECIES`) in `FieldSpecies` order, at any level of
    /// detail (`grass_cover`): what the ground under the field is tinted by.
    pub cover: Vec<u8>,
    /// Whether the chunk grows a grass field (`grows_field`): its tile is the
    /// chunk's own lattice with `cover` as coverage.
    pub field: bool,
}

/// The grass field's cover of one chunk snapshot and whether it grows a
/// field (#156). The ecology stays in `worldgen-meadow`; the page's
/// generation worker calls this with the snapshot's own arrays, as it calls
/// [`meadow_patches`], `plants` being the forests' packed plants
/// (`worldgen_forest::pack`), whose crowns shade the grass (#168), sized by
/// `plant_fit` ([`generate_chunk`]'s); without one, no plants shade or clear it.
#[wasm_bindgen]
#[allow(clippy::too_many_arguments)]
pub fn meadow_grass(
    positions: &[f32],
    normals: &[f32],
    biomes: &[u8],
    moistures: &[f32],
    water_depths: &[f32],
    wetness: &[f32],
    plants: &[f32],
    plant_fit: &[f32],
    x: i32,
    z: i32,
    size: f32,
    resolution: u32,
    buildings: JsValue,
    tended: &[u8],
    flowers: &[u8],
    bare: &[u8],
) -> Result<MeadowGrass, JsValue> {
    let fit = fit_of(plant_fit)?;
    // The buildings' clearings, and the forest floor's pieces, to which the grass gives way.
    let mut clearings = clearings(buildings);
    let mut shade = vec![0.0; positions.len() / 3];
    if let Some(fit) = &fit {
        let plants: Vec<worldgen_forest::Plant> = worldgen_forest::unpack(plants)
            .into_iter()
            .flatten()
            .map(|(_, plant)| plant)
            .collect();
        clearings.extend(worldgen_forest::floor_clearings(&plants, fit));
        shade = worldgen_forest::shade(positions, size, resolution, &plants, fit);
    }
    let source = worldgen_meadow::Source {
        coord: [x, z],
        size,
        resolution,
        positions,
        normals,
        biomes,
        moistures,
        water_depths,
        wetness,
        shade: &shade,
        clearings: &clearings,
        // The gardens grow a mown lawn (#255).
        tended,
        // The front gardens' flowers bloom on their lawn (#268).
        flowers,
        // No grass on the roads, streets and houses' clearings (#259).
        bare,
    };
    let cover = worldgen_meadow::field::grass_cover(&source);
    Ok(MeadowGrass {
        field: worldgen_meadow::field::grows_field(&source, &cover),
        cover: cover.into_flattened(),
    })
}

/// Stateful logical streaming policy. Platform execution, rendering, physics,
/// and GPU resources remain owned by the application adapters.
#[wasm_bindgen]
pub struct WorldStreamingRuntime {
    inner: worldgen_runtime::WorldRuntime,
}

impl Default for WorldStreamingRuntime {
    fn default() -> Self {
        Self {
            inner: worldgen_runtime::WorldRuntime::new().with_boundary_prefetch(),
        }
    }
}

#[wasm_bindgen]
impl WorldStreamingRuntime {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset_world(&mut self) -> Result<JsValue, JsValue> {
        serde_wasm_bindgen::to_value(&self.inner.reset_world())
            .map_err(|error| JsValue::from_str(&error.to_string()))
    }

    pub fn plan_view(&mut self, x: f32, z: f32) -> Result<JsValue, JsValue> {
        let plan = self
            .inner
            .plan_view(x, z)
            .map_err(|error| JsValue::from_str(&error.to_string()))?;
        serde_wasm_bindgen::to_value(&plan).map_err(|error| JsValue::from_str(&error.to_string()))
    }

    pub fn complete_chunk(
        &mut self,
        x: i32,
        z: i32,
        resolution: u32,
        revision: u32,
    ) -> Result<JsValue, JsValue> {
        let completion = self
            .inner
            .complete_chunk(worldgen_runtime::ChunkKey::new(x, z, resolution), revision);
        serde_wasm_bindgen::to_value(&completion)
            .map_err(|error| JsValue::from_str(&error.to_string()))
    }

    /// Scoped regeneration: drops the cached chunks touching `areas`
    /// (`[{ min: [x, z], max: [x, z] }]`) and starts a new revision.
    pub fn invalidate(&mut self, areas: JsValue) -> Result<JsValue, JsValue> {
        let areas: Vec<worldgen_core::Bounds> =
            serde_wasm_bindgen::from_value(areas).map_err(js_error)?;
        serde_wasm_bindgen::to_value(&self.inner.invalidate(&areas)).map_err(js_error)
    }

    pub fn fail_chunk(&mut self, x: i32, z: i32, resolution: u32, revision: u32) -> bool {
        self.inner
            .fail_chunk(worldgen_runtime::ChunkKey::new(x, z, resolution), revision)
    }
}

// Hierarchical seeds (#87). Specs, ledgers and reports cross the boundary as
// the JSON documents `docs/seeds.md` defines, so the browser stores exactly
// the saved format; every rule stays in `worldgen-core`.

/// The small parts of a chunk, which cross the boundary as plain objects.
#[derive(Serialize)]
struct ChunkHeader<'a> {
    coord: &'a worldgen_core::ChunkCoord,
    config: &'a worldgen_core::ChunkConfig,
    trees: &'a [worldgen_core::WorldInstance],
    shrubs: &'a [worldgen_core::WorldInstance],
    rocks: &'a [worldgen_core::WorldInstance],
    buildings: &'a [worldgen_core::BuildingPlacement],
}

/// A chunk as the browser's `ChunkSnapshot` (#29): every per-vertex and index
/// buffer becomes a typed array, copied once out of WASM memory into a
/// JS-owned buffer that the worker transfers as is. Before, `serde_wasm_bindgen`
/// built a JS array of boxed numbers per buffer and the worker copied it into
/// a typed array again. Its forests are planted by `fit` ([`generate_chunk`]).
/// `normalMap` (RGBA8) and `normalMapFrame` (`NormalMap::frame`) on `object` (#158), empty
/// for none.
fn set_normal_map(object: &JsValue, map: Option<&worldgen_core::NormalMap>) -> Result<(), JsValue> {
    let (rgba, frame) = map.map_or((&[][..], Vec::new()), |map| {
        (map.rgba.as_slice(), map.frame().to_vec())
    });
    set(object, "normalMap", &js_sys::Uint8Array::from(rgba))?;
    set(
        object,
        "normalMapFrame",
        &js_sys::Float32Array::from(frame.as_slice()),
    )
}

fn chunk_to_js(
    chunk: &worldgen_core::ChunkSnapshot,
    fit: Option<&worldgen_forest::PlantFit>,
) -> Result<JsValue, JsValue> {
    let object = serde_wasm_bindgen::to_value(&ChunkHeader {
        coord: &chunk.coord,
        config: &chunk.config,
        trees: &chunk.trees,
        shrubs: &chunk.shrubs,
        rocks: &chunk.rocks,
        buildings: &chunk.buildings,
    })
    .map_err(js_error)?;
    let floats = [
        ("positions", &chunk.positions),
        ("normals", &chunk.normals),
        ("colors", &chunk.colors),
        ("temperatures", &chunk.temperatures),
        ("moistures", &chunk.moistures),
        ("continentalness", &chunk.continentalness),
        ("waterPositions", &chunk.water_positions),
        ("waterDepths", &chunk.water_depths),
        ("waterAttributes", &chunk.water_attributes),
        ("wetness", &chunk.wetness),
        ("cavePositions", &chunk.cave_positions),
    ];
    for (name, values) in floats {
        set(
            &object,
            name,
            &js_sys::Float32Array::from(values.as_slice()),
        )?;
    }
    let indices = [
        ("indices", &chunk.indices),
        ("waterIndices", &chunk.water_indices),
        ("caveIndices", &chunk.cave_indices),
    ];
    for (name, values) in indices {
        set(&object, name, &js_sys::Uint32Array::from(values.as_slice()))?;
    }
    set(
        &object,
        "biomes",
        &js_sys::Uint8Array::from(chunk.biomes.as_slice()),
    )?;
    // The ground's exposed rock and bank gravel (#127), which the textured ground blends by.
    set(
        &object,
        "ground",
        &js_sys::Uint8Array::from(chunk.ground.as_slice()),
    )?;
    // How far people tend the ground (#255): the gardens, where the grass is a mown lawn. Empty
    // where nothing tends the chunk.
    set(
        &object,
        "tended",
        &js_sys::Uint8Array::from(chunk.tended.as_slice()),
    )?;
    // How far people grow flowers (#268): the front gardens, where the meadow blooms on the
    // lawn. Empty where none grow.
    set(
        &object,
        "flowers",
        &js_sys::Uint8Array::from(chunk.flowers.as_slice()),
    )?;
    // How much of the ground people keep bare (#259): roads, streets and the houses' clearings,
    // where no grass grows. Empty where none is.
    set(
        &object,
        "bare",
        &js_sys::Uint8Array::from(chunk.bare.as_slice()),
    )?;
    // The ways' own surfaces over the ground (#266), packed for both lanes' composition
    // (`worldgen_core::settlements::pack_ways`); empty where no way crosses the chunk.
    let (ways, way_indices) = worldgen_core::settlements::pack_ways(&chunk.ways);
    set(
        &object,
        "ways",
        &js_sys::Float32Array::from(ways.as_slice()),
    )?;
    set(
        &object,
        "wayIndices",
        &js_sys::Uint32Array::from(way_indices.as_slice()),
    )?;
    // A coarse level's normal map (#158) and its frame; empty for the finest.
    set_normal_map(&object, chunk.normal_map.as_ref())?;
    // The forests' leaf litter at every vertex (#155), which tints the ground under the kits'
    // trees and under the understory's pieces, where the grass gives way, and the forests'
    // plants: the kits' trees, bushes and understory, planted here for both lanes by the fit
    // their kits declare (#205). Without it, neither.
    let ground = worldgen_forest::Ground::of(chunk);
    let (canopy, plants) = match fit {
        Some(fit) => {
            let understory = worldgen_forest::understory(&chunk.trees, &ground);
            (
                worldgen_forest::chunk_canopy(chunk, &understory, fit),
                worldgen_forest::pack(&chunk.trees, &chunk.shrubs, &ground, fit),
            )
        }
        None => (vec![0; chunk.positions.len() / 3], Vec::new()),
    };
    set(
        &object,
        "canopy",
        &js_sys::Uint8Array::from(canopy.as_slice()),
    )?;
    set(
        &object,
        "plants",
        &js_sys::Float32Array::from(plants.as_slice()),
    )?;
    // The rocks (`docs/rocks.md`): each one's kit piece and transform, placed here for both
    // lanes and the Rapier colliders.
    set(
        &object,
        "rockPlacements",
        &js_sys::Float32Array::from(worldgen_rocks::pack(&chunk.rocks).as_slice()),
    )?;
    // The houses as convex solids for Rapier, in `buildings`' order: every solid's corners in its
    // plan's frame, and for each house how many solids it has, then how many corners each.
    let (mut corners, mut counts) = (Vec::new(), Vec::new());
    for building in &chunk.buildings {
        let solids = worldgen_core::building_solids(building);
        counts.push(solids.len() as u32);
        counts.extend(solids.iter().map(|solid| solid.len() as u32 / 3));
        corners.extend(solids.into_iter().flatten());
    }
    set(
        &object,
        "houseCorners",
        &js_sys::Float32Array::from(corners.as_slice()),
    )?;
    set(
        &object,
        "houseSolids",
        &js_sys::Uint32Array::from(counts.as_slice()),
    )?;
    Ok(object)
}

fn set(object: &JsValue, name: &str, value: &JsValue) -> Result<(), JsValue> {
    js_sys::Reflect::set(object, &JsValue::from_str(name), value).map(|_| ())
}

fn js_error(error: impl std::fmt::Display) -> JsValue {
    JsValue::from_str(&error.to_string())
}

fn parse<T: serde::de::DeserializeOwned>(json: &str, what: &str) -> Result<T, JsValue> {
    serde_json::from_str(json).map_err(|error| JsValue::from_str(&format!("{what}: {error}")))
}

fn to_json(value: &impl serde::Serialize) -> Result<String, JsValue> {
    serde_json::to_string(value).map_err(js_error)
}

fn seed_tree(spec_json: &str) -> Result<worldgen_core::SeedTree, JsValue> {
    let spec: worldgen_core::SeedSpec = parse(spec_json, "seed spec")?;
    worldgen_core::SeedTree::resolve(&spec).map_err(js_error)
}

fn review_ledger(ledger_json: &str) -> Result<worldgen_core::ReviewLedger, JsValue> {
    let ledger: worldgen_core::ReviewLedger = parse(ledger_json, "review ledger")?;
    ledger.validate().map_err(js_error)?;
    Ok(ledger)
}

/// The saved spec of a text-seeded world: it generates exactly that world.
#[wasm_bindgen]
pub fn seed_spec_from_text(seed: &str) -> Result<String, JsValue> {
    to_json(&worldgen_core::SeedSpec::from_world_config(
        worldgen_core::WorldConfig::from_seed_text(seed),
    ))
}

/// A ledger accepting every artifact of the spec as generated from it.
#[wasm_bindgen]
pub fn seed_ledger_accepting(spec_json: &str) -> Result<String, JsValue> {
    to_json(&worldgen_core::ReviewLedger::accepting(&seed_tree(
        spec_json,
    )?))
}

/// The resolved tree (every node's effective seeds and their origin) and the
/// regeneration plan of the whole tree against the ledger.
#[wasm_bindgen]
pub fn inspect_seed_spec(spec_json: &str, ledger_json: &str) -> Result<String, JsValue> {
    let tree = seed_tree(spec_json)?;
    let plan = worldgen_core::plan_regeneration(
        &tree,
        &review_ledger(ledger_json)?,
        &worldgen_core::RegenerationScope::default(),
    )
    .map_err(js_error)?;
    to_json(&serde_json::json!({ "tree": tree, "plan": plan }))
}

/// The impact, plan, changed regions and blocking locks of an edit, before
/// anything is generated.
#[wasm_bindgen]
pub fn review_seed_edit(
    applied_json: &str,
    draft_json: &str,
    ledger_json: &str,
) -> Result<String, JsValue> {
    let review = worldgen_core::review_edit(
        &seed_tree(applied_json)?,
        &seed_tree(draft_json)?,
        &review_ledger(ledger_json)?,
    )
    .map_err(js_error)?;
    to_json(&review)
}

/// Applies a reviewed edit: returns the updated ledger and the review whose
/// regions the browser regenerates. Fails, changing nothing, on a locked artifact.
#[wasm_bindgen]
pub fn apply_seed_edit(
    applied_json: &str,
    draft_json: &str,
    ledger_json: &str,
) -> Result<String, JsValue> {
    let mut ledger = review_ledger(ledger_json)?;
    let review = worldgen_core::apply_edit(
        &seed_tree(applied_json)?,
        &seed_tree(draft_json)?,
        &mut ledger,
    )
    .map_err(js_error)?;
    to_json(&serde_json::json!({ "ledger": ledger, "review": review }))
}

/// Locks or unlocks one accepted artifact (`node`, `layer`).
#[wasm_bindgen]
pub fn set_seed_artifact_lock(
    ledger_json: &str,
    node: &str,
    layer: &str,
    locked: bool,
) -> Result<String, JsValue> {
    let mut ledger = review_ledger(ledger_json)?;
    let layer: worldgen_core::Layer = parse(&to_json(&layer)?, "layer")?;
    let key = worldgen_core::ArtifactKey::new(node, layer);
    if locked {
        ledger.lock(&key)
    } else {
        ledger.unlock(&key)
    }
    .map_err(js_error)?;
    to_json(&ledger)
}

/// Generates chunks of one hierarchical-seed world.
#[wasm_bindgen]
pub struct SeededChunkGenerator {
    world: worldgen_core::SeededWorld,
}

#[wasm_bindgen]
impl SeededChunkGenerator {
    #[wasm_bindgen(constructor)]
    pub fn new(spec_json: &str) -> Result<SeededChunkGenerator, JsValue> {
        console_error_panic_hook::set_once();
        let spec: worldgen_core::SeedSpec = parse(spec_json, "seed spec")?;
        Ok(Self {
            world: worldgen_core::SeededWorld::new(&spec).map_err(js_error)?,
        })
    }

    /// A chunk of this world, its forests planted by `plant_fit` ([`generate_chunk`]'s).
    pub fn generate_chunk(
        &self,
        coordinate: JsValue,
        config: JsValue,
        plant_fit: &[f32],
    ) -> Result<JsValue, JsValue> {
        let fit = fit_of(plant_fit)?;
        let coordinate = serde_wasm_bindgen::from_value(coordinate).map_err(js_error)?;
        let config = serde_wasm_bindgen::from_value(config).map_err(js_error)?;
        let chunk = self
            .world
            .generate_chunk_mapped(coordinate, config, normal_texel(&config))
            .map_err(js_error)?;
        chunk_to_js(&chunk, fit.as_ref())
    }

    /// The map tile of chunk `(x, z)` of this world, like [`map_tile`].
    pub fn map_tile(&self, x: i32, z: i32, size: f32, pixels: u32) -> Vec<u8> {
        self.world
            .surface()
            .map_tile(worldgen_core::ChunkCoord::new(x, z), size, pixels)
            .rgba
    }
}

/// The simplified far terrain beyond the shown chunks (#150,
/// `worldgen_core::FarTerrain` over `worldgen_runtime::FAR_RING`), kept by the
/// generation worker so consecutive builds reuse their samples.
#[wasm_bindgen]
pub struct FarTerrainBuilder {
    terrain: worldgen_core::FarTerrain,
    /// What the last build was for.
    built: Option<worldgen_core::FarKey>,
    /// The hash of each part the page was given last.
    hashes: Vec<Option<u64>>,
}

#[wasm_bindgen]
impl FarTerrainBuilder {
    /// The far terrain of the world of `seed` text.
    #[wasm_bindgen(constructor)]
    pub fn new(seed: &str) -> FarTerrainBuilder {
        console_error_panic_hook::set_once();
        Self::of(worldgen_core::TerrainSurface::new(
            worldgen_core::WorldConfig::from_seed_text(seed),
        ))
    }

    /// The far terrain of a hierarchical-seed world.
    #[wasm_bindgen(js_name = fromSpec)]
    pub fn from_spec(spec_json: &str) -> Result<FarTerrainBuilder, JsValue> {
        console_error_panic_hook::set_once();
        let spec: worldgen_core::SeedSpec = parse(spec_json, "seed spec")?;
        let world = worldgen_core::SeededWorld::new(&spec).map_err(js_error)?;
        Ok(Self::of(world.surface()))
    }

    fn of(surface: worldgen_core::TerrainSurface) -> Self {
        Self {
            terrain: worldgen_core::FarTerrain::new(
                surface,
                worldgen_runtime::FAR_RING,
                worldgen_runtime::CHUNK_SIZE,
            )
            // Each part over its normal map (#158).
            .with_normal_maps(),
            built: None,
            hashes: Vec::new(),
        }
    }

    /// Forgets the last build, so the next one builds even when nothing changed:
    /// the page drew none since.
    pub fn forget(&mut self) {
        self.built = None;
        self.hashes.clear();
    }

    /// The far terrain around chunk `(x, z)` with a hole for the `shown`
    /// chunks, packed `x, z, resolution`: `{ parts, partCount, triangles, sampled }`
    /// with only the parts that changed since the page was last given them, each
    /// `{ index, positions, normals, colors, indices, quantum }` with typed arrays the
    /// worker transfers as they are; `null` when none changed.
    pub fn build(&mut self, x: i32, z: i32, shown: &[i32]) -> Result<JsValue, JsValue> {
        let shown: Vec<worldgen_core::ShownChunk> = shown
            .as_chunks::<3>()
            .0
            .iter()
            .map(|packed| worldgen_core::ShownChunk {
                coord: worldgen_core::ChunkCoord::new(packed[0], packed[1]),
                resolution: packed[2].max(1) as u32,
            })
            .collect();
        // Only what the mesh depends on (#152): `null` when that is what was built last.
        let key = worldgen_core::FarKey::new(worldgen_core::ChunkCoord::new(x, z), &shown);
        if self.built.as_ref() == Some(&key) {
            return Ok(JsValue::NULL);
        }
        let mesh = self.terrain.build(key.center, &key.shown);
        self.built = Some(key);
        // Only the parts that changed since the last build (#152).
        self.hashes.resize(mesh.parts.len(), None);
        let parts = js_sys::Array::new();
        for (index, (part, hash)) in mesh.parts.iter().zip(&mut self.hashes).enumerate() {
            if *hash == Some(part.hash) {
                continue;
            }
            *hash = Some(part.hash);
            let object = js_sys::Object::new();
            set(&object, "index", &JsValue::from(index as u32))?;
            for (name, values) in [
                ("positions", &part.positions),
                ("normals", &part.normals),
                ("colors", &part.colors),
            ] {
                set(
                    &object,
                    name,
                    &js_sys::Float32Array::from(values.as_slice()),
                )?;
            }
            set(
                &object,
                "indices",
                &js_sys::Uint32Array::from(part.indices.as_slice()),
            )?;
            set(&object, "quantum", &JsValue::from(part.compact_quantum()))?;
            set_normal_map(&object, part.normal_map.as_deref())?;
            parts.push(&object);
        }
        if parts.length() == 0 {
            return Ok(JsValue::NULL);
        }
        let object = js_sys::Object::new();
        set(&object, "parts", &parts)?;
        set(
            &object,
            "partCount",
            &JsValue::from(mesh.parts.len() as u32),
        )?;
        set(
            &object,
            "triangles",
            &JsValue::from(mesh.triangles() as u32),
        )?;
        set(&object, "sampled", &JsValue::from(mesh.sampled))?;
        Ok(object.into())
    }
}

/// The rocks' kit pieces (`docs/rocks.md`) as JSON (`worldgen_rocks::pieces_json`): each one's
/// release, key, kind, footprint, collision and collision proxy, so both browser lanes and
/// the Rapier world read one table.
#[wasm_bindgen]
pub fn rock_pieces() -> String {
    worldgen_rocks::pieces_json().to_string()
}

/// The outdoor light (#128) of the preset named `preset` (`daylight`,
/// `golden-hour` or `overcast`) at `hour`, or at the preset's own hour when
/// `hour` is not finite, out to the far terrain's horizon (#150) or, without
/// `far`, the streaming ring's edge: the values both browser lanes bind to
/// their renderer (`worldgen_light::SceneLight`), with `withoutAtmosphere`,
/// its values for a device without render-engine's sky.
#[wasm_bindgen]
pub fn scene_light(preset: &str, hour: f64, far: bool) -> Result<JsValue, JsValue> {
    let preset = worldgen_light::Preset::from_name(preset)
        .ok_or_else(|| JsValue::from_str(&format!("unknown light preset {preset}")))?;
    let hour = if hour.is_finite() {
        hour as f32
    } else {
        preset.default_hour()
    };
    let reach = if far {
        worldgen_runtime::WORLD_HORIZON
    } else {
        worldgen_runtime::WORLD_FAR
    };
    let light = worldgen_light::scene_light(preset, hour, reach);
    let json = |light: worldgen_light::SceneLight| {
        serde_json::to_value(light).map_err(|error| JsValue::from_str(&error.to_string()))
    };
    let mut value = json(light)?;
    value["withoutAtmosphere"] = json(light.without_atmosphere())?;
    value
        .serialize(&serde_wasm_bindgen::Serializer::json_compatible())
        .map_err(|error| JsValue::from_str(&error.to_string()))
}
