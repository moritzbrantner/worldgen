//! The canonical final-surface sampler (#86).
//!
//! [`TerrainSurface`] is the one source of the ground for the current
//! seed-based profile. Chunk meshes, their normals, slope, colours, water
//! depth and every ground-rooted object (trees, shrubs, rocks, overhangs, the
//! spawn point) sample it, so they agree on the same final, carved surface
//! instead of each re-deriving it. The sampler is independent of resolution,
//! renderer and mesh construction: [`crate::generate_chunk`] is one consumer.
//!
//! [`TerrainSurface::geological_valley`] swaps the natural relief and water for
//! the opt-in geological valley (`docs/geological-valley.md`); every other
//! channel is derived exactly as below.
//!
//! # Layers
//!
//! - **Natural field** ([`TerrainSurface::natural_height`], [`SurfaceSample::climate`],
//!   [`SurfaceSample::biome`]): the pre-carve noise terrain and its climate.
//! - **Water** ([`WaterSample`]): the nearest water body's surface level and the
//!   channel depth of a lake or river corridor (zero on dry ground).
//! - **Final height** ([`TerrainSurface::height`]): the natural height, carved below
//!   the water surface wherever the channel depth is positive and graded
//!   across the margins of standing lakes.
//! - **Derived channels** ([`TerrainSurface::gradient`], [`SurfaceSample::water_depth`]):
//!   normal, slope and water depth, all of the final height.
//!
//! # Coordinates and units
//!
//! Samples are taken at world-space `(x, z)` in world units (metres for the
//! demo): `+x` east, `+z` south, `y` up. Heights are world-space `y`. A sample
//! depends only on the seed and on `(x, z)`, never on a chunk, resolution or
//! call order, so bitwise-equal coordinates give bitwise-equal samples on one
//! build target. Negative coordinates are ordinary inputs.
//!
//! Chunk meshes sample the global lattice `x = i * step - size / 2` (and the
//! same for `z`) with `step = size / resolution` and a global integer index
//! `i = chunk * resolution + vertex` ([`lattice_coordinate`]). Neighbouring
//! chunks of the same resolution share their border lattice points exactly;
//! resolutions that differ by a power of two share their coincident points
//! exactly, so mixed-LOD borders sample identical heights and normals. Mesh
//! crack handling between those LODs is the mesh consumer's concern.
//!
//! # Triangulation and interpolation
//!
//! A lattice cell with corners `a = (i, j)`, `b = (i + 1, j)`, `c = (i, j + 1)`
//! and `d = (i + 1, j + 1)` is split along the `b`–`c` diagonal into the
//! triangles `[a, c, b]` and `[b, c, d]`, the order of the chunk's `indices`.
//! Between lattice points the mesh is linear within each triangle
//! ([`interpolate_cell`], [`TerrainSurface::mesh_height`]). The field itself is
//! the reference: the mesh equals it exactly at lattice points and approximates
//! it in between, by an error that shrinks with the step.
//!
//! Normals and slope are central differences of the final height over
//! [`GRADIENT_EPSILON`], not mesh face normals, so they do not depend on the
//! mesh resolution. Slope is the gradient magnitude (rise over run).
//!
//! # Quantization boundary
//!
//! Sampling uses `f32` arithmetic, with the functions whose rounding is the
//! platform's own taken from `math.rs`, so native and `wasm32` builds agree
//! (`scripts/plan-parity.ts` compares them). Offline gameplay artifacts fix the
//! surface once: they store lattice indices (integers) and heights quantized to
//! whole millimetres ([`quantize_height`]), and consumers read that artifact
//! instead of resampling. Quantization itself is exact for any
//! given `f32`, so it adds no further rounding differences.

use hash_kernels::stream_key;
use serde::Serialize;

use crate::math::StableMath;
use crate::{
    AreaId, AreaKind, Biome, BiomeRules, ChunkConfig, Climate, RegionContext, RegionSample,
    RegionSettings, RegionSettingsError, WorldConfig,
    noise::{cell_units, fbm, smoothstep},
    region::SharedRegion,
    relief::{climate_at, terrain_height, terrain_height_with_climate},
    seeds::{LAKE_CELL, Layer, SeedField, SeededWorld},
    valley,
};

/// Half-distance of the central differences behind [`TerrainSurface::gradient`],
/// in world units.
pub const GRADIENT_EPSILON: f32 = 1.0;

/// Size of one quantized height step, in world units: one millimetre.
pub const HEIGHT_QUANTUM: f32 = 0.001;

/// How far below the water surface the ground is carved, per unit of channel depth.
const CARVE_PER_DEPTH: f32 = 0.7;

/// The final terrain surface of one world, sampled at any world-space point.
#[derive(Debug, Clone, PartialEq)]
pub struct TerrainSurface {
    pub(crate) field: SeedField,
    relief: Relief,
    landform: Option<std::sync::Arc<crate::landform::Landform>>,
    /// The regional context of [`Self::regional`]; clones share its residency.
    region: Option<SharedRegion>,
}

/// Which natural relief and water a [`TerrainSurface`] samples. Everything
/// else (climate, carving, gradients, mesh lowering, instances) is shared.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Relief {
    /// The seed demo's rolling biome terrain, lakes and river.
    SeedDemo,
    /// The geological valley ([`crate::valley`]), reshaped from the same
    /// natural field and seeded by [`Layer::Valley`].
    GeologicalValley,
    /// The regional landscape ([`crate::region`]): macro relief from the
    /// world's [`Layer::Region`] context plus local terrain relief. Dry until
    /// regional hydrology (#181).
    Regional,
}

/// Every channel of the surface at one point.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SurfaceSample {
    pub x: f32,
    pub z: f32,
    pub climate: Climate,
    pub biome: Biome,
    /// Pre-carve terrain height.
    pub natural_height: f32,
    pub water: WaterSample,
    /// Final surface height after channel carving and lake bank grading.
    pub height: f32,
}

/// The water body nearest to a point.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WaterSample {
    /// Surface level of the nearest lake or river, defined on dry ground too.
    pub surface: f32,
    /// Depth of the lake bowl or river corridor at this point; zero outside it.
    pub channel_depth: f32,
}

/// Normal and slope of the final surface at one point.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SurfaceGradient {
    /// Unit upward normal.
    pub normal: [f32; 3],
    /// Gradient magnitude (rise over run).
    pub slope: f32,
}

impl WaterSample {
    /// Whether the point lies inside a lake bowl or river corridor.
    pub fn is_wet(self) -> bool {
        self.channel_depth > 0.0
    }
}

impl SurfaceSample {
    /// World-space position of the final surface.
    pub fn position(&self) -> [f32; 3] {
        [self.x, self.height, self.z]
    }

    /// Depth of water above the final surface; zero on dry ground.
    pub fn water_depth(&self) -> f32 {
        if self.water.is_wet() {
            (self.water.surface - self.height).max(0.0)
        } else {
            0.0
        }
    }
}

impl TerrainSurface {
    /// The surface of a single-seed world: every layer reads `world.seed`.
    pub const fn new(world: WorldConfig) -> Self {
        Self {
            field: SeedField::uniform(world.seed),
            relief: Relief::SeedDemo,
            landform: None,
            region: None,
        }
    }

    /// The surface of a world with hierarchical seeds (`docs/seeds.md`).
    pub fn seeded(world: &SeededWorld) -> Self {
        Self {
            field: world.field(),
            relief: Relief::SeedDemo,
            landform: None,
            region: None,
        }
    }

    /// The same world with its biomes placed by `rules` (#296): their colour,
    /// scenery and relief move, and with the relief the lakes' levels and
    /// where people settle. The climate and the river's course stay.
    pub fn with_biomes(mut self, rules: BiomeRules) -> Self {
        self.field.biomes = rules;
        self
    }

    /// The same surface read with the world's own seeds only, no area's
    /// override ([`crate::seeds::SeedField::world_level`]): what the
    /// settlements' coarse plan reads (#259). Equal to `self` for a world
    /// without areas, such as every text seed's.
    pub(crate) fn world_level(&self) -> Self {
        Self {
            field: self.field.world_level(),
            relief: self.relief,
            landform: self.landform.clone(),
            region: self.region.clone(),
        }
    }

    /// Whether it is the geological valley's surface ([`Self::geological_valley`]).
    pub(crate) fn is_geological_valley(&self) -> bool {
        self.relief == Relief::GeologicalValley
    }

    /// The same world's opt-in geological valley surface source
    /// (`docs/geological-valley.md`): a carved valley with tilted strata,
    /// terraced cliffs, erosion gullies, scree and a river on its floor,
    /// shaped from the same natural field and seeded by [`Layer::Valley`].
    /// Its high-density visual detail is [`crate::generate_valley_detail`].
    pub fn geological_valley(self) -> Self {
        Self {
            relief: Relief::GeologicalValley,
            ..self
        }
    }

    /// The same world's opt-in regional landscape profile
    /// (`docs/regional-context.md`, #180): macro relief, strata and fractures
    /// from a lazily generated, bounded [`RegionContext`] of the world's
    /// [`Layer::Region`] seed, plus local relief from the terrain seeds.
    /// Climate and every derived channel are shared with the other profiles;
    /// it has no water until regional hydrology (#181). Clones share the
    /// context's tile residency.
    pub fn regional(self, settings: RegionSettings) -> Result<Self, RegionSettingsError> {
        if self.landform.is_some() {
            return Err(RegionSettingsError("landforms require the rolling terrain"));
        }
        let context = RegionContext::new(self.field.shared(Layer::Region), settings)?;
        Ok(Self {
            relief: Relief::Regional,
            region: Some(std::sync::Arc::new(context)),
            ..self
        })
    }

    /// Whether it is the regional landscape's surface ([`Self::regional`]).
    pub(crate) fn is_regional(&self) -> bool {
        self.relief == Relief::Regional
    }

    /// The regional context of [`Self::regional`]; `None` for other profiles.
    pub fn region_context(&self) -> Option<&RegionContext> {
        self.region.as_deref().filter(|_| self.is_regional())
    }

    /// The regional context at `(x, z)`, its strata read at the natural
    /// height; `None` for other profiles.
    pub fn region(&self, x: f32, z: f32) -> Option<RegionSample> {
        let context = self.region_context()?;
        Some(context.sample(x, z, self.natural_height(x, z)))
    }

    fn regional_height(&self, x: f32, z: f32) -> f32 {
        let context = self
            .region
            .as_deref()
            .expect("the regional profile holds its context");
        let detail = self
            .field
            .terrain_relief(x, z, |seed| [context.detail(x, z, seed), 0.0, 0.0, 0.0])[0];
        context.coarse(x, z).1.elevation + detail
    }

    /// The regional profile's water: none yet, a level below every sample.
    fn regional_water(&self) -> WaterSample {
        WaterSample {
            surface: self
                .region_context()
                .map_or(0.0, RegionContext::floor_level),
            channel_depth: 0.0,
        }
    }

    /// Blend row-major elevations in metres into the rolling terrain. Both
    /// the drawn lattice and the near-field collision sample this same surface.
    pub fn with_landform(
        mut self,
        center: [f32; 2],
        size: [f32; 2],
        columns: usize,
        heights: &[f32],
    ) -> Result<Self, &'static str> {
        if self.relief != Relief::SeedDemo {
            return Err("landforms require the rolling terrain");
        }
        self.landform = Some(std::sync::Arc::new(crate::landform::Landform::new(
            center, size, columns, heights,
        )?));
        Ok(self)
    }

    fn upland(&self, x: f32, z: f32, base: f32) -> f32 {
        self.landform
            .as_ref()
            .map_or(base, |field| base + field.lift(x, z))
    }

    /// Pre-carve terrain height.
    pub fn natural_height(&self, x: f32, z: f32) -> f32 {
        match self.relief {
            Relief::SeedDemo => river_banks(
                x,
                z,
                RiverRow::near(x, z, &self.field),
                self.upland(x, z, terrain_height(x, z, &self.field)),
            ),
            Relief::GeologicalValley => valley::sample(x, z, &self.field).height,
            Relief::Regional => self.regional_height(x, z),
        }
    }

    /// Axis for the current profile, including the centres of the end basins.
    /// The regional profile has no river yet: its axis is `x = 0`.
    pub fn river_axis_x(&self, z: f32) -> f32 {
        match self.relief {
            Relief::SeedDemo => river_centre_x(z, &self.field),
            Relief::GeologicalValley => valley::axis_x(z, self.field.shared(Layer::Valley)),
            Relief::Regional => 0.0,
        }
    }

    /// The nearest water body.
    pub fn water(&self, x: f32, z: f32) -> WaterSample {
        match self.relief {
            Relief::GeologicalValley => return valley::water(x, z, &self.field),
            Relief::Regional => return self.regional_water(),
            Relief::SeedDemo => {}
        }
        let channel = WaterChannel::at(x, z, &self.field);
        WaterSample {
            surface: channel.surface(&self.field),
            channel_depth: channel.depth,
        }
    }

    /// Final surface height. Equal to [`Self::sample`]'s height, without
    /// computing the channels it does not need.
    pub fn height(&self, x: f32, z: f32) -> f32 {
        if self.is_regional() {
            return self.natural_height(x, z);
        }
        if self.relief == Relief::GeologicalValley {
            let water = valley::water(x, z, &self.field);
            return carve_wet(self.natural_height(x, z), water);
        }
        let natural = self.natural_height(x, z);
        let channel = WaterChannel::at(x, z, &self.field);
        let bed = if channel.depth > 0.0 {
            carve(natural, channel.surface(&self.field), channel.depth)
        } else {
            natural
        };
        self.lake_bank(x, z, bed, &mut WaterMemo::default())
    }

    /// The biome at one point, without its ground.
    pub fn biome_at(&self, x: f32, z: f32) -> Biome {
        let climate = climate_at(x, z, self.field.shared(Layer::Terrain));
        self.field.biomes.biome(climate)
    }

    /// Every channel at one point: the reference sampler.
    pub fn sample(&self, x: f32, z: f32) -> SurfaceSample {
        let climate = climate_at(x, z, self.field.shared(Layer::Terrain));
        let biome = self.field.biomes.biome(climate);
        let natural_height = match self.relief {
            Relief::SeedDemo => river_banks(
                x,
                z,
                RiverRow::near(x, z, &self.field),
                self.upland(
                    x,
                    z,
                    terrain_height_with_climate(x, z, &self.field, climate),
                ),
            ),
            Relief::GeologicalValley => valley::sample(x, z, &self.field).height,
            Relief::Regional => self.regional_height(x, z),
        };
        let water = self.water(x, z);
        let height = self.lake_bank(
            x,
            z,
            carve_wet(natural_height, water),
            &mut WaterMemo::default(),
        );
        SurfaceSample {
            x,
            z,
            climate,
            biome,
            natural_height,
            water,
            height,
        }
    }

    /// Normal and slope of the final surface.
    pub fn gradient(&self, x: f32, z: f32) -> SurfaceGradient {
        gradient_of(|x, z| self.height(x, z), x, z)
    }

    /// Height of the triangulated mesh of `config`'s lattice at `(x, z)`.
    pub fn mesh_height(&self, config: ChunkConfig, x: f32, z: f32) -> f32 {
        mesh_height_of(|x, z| self.height(x, z), config, x, z)
    }

    /// [`Self::water`], reusing `memo`'s river rows and lakes.
    pub(crate) fn water_with(&self, x: f32, z: f32, memo: &mut WaterMemo) -> WaterSample {
        match self.relief {
            Relief::GeologicalValley => return valley::water(x, z, &self.field),
            Relief::Regional => return self.regional_water(),
            Relief::SeedDemo => {}
        }
        let (channel, slot) = memo.channel(x, z, &self.field);
        WaterSample {
            surface: memo.surface(&channel, slot, &self.field),
            channel_depth: channel.depth,
        }
    }

    /// [`Self::height`], reusing `memo`'s river rows and lakes.
    pub(crate) fn height_with(&self, x: f32, z: f32, memo: &mut WaterMemo) -> f32 {
        if self.relief != Relief::SeedDemo {
            return self.height(x, z);
        }
        let natural = river_banks(
            x,
            z,
            memo.row(x, z, &self.field),
            self.upland(x, z, terrain_height(x, z, &self.field)),
        );
        let (channel, slot) = memo.channel(x, z, &self.field);
        let bed = if channel.depth > 0.0 {
            carve(
                natural,
                memo.surface(&channel, slot, &self.field),
                channel.depth,
            )
        } else {
            natural
        };
        self.lake_bank(x, z, bed, memo)
    }

    /// [`Self::sample`], reusing `memo`'s river rows and lakes.
    pub(crate) fn sample_with(&self, x: f32, z: f32, memo: &mut WaterMemo) -> SurfaceSample {
        let climate = climate_at(x, z, self.field.shared(Layer::Terrain));
        let biome = self.field.biomes.biome(climate);
        let natural_height = match self.relief {
            Relief::SeedDemo => river_banks(
                x,
                z,
                memo.row(x, z, &self.field),
                self.upland(
                    x,
                    z,
                    terrain_height_with_climate(x, z, &self.field, climate),
                ),
            ),
            Relief::GeologicalValley => valley::sample(x, z, &self.field).height,
            Relief::Regional => self.regional_height(x, z),
        };
        let water = self.water_with(x, z, memo);
        let height = self.lake_bank(x, z, carve_wet(natural_height, water), memo);
        SurfaceSample {
            x,
            z,
            climate,
            biome,
            natural_height,
            water,
            height,
        }
    }

    /// [`Self::gradient`], reusing `memo`'s river rows and lakes.
    pub(crate) fn gradient_with(&self, x: f32, z: f32, memo: &mut WaterMemo) -> SurfaceGradient {
        gradient_of(|x, z| self.height_with(x, z, memo), x, z)
    }

    /// Grade both sides of the contour together. Without a raised rim on
    /// low land the last water quad can descend metres to reach dry ground.
    fn lake_bank(&self, x: f32, z: f32, bed: f32, memo: &mut WaterMemo) -> f32 {
        if self.relief != Relief::SeedDemo || x.abs() <= RIVER_LIMIT {
            return bed;
        }
        let index = memo.lake(x, z, &self.field);
        let entry = memo.lakes.value_mut(index);
        let distance = entry.lake.outside(x, z);
        if !(-12.0..28.0).contains(&distance) {
            return bed;
        }
        let [cx, cz] = entry.lake.centre;
        let level = *entry
            .surface
            .get_or_insert_with(|| terrain_height(cx, cz, &self.field) - LAKE_BELOW_CENTRE);
        // Keep a shallow beach across the near lattice. Ease back to the
        // carved lake bed on one side and the original hillside on the other.
        // An 8 m cell can touch the lake across its diagonal, plus up
        // to 2 m of cove inset. Hold low ground above water across that
        // span without flattening higher hillsides beyond the beach.
        let target = level + distance * 0.14;
        let (start, end) = if distance < 0. {
            (4., 12.)
        } else if bed < target {
            (14., 28.)
        } else {
            (4., 20.)
        };
        let blend = (1. - smoothstep(start, end, distance.abs()))
            * smoothstep(RIVER_LIMIT, LAKE_LIMIT - 1., x.abs());
        bed + (target - bed) * blend
    }

    /// The water body owning `(x, z)` for drawing its surface (#124):
    /// [`ShoreSample`]. Pure in the world position, like every sampler, so
    /// chunks and LODs that share a vertex agree on it.
    pub fn shore(&self, x: f32, z: f32) -> ShoreSample {
        self.shore_with(x, z, &mut WaterMemo::default())
    }

    /// [`Self::shore`], reusing `memo`'s river rows and lakes.
    pub(crate) fn shore_with(&self, x: f32, z: f32, memo: &mut WaterMemo) -> ShoreSample {
        if self.is_regional() {
            return ShoreSample {
                level: self.regional_water().surface,
                outside: f32::MAX,
                flow_uv: [z, x],
                current: 0.0,
                foam: 0.0,
            };
        }
        if self.relief == Relief::GeologicalValley {
            let water = valley::water(x, z, &self.field);
            let across = x - self.river_axis_x(z);
            return ShoreSample {
                level: water.surface,
                outside: river_section(
                    across,
                    z,
                    valley::river_width(z, self.field.shared(Layer::Valley)),
                )
                .0,
                flow_uv: [z, across],
                current: if water.is_wet() {
                    river_current(z, 1.0 - 0.5 * water.channel_depth)
                } else {
                    0.0
                },
                foam: 1.0,
            };
        }
        let (channel, _) = memo.channel(x, z, &self.field);
        let (lake, river) = memo.bodies(x, z, &self.field);
        let lake_outside = lake.outside(x, z);
        let across = x - river.centre_x;
        let river_outside = river_section(across, z, river.width).0;
        // Wet points keep the body their water is (the deeper one); dry ones
        // take the body whose edge is nearer.
        let in_lake = if channel.depth > 0.0 {
            channel.is_lake()
        } else {
            lake_outside < river_outside
        };
        let (body, body_slot) = memo.body(in_lake, x, z, &self.field);
        let level = memo.surface(&body, body_slot, &self.field);
        let wet = channel.depth > 0.0;
        let current = if wet && !in_lake {
            let share = (across / river.width).clamp(-1.0, 1.0);
            river_current(z, share)
        } else {
            0.0
        };
        ShoreSample {
            level,
            outside: if in_lake { lake_outside } else { river_outside },
            flow_uv: [z, across],
            current,
            foam: if in_lake { 0.35 } else { 1.0 },
        }
    }
}

/// Which generation profile a final surface samples.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SurfaceSource {
    /// The seed-only demo profile: [`TerrainSurface`].
    SeedDemo,
    /// An imported, versioned coarse geography refined offline
    /// ([`crate::AmplifiedTerrain`], `docs/amplification.md`).
    Imported { format: &'static str, version: u32 },
    /// The opt-in geological valley: [`TerrainSurface::geological_valley`].
    GeologicalValley,
    /// The opt-in regional landscape: [`TerrainSurface::regional`], at its
    /// context algorithm revision ([`crate::REGION_REVISION`]).
    Regional { revision: u32 },
}

/// The final-surface contract every terrain profile meets: one height per
/// world-space point, with normals, slope and mesh interpolation derived from
/// it exactly as for [`TerrainSurface`].
pub trait FinalSurface {
    fn source(&self) -> SurfaceSource;

    /// Final surface height at world-space `(x, z)`, in world units.
    fn height(&self, x: f32, z: f32) -> f32;

    /// Normal and slope: central differences over [`GRADIENT_EPSILON`].
    fn gradient(&self, x: f32, z: f32) -> SurfaceGradient {
        gradient_of(|x, z| self.height(x, z), x, z)
    }

    /// Height of the triangulated mesh of `config`'s lattice at `(x, z)`.
    fn mesh_height(&self, config: ChunkConfig, x: f32, z: f32) -> f32 {
        mesh_height_of(|x, z| self.height(x, z), config, x, z)
    }
}

impl FinalSurface for TerrainSurface {
    fn source(&self) -> SurfaceSource {
        match self.relief {
            Relief::SeedDemo => SurfaceSource::SeedDemo,
            Relief::GeologicalValley => SurfaceSource::GeologicalValley,
            Relief::Regional => SurfaceSource::Regional {
                revision: crate::REGION_REVISION,
            },
        }
    }

    fn height(&self, x: f32, z: f32) -> f32 {
        TerrainSurface::height(self, x, z)
    }
}

fn gradient_of(mut height: impl FnMut(f32, f32) -> f32, x: f32, z: f32) -> SurfaceGradient {
    let epsilon = GRADIENT_EPSILON;
    let gradient_x = (height(x + epsilon, z) - height(x - epsilon, z)) / (2.0 * epsilon);
    let gradient_z = (height(x, z + epsilon) - height(x, z - epsilon)) / (2.0 * epsilon);
    let length = (gradient_x * gradient_x + 1.0 + gradient_z * gradient_z).sqrt();
    SurfaceGradient {
        normal: [-gradient_x / length, 1.0 / length, -gradient_z / length],
        slope: (gradient_x * gradient_x + gradient_z * gradient_z).sqrt(),
    }
}

fn mesh_height_of(height: impl Fn(f32, f32) -> f32, config: ChunkConfig, x: f32, z: f32) -> f32 {
    let step = config.size / config.resolution as f32;
    let half = config.size * 0.5;
    let column = ((x + half) / step).floor() as i64;
    let row = ((z + half) / step).floor() as i64;
    let x0 = lattice_coordinate(config, column);
    let z0 = lattice_coordinate(config, row);
    let x1 = lattice_coordinate(config, column + 1);
    let z1 = lattice_coordinate(config, row + 1);
    let corners = [
        height(x0, z0),
        height(x1, z0),
        height(x0, z1),
        height(x1, z1),
    ];
    interpolate_cell(corners, (x - x0) / (x1 - x0), (z - z0) / (z1 - z0))
}

/// World-space coordinate of global lattice index `index` for `config`.
pub fn lattice_coordinate(config: ChunkConfig, index: i64) -> f32 {
    let step = config.size / config.resolution as f32;
    index as f32 * step - config.size * 0.5
}

/// Height inside one lattice cell at fractions `u` (along `+x`) and `v` (along
/// `+z`), both in `0..=1`, from its corners `[a, b, c, d]` (see the module's
/// triangulation contract).
pub fn interpolate_cell([a, b, c, d]: [f32; 4], u: f32, v: f32) -> f32 {
    if u + v <= 1.0 {
        a + (b - a) * u + (c - a) * v
    } else {
        d + (c - d) * (1.0 - u) + (b - d) * (1.0 - v)
    }
}

/// A height in whole [`HEIGHT_QUANTUM`]s, rounded half away from zero and
/// saturated to the `i32` range (about ±2,147 km).
pub fn quantize_height(height: f32) -> i32 {
    // Exact: an f32 times 1000 fits in an f64 mantissa.
    (f64::from(height) * 1000.0).round() as i32
}

/// The height of a quantized value, in world units. Within ±8,192 world units
/// (where `f32` still resolves a millimetre) it quantizes back to the same value.
pub fn dequantize_height(quantized: i32) -> f32 {
    (f64::from(quantized) / 1000.0) as f32
}

fn carve(natural: f32, surface: f32, channel_depth: f32) -> f32 {
    natural.min(surface - channel_depth * CARVE_PER_DEPTH)
}

/// `natural`, carved below `water` where its channel is wet.
pub(crate) fn carve_wet(natural: f32, water: WaterSample) -> f32 {
    if water.is_wet() {
        carve(natural, water.surface, water.channel_depth)
    } else {
        natural
    }
}

/// The water body a point belongs to when its water surface is drawn
/// (#124): its own body where it is wet, else the body whose edge is
/// nearest, so a shore vertex just out of the water knows the level the
/// water meets the bank at. Presentation input only: generation, scenery and
/// collision read [`WaterSample`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShoreSample {
    /// Level of the owning body's surface.
    pub level: f32,
    /// Horizontal distance outside the body's wet corridor or lake, metres;
    /// at most zero inside it.
    pub outside: f32,
    /// Coordinates in the flow plane, metres: downstream (world z) and across
    /// from the river's centre line. Continuous everywhere: lakes take the
    /// river's frame.
    pub flow_uv: [f32; 2],
    /// The local current fades from the channel to zero in its terminal pools.
    pub current: f32,
    /// How much foam the body allows at its shores: 1 for the river, 0.35 for
    /// lakes.
    pub foam: f32,
}

impl ShoreSample {
    /// Dry ground only feels the local water table near a real shoreline.
    pub(super) fn bank_height(self, ground: f32) -> f32 {
        if self.outside < 5. {
            ground - self.level
        } else {
            f32::INFINITY
        }
    }
}

/// Minimum half width of the river corridor, metres.
const RIVER_HALF_WIDTH: f32 = 7.5;
/// How far a lake's and the river's level lie below the natural height at
/// their centre, metres.
const LAKE_BELOW_CENTRE: f32 = 0.4;
const RIVER_BELOW_CENTRE: f32 = 0.3;

/// The lake or river corridor that owns a point, before its surface level is
/// looked up (the level costs a terrain sample).
struct WaterChannel {
    centre: [f32; 2],
    below_centre: f32,
    depth: f32,
    lake: bool,
}

/// The lake of one [`LAKE_CELL`] region: its centre and radius.
#[derive(Debug, Clone, Copy)]
struct Lake {
    centre: [f32; 2],
    radius: f32,
}

fn lake_region(x: f32, z: f32) -> [i32; 2] {
    [
        (x / LAKE_CELL).floor() as i32,
        (z / LAKE_CELL).floor() as i32,
    ]
}

// Keep the river and the nearest standing lake separated even at a bend.
const RIVER_LIMIT: f32 = 127.;
const LAKE_LIMIT: f32 = 130.;
/// No river bank reaches farther from `x = 0`: [`RIVER_LIMIT`] plus the
/// banks' 52 m and a margin. Beyond it nothing needs a river row, which
/// costs half a terrain height.
const RIVER_REACH: f32 = 182.;

impl Lake {
    /// Signed distance used by the wet mask, terrain and ground materials.
    /// Cut small coves into the rim, staying inside the reserved radius.
    fn outside(self, x: f32, z: f32) -> f32 {
        let [cx, cz] = self.centre;
        let (u, v) = (x - cx, z - cz);
        let d = (u * u + v * v).sqrt() - self.radius;
        if d.abs() >= 12. {
            return d;
        }
        let cove = 1. + (0.23 * u + 0.13 * v).stable_sin() * (0.17 * v - 0.09 * u).stable_cos();
        d + cove * (1. - smoothstep(3., 12., d.abs()))
    }

    fn of_region([region_x, region_z]: [i32; 2], field: &SeedField) -> Self {
        // A lake belongs to the area owning its cell's centre; the river
        // network is shared world context, so no area border can break it.
        let seed = field.local_layer(
            region_x as f32 * LAKE_CELL + LAKE_CELL * 0.5,
            region_z as f32 * LAKE_CELL + LAKE_CELL * 0.5,
            Layer::Erosion,
        );
        let [u, v, size, _] = cell_units(region_x, region_z, seed, 0x41);
        let lake_x = region_x as f32 * 512.0 + 90.0 + u * 332.0;
        let lake_z = region_z as f32 * 512.0 + 90.0 + v * 332.0;
        let radius = 24.0 + size * 32.0;
        Self {
            // Keep standing water and its banks clear of the winding channel.
            centre: [
                lake_x.signum() * lake_x.abs().max(LAKE_LIMIT + radius),
                lake_z,
            ],
            radius,
        }
    }
}

/// The river joins two level basins. Keep each axis fixed across its basin
/// so the far shore closes even on a sharply curving reach.
const BASIN_CENTRE: f32 = 1280.;
fn basin_radius(z: f32) -> f32 {
    if z < 0. { 22. } else { 42. }
}

pub(super) fn reach_z(z: f32) -> f32 {
    z.clamp(
        -BASIN_CENTRE + basin_radius(-1.),
        BASIN_CENTRE - basin_radius(1.),
    )
}

/// Signed distance to the union of a channel and its two round ends.
/// Return the fraction of full depth separately to preserve a continuous
/// submerged thalweg through the mouths.
pub(super) fn river_section(across: f32, z: f32, width: f32) -> (f32, f32) {
    let along = z.abs() - BASIN_CENTRE;
    let radius = basin_radius(z);
    let edge = across.abs() - width;
    let depth = (-edge / width).clamp(0., 1.);
    if along < -radius - 60. {
        return (edge, depth);
    }
    // Break up the circular outline with coves. Only narrow the bowl, so
    // the whole shoreline remains inside the flat part of the grade.
    let warp =
        (0.12 * across + 0.07 * along).stable_sin() * (0.15 * along - 0.04 * across).stable_cos();
    let radius = radius * (0.89 + 0.11 * warp);
    let rim = (across * across + along * along).sqrt() - radius;
    let basin = (-rim / radius).clamp(0., 1.);
    if along > 0. {
        (rim, basin)
    } else {
        let blend = smoothstep(-radius, 0., along);
        (
            edge.min(rim),
            depth.max(basin) * (1. - blend) + basin * blend,
        )
    }
}

/// How fast the river runs where [`ShoreSample::current`] is 1, metres a second: what the water is
/// drawn with and what carries a swimmer.
pub const RIVER_SPEED: f32 = 1.45;

/// Positive fall per metre downstream. Both water shading and current use
/// the same world-space stencil across chunk and resolution boundaries.
pub fn river_fall(z: f32) -> f32 {
    (river_grade(z - 1.0) - river_grade(z + 1.0)) * 0.5
}

fn river_current(z: f32, share: f32) -> f32 {
    let slope = river_fall(z);
    let flow = smoothstep(0., 24., BASIN_CENTRE - basin_radius(z) - z.abs());
    let speed = 0.55 + 0.45 * smoothstep(0.012, 0.09, slope);
    flow * (0.15 + (speed - 0.15) * (1.0 - share * share))
}

// Compress the longitudinal coordinate to bound relief in distant chunks.
// Smooth bedrock steps separate long pools from short, faster riffles.
pub(super) fn river_grade(z: f32) -> f32 {
    let z = reach_z(z);
    let run = z / (1.0 + z.abs() / 800.0);
    let reach = run / 72.0;
    -2.0 - 0.011 * run - 1.05 * (reach.floor() + smoothstep(0.42, 0.54, reach - reach.floor()))
}

/// Build banks up to the waterline even across low terrain. Alternating
/// bluffs leave a walkable shore opposite the exposed ledges.
fn river_banks(x: f32, z: f32, river: Option<RiverRow>, upland: f32) -> f32 {
    let Some(river) = river else {
        return upland;
    };
    let centre = river.centre_x;
    let across = x - centre;
    let distance = river_section(across, z, river.width).0;
    if distance >= 52.0 {
        return upland;
    }
    // The outside of a bend is where the axis bows away from the chord
    // spanning its neighbours. Leave the inside low for a depositional bank.
    let bend = river.bend * across.signum();
    let bluff =
        smoothstep(0.5, 5., bend) * smoothstep(0., 35., BASIN_CENTRE - basin_radius(z) - z.abs());
    let ledge =
        distance + (0.25 * z + 0.12 * x).stable_sin() * 1.5 + (z * 0.78).stable_sin() * 0.45;
    let rock = 7.5 * smoothstep(6.0, 8.5, ledge) + 4.0 * smoothstep(11.0, 13.5, ledge);
    let bank = river_grade(z) + 0.23 + distance.max(0.0) * 0.13 + bluff * rock;
    bank + (upland - bank) * smoothstep(14.0, 52.0, distance)
}

/// The river's centre line at `z`: it depends on `z` alone.
fn river_centre_x(z: f32, field: &SeedField) -> f32 {
    let z = reach_z(z);
    // Keep widened ends clear of the regional lakes (nearest edge |x| >= 130).
    let amplitude = 115. - 40. * smoothstep(1140., 1238., z.abs());
    let river_seed = field.shared(Layer::Erosion);
    (z * 0.012 + fbm(z * 0.003, 17.0, stream_key(river_seed, 0x44), 3) * 4.0).stable_sin()
        * amplitude
}

impl WaterChannel {
    fn at(x: f32, z: f32, field: &SeedField) -> Self {
        let lake = Lake::of_region(lake_region(x, z), field);
        Self::nearer(x, z, lake, RiverRow::near(x, z, field))
    }

    /// The deeper of the region's lake and the river at `(x, z)`, `None`
    /// beyond [`RIVER_REACH`].
    fn nearer(x: f32, z: f32, lake: Lake, river: Option<RiverRow>) -> Self {
        let lake_depth = (-lake.outside(x, z) / lake.radius).clamp(0.0, 1.0) * 3.2;
        let river_depth = river.map_or(0.0, |river| {
            river_section(x - river.centre_x, z, river.width).1 * 2.3
        });
        if lake_depth > river_depth {
            Self {
                centre: lake.centre,
                below_centre: LAKE_BELOW_CENTRE,
                depth: lake_depth,
                lake: true,
            }
        } else {
            Self {
                // Its level reads z alone, dry ground beyond its reach too.
                centre: [river.map_or(x, |river| river.centre_x), z],
                below_centre: RIVER_BELOW_CENTRE,
                depth: river_depth,
                lake: false,
            }
        }
    }

    fn is_lake(&self) -> bool {
        self.lake
    }

    /// Lakes follow the basin. The whole river follows one downhill grade.
    fn surface(&self, field: &SeedField) -> f32 {
        if self.lake {
            terrain_height(self.centre[0], self.centre[1], field) - self.below_centre
        } else {
            river_grade(self.centre[1])
        }
    }
}

/// How many river rows and lake regions a [`WaterMemo`] keeps: a chunk row's
/// samples and central differences touch three rows and at most a few regions.
const WATER_MEMO_ENTRIES: usize = 8;

/// Water lookups already made while sampling (#29). The river's centre line
/// and level depend on `z` alone and a lake's on its region, so the samples
/// of a chunk row share them instead of recomputing a terrain height per
/// sample. Every value is computed by the same expressions as without the
/// memo, keyed by the exact `z` bits or region, so results are bit-identical.
/// A fixed ring on the stack: a fresh memo costs nothing.
#[derive(Debug, Default)]
pub(crate) struct WaterMemo {
    rivers: Ring<u32, RiverRow>,
    lakes: Ring<[i32; 2], LakeEntry>,
    /// The kinds of the areas asked last: nineteen climate samples each.
    areas: Ring<AreaId, AreaKind>,
}

#[derive(Debug, Clone, Copy)]
struct RiverRow {
    centre_x: f32,
    width: f32,
    bend: f32,
    surface: Option<f32>,
}

/// At a slant, a fixed east-west span pinches the river. Reserve half the
/// lateral travel to each neighbouring row plus a little over half an 8 m
/// cell. Both rows then contain the lattice column nearest their midpoint.
pub(super) fn channel_width(z: f32, centre: f32, minimum: f32, axis: impl Fn(f32) -> f32) -> f32 {
    let drift = (axis(z - 8.) - centre)
        .abs()
        .max((axis(z + 8.) - centre).abs());
    minimum.max(4.5 + drift * 0.5)
}

impl RiverRow {
    /// The row at `z` where the river can reach `x` ([`RIVER_REACH`]).
    fn near(x: f32, z: f32, field: &SeedField) -> Option<Self> {
        (x.abs() <= RIVER_REACH).then(|| Self::at(z, field))
    }

    fn at(z: f32, field: &SeedField) -> Self {
        let centre_x = river_centre_x(z, field);
        let width = channel_width(z, centre_x, RIVER_HALF_WIDTH, |row| {
            river_centre_x(row, field)
        });
        Self {
            centre_x,
            bend: centre_x
                - (river_centre_x(z - 24., field) + river_centre_x(z + 24., field)) * 0.5,
            width: width.min(RIVER_LIMIT - centre_x.abs()),
            surface: None,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct LakeEntry {
    lake: Lake,
    surface: Option<f32>,
}

/// Which memo entry a channel came from.
#[derive(Debug, Clone, Copy)]
enum WaterSlot {
    River(usize),
    Lake(usize),
    /// None: the river's level beyond [`RIVER_REACH`], a formula of `z`.
    Beyond,
}

impl WaterMemo {
    /// [`TerrainSurface::area_kind`], computed once per area.
    pub(crate) fn area_kind(&mut self, surface: &TerrainSurface, area: AreaId) -> AreaKind {
        let index = self.areas.find_or_insert(area, || surface.area_kind(area));
        *self.areas.value(index)
    }

    fn lake(&mut self, x: f32, z: f32, field: &SeedField) -> usize {
        let region = lake_region(x, z);
        self.lakes.find_or_insert(region, || LakeEntry {
            lake: Lake::of_region(region, field),
            surface: None,
        })
    }

    /// The slot of [`RiverRow::near`]'s row.
    fn near_row(&mut self, x: f32, z: f32, field: &SeedField) -> Option<usize> {
        (x.abs() <= RIVER_REACH).then(|| {
            self.rivers
                .find_or_insert(z.to_bits(), || RiverRow::at(z, field))
        })
    }

    fn row(&mut self, x: f32, z: f32, field: &SeedField) -> Option<RiverRow> {
        self.near_row(x, z, field)
            .map(|index| *self.rivers.value(index))
    }

    fn channel(&mut self, x: f32, z: f32, field: &SeedField) -> (WaterChannel, WaterSlot) {
        let lake = self.lake(x, z, field);
        let river = self.near_row(x, z, field);
        let row = river.map(|index| *self.rivers.value(index));
        let channel = WaterChannel::nearer(x, z, self.lakes.value(lake).lake, row);
        let slot = if channel.is_lake() {
            WaterSlot::Lake(lake)
        } else {
            river.map_or(WaterSlot::Beyond, WaterSlot::River)
        };
        (channel, slot)
    }

    /// `channel.surface(field)`, computed once per river row or lake.
    fn surface(&mut self, channel: &WaterChannel, slot: WaterSlot, field: &SeedField) -> f32 {
        let cached = match slot {
            WaterSlot::River(index) => &mut self.rivers.value_mut(index).surface,
            WaterSlot::Lake(index) => &mut self.lakes.value_mut(index).surface,
            WaterSlot::Beyond => return channel.surface(field),
        };
        *cached.get_or_insert_with(|| channel.surface(field))
    }

    /// The region's lake and the river's centre line at `(x, z)`, after
    /// [`Self::channel`] looked them up.
    fn bodies(&mut self, x: f32, z: f32, field: &SeedField) -> (Lake, RiverRow) {
        let lake = self.lake(x, z, field);
        let river = self
            .rivers
            .find_or_insert(z.to_bits(), || RiverRow::at(z, field));
        (self.lakes.value(lake).lake, *self.rivers.value(river))
    }

    /// The lake (`in_lake`) or the river at `(x, z)` as a dry channel, with its
    /// memo slot for [`Self::surface`].
    fn body(
        &mut self,
        in_lake: bool,
        x: f32,
        z: f32,
        field: &SeedField,
    ) -> (WaterChannel, WaterSlot) {
        let lake = self.lake(x, z, field);
        let river = self
            .rivers
            .find_or_insert(z.to_bits(), || RiverRow::at(z, field));
        if in_lake {
            let centre = self.lakes.value(lake).lake.centre;
            (
                WaterChannel {
                    centre,
                    below_centre: LAKE_BELOW_CENTRE,
                    depth: 0.0,
                    lake: true,
                },
                WaterSlot::Lake(lake),
            )
        } else {
            (
                WaterChannel {
                    centre: [self.rivers.value(river).centre_x, z],
                    below_centre: RIVER_BELOW_CENTRE,
                    depth: 0.0,
                    lake: false,
                },
                WaterSlot::River(river),
            )
        }
    }
}

/// A fixed ring of the last [`WATER_MEMO_ENTRIES`] keyed values; a miss
/// overwrites the oldest.
#[derive(Debug)]
struct Ring<K, V> {
    entries: [Option<(K, V)>; WATER_MEMO_ENTRIES],
    next: usize,
}

impl<K, V> Default for Ring<K, V> {
    fn default() -> Self {
        Self {
            entries: std::array::from_fn(|_| None),
            next: 0,
        }
    }
}

impl<K: PartialEq + Copy, V> Ring<K, V> {
    /// The slot holding `key`, filled with `value()` on a miss.
    fn find_or_insert(&mut self, key: K, value: impl FnOnce() -> V) -> usize {
        if let Some(index) = self
            .entries
            .iter()
            .position(|entry| entry.as_ref().is_some_and(|(stored, _)| *stored == key))
        {
            return index;
        }
        let index = self.next;
        self.entries[index] = Some((key, value()));
        self.next = (index + 1) % WATER_MEMO_ENTRIES;
        index
    }

    fn value(&self, index: usize) -> &V {
        &self.entries[index].as_ref().expect("a filled slot").1
    }

    fn value_mut(&mut self, index: usize) -> &mut V {
        &mut self.entries[index].as_mut().expect("a filled slot").1
    }
}

#[cfg(test)]
mod tests;
