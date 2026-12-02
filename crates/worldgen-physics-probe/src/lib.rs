//! A non-authoritative Physics Engine workload over the streamed near-field terrain.
//!
//! Each near-field chunk the application gives Rapier a collider for is admitted here as the
//! same geometry: its generated lattice as a prepared heightfield (identical triangles, see
//! [`terrain`]) and its overhang as a prepared triangle mesh. The probe follows the
//! application's near-field set (no scheduler of its own), keys every shape by its chunk
//! ([`shape_key`]), reuses a chunk's preparation while its geometry is unchanged and keeps the
//! resident collider count bounded by that set. Rapier stays authoritative for the player:
//! nothing here feeds back into generation, rendering or player collision.

use std::{collections::BTreeMap, fmt, sync::Arc};

use physics_engine::{
    BodyId,
    approximate::{
        Body, CharacterMove, CharacterMoveResult, Config, Error as EngineError, QueryFailure,
        QueryFilter, QueryPose, RayCast, RayFeature, Shape, ShapeCast, Vector as V, World,
    },
};
use serde::Serialize;

pub mod reference;
pub mod terrain;

pub use physics_engine::{
    self,
    approximate::{Real, Vector},
};
pub use terrain::{CHUNK_COORDINATE_LIMIT, ChunkGeometry, PreparedChunk};

const DYNAMIC_BODY_COUNT: u32 = 48;
const CHARACTER_COUNT: u32 = 4;
const RESET_STEPS: u32 = 300;
/// Step length of the probe, in seconds.
pub const TIMESTEP_SECONDS: f64 = 1.0 / 60.0;
const GRAVITY: Real = -24.0;
/// The player's capsule in the demo (`Player.tsx`): half segment and radius.
pub const CHARACTER_HALF_SEGMENT: Real = 0.55;
pub const CHARACTER_RADIUS: Real = 0.35;
const CHARACTER_SPEED: Real = 4.0;
const CHARACTER_TURN_STEPS: u32 = 120;
/// Evicted chunk preparations kept for a chunk that returns unchanged.
const PREPARED_CACHE_LIMIT: usize = 16;
/// Removed heightfields after which the probe rebuilds its world from the resident
/// preparations. Physics Engine keeps a removed heightfield's prepared grid in the world
/// (moritzbrantner/physics-engine#614); rebuilding releases them, so retained terrain stays
/// bounded by the near-field set plus this many.
const COMPACTION_RETIRED_LIMIT: u32 = 18;

#[derive(Debug)]
pub enum ProbeError {
    InvalidResolution,
    InvalidPositionsLength { expected: usize, actual: usize },
    NonFinitePosition,
    InvalidColumnExtents,
    NotALattice { row: usize, column: usize },
    InvalidOverhangMesh,
    ChunkOutOfRange { chunk_x: i32, chunk_z: i32 },
    Physics(EngineError),
    Query(Box<QueryFailure>),
}

impl fmt::Display for ProbeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidResolution => {
                formatter.write_str("physics probe resolution must be greater than zero")
            }
            Self::InvalidPositionsLength { expected, actual } => write!(
                formatter,
                "physics probe expected {expected} position scalars, got {actual}"
            ),
            Self::NonFinitePosition => {
                formatter.write_str("physics probe terrain positions must be finite")
            }
            Self::InvalidColumnExtents => {
                formatter.write_str("physics probe terrain cells must have positive extents")
            }
            Self::NotALattice { row, column } => write!(
                formatter,
                "physics probe terrain vertex ({row}, {column}) is off the chunk lattice"
            ),
            Self::InvalidOverhangMesh => {
                formatter.write_str("physics probe overhang mesh is malformed")
            }
            Self::ChunkOutOfRange { chunk_x, chunk_z } => write!(
                formatter,
                "physics probe chunk ({chunk_x}, {chunk_z}) is outside the keyed range"
            ),
            Self::Physics(error) => write!(formatter, "{error}"),
            Self::Query(error) => write!(formatter, "{error}"),
        }
    }
}

impl std::error::Error for ProbeError {}

impl From<EngineError> for ProbeError {
    fn from(error: EngineError) -> Self {
        Self::Physics(error)
    }
}

impl From<Box<QueryFailure>> for ProbeError {
    fn from(error: Box<QueryFailure>) -> Self {
        Self::Query(error)
    }
}

/// What a keyed probe body is.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ShapeKind {
    Dynamic = 0,
    Ground = 1,
    Overhang = 2,
    Character = 3,
}

/// The stable game key of a probe body: two kind bits, then the chunk's x and z in 31 bits each
/// (dynamic bodies and characters put their index in z). The same chunk always gets the same
/// keys, whatever the load order or body slots.
pub fn shape_key(kind: ShapeKind, chunk_x: i32, chunk_z: i32) -> u64 {
    const MASK: u64 = (1 << 31) - 1;
    (kind as u64) << 62 | (chunk_x as u32 as u64 & MASK) << 31 | (chunk_z as u32 as u64 & MASK)
}

/// The kind and chunk of a key made by [`shape_key`].
pub fn decode_shape_key(key: u64) -> (ShapeKind, i32, i32) {
    let kind = match key >> 62 {
        0 => ShapeKind::Dynamic,
        1 => ShapeKind::Ground,
        2 => ShapeKind::Overhang,
        _ => ShapeKind::Character,
    };
    // Sign-extend the 31-bit fields.
    let field = |shift: u32| (((key >> shift) as u32) << 1) as i32 >> 1;
    (kind, field(31), field(0))
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProbeDiagnostics {
    pub step_index: u32,
    pub active_chunks: u32,
    /// Ground heightfields and overhang meshes admitted for the near-field chunks.
    pub fixed_bodies: u32,
    pub ground_heightfields: u32,
    pub overhang_meshes: u32,
    pub terrain_triangles: u32,
    pub dynamic_bodies: u32,
    pub sleeping_bodies: u32,
    pub characters: u32,
    pub grounded_characters: u32,
    pub pair_tests: u32,
    pub narrow_tests: u32,
    pub contact_points: u32,
    pub integrated_bodies: u32,
    pub swept_contacts: u32,
    /// Chunk preparations run so far, and admissions that reused an earlier one.
    pub preparations: u32,
    pub prepared_reuses: u32,
    /// World rebuilds that released retired heightfields, and how many are retained now.
    pub compactions: u32,
    pub retired_heightfields: u32,
}

/// The first terrain surface a query reached.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TerrainHit {
    pub kind: ShapeKind,
    pub chunk_x: i32,
    pub chunk_z: i32,
    /// Heightfield or overhang triangle (input order) that was hit.
    pub triangle: Option<u32>,
    pub point: [Real; 3],
    pub normal: [Real; 3],
    /// Fraction of the cast's displacement.
    pub fraction: Real,
}

/// One tick of [`PhysicsProbe::traverse`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TraversalStep {
    pub centre: [Real; 3],
    pub grounded: bool,
}

/// The traversal capsule's index among the character keys (after the workload's characters).
const TRAVERSAL_INDEX: u32 = 1 << 16;

struct Resident {
    prepared: Arc<PreparedChunk>,
    ground: BodyId,
    overhang: Option<BodyId>,
}

#[derive(Clone, Copy, Default)]
struct Walker {
    vertical_speed: Real,
    grounded: bool,
}

/// Downward motion a grounded character asks for each tick, so with the controller's 5 cm
/// snap it follows downhill slopes up to 45° at walking speed instead of stepping off them.
pub const GROUND_STICK: Real = 0.03;

impl Walker {
    /// This tick's desired vertical translation: gravity while airborne, a ground stick while
    /// grounded.
    fn vertical(&mut self, dt: Real) -> Real {
        if self.grounded {
            self.vertical_speed = 0.0;
            -GROUND_STICK
        } else {
            self.vertical_speed = (self.vertical_speed + GRAVITY * dt).max(-40.0);
            self.vertical_speed * dt
        }
    }
}

pub struct PhysicsProbe {
    world: World,
    resident: BTreeMap<(i32, i32), Resident>,
    /// Evicted preparations by chunk, with the use counter of their last admission.
    cache: BTreeMap<(i32, i32), (u64, Arc<PreparedChunk>)>,
    uses: u64,
    focus: V,
    step_index: u32,
    steps_since_reset: u32,
    preparations: u32,
    prepared_reuses: u32,
    compactions: u32,
    retired_heightfields: u32,
    walkers: Vec<Walker>,
    moves: Vec<CharacterMove>,
    moved: Vec<CharacterMoveResult>,
}

impl PhysicsProbe {
    pub fn new() -> Result<Self, ProbeError> {
        Ok(Self {
            world: new_world()?,
            resident: BTreeMap::new(),
            cache: BTreeMap::new(),
            uses: 0,
            focus: V::ZERO,
            step_index: 0,
            steps_since_reset: 0,
            preparations: 0,
            prepared_reuses: 0,
            compactions: 0,
            retired_heightfields: 0,
            walkers: Vec::new(),
            moves: Vec::new(),
            moved: Vec::new(),
        })
    }

    /// Admits a near-field chunk's generated ground and overhang, replacing what the chunk had.
    /// An unchanged chunk keeps its bodies; a chunk returning unchanged reuses its preparation.
    pub fn replace_chunk(&mut self, chunk: ChunkGeometry<'_>) -> Result<(), ProbeError> {
        terrain::check_coordinates(chunk.chunk_x, chunk.chunk_z)?;
        let coord = (chunk.chunk_x, chunk.chunk_z);
        let candidate = PreparedChunk::fingerprint_of(chunk);
        if self
            .resident
            .get(&coord)
            .is_some_and(|resident| resident.prepared.fingerprint == candidate)
        {
            return Ok(());
        }
        let prepared = match self.cache.remove(&coord) {
            Some((_, prepared)) if prepared.fingerprint == candidate => {
                self.prepared_reuses = self.prepared_reuses.saturating_add(1);
                prepared
            }
            _ => {
                let prepared = Arc::new(PreparedChunk::new(chunk)?);
                self.preparations = self.preparations.saturating_add(1);
                prepared
            }
        };
        self.remove_chunk(chunk.chunk_x, chunk.chunk_z);
        let resident = admit(&mut self.world, prepared)?;
        self.resident.insert(coord, resident);
        Ok(())
    }

    /// Removes a chunk that left the near field; its preparation stays cached for a while.
    pub fn remove_chunk(&mut self, chunk_x: i32, chunk_z: i32) {
        let Some(resident) = self.resident.remove(&(chunk_x, chunk_z)) else {
            return;
        };
        self.world.remove_body(resident.ground);
        if let Some(overhang) = resident.overhang {
            self.world.remove_body(overhang);
        }
        self.retired_heightfields = self.retired_heightfields.saturating_add(1);
        self.uses += 1;
        self.cache
            .insert((chunk_x, chunk_z), (self.uses, resident.prepared));
        while self.cache.len() > PREPARED_CACHE_LIMIT {
            let oldest = self
                .cache
                .iter()
                .min_by_key(|(coord, (used, _))| (*used, **coord))
                .map(|(coord, _)| *coord);
            if let Some(coord) = oldest {
                self.cache.remove(&coord);
            }
        }
    }

    pub fn recenter(&mut self, focus: [f64; 3]) -> Result<(), ProbeError> {
        if focus.iter().any(|value| !value.is_finite()) {
            return Err(ProbeError::NonFinitePosition);
        }
        self.focus = V(focus[0] as Real, focus[1] as Real, focus[2] as Real);
        self.reset_workload()
    }

    pub fn step(&mut self) -> Result<ProbeDiagnostics, ProbeError> {
        if self.steps_since_reset >= RESET_STEPS
            || self.retired_heightfields >= COMPACTION_RETIRED_LIMIT
        {
            self.reset_workload()?;
        }

        self.move_characters()?;
        let report = self.world.step(TIMESTEP_SECONDS)?;
        self.step_index = self.step_index.saturating_add(1);
        self.steps_since_reset = self.steps_since_reset.saturating_add(1);

        let dynamic = || {
            self.world
                .bodies()
                .filter(|body| body.mass > 0.0 && !body.external)
        };
        let overhang_meshes = self
            .resident
            .values()
            .filter(|resident| resident.overhang.is_some())
            .count();
        let terrain_triangles = self
            .resident
            .values()
            .map(|resident| {
                resident.prepared.ground_triangles() + resident.prepared.overhang_triangles
            })
            .fold(0u32, u32::saturating_add);
        Ok(ProbeDiagnostics {
            step_index: self.step_index,
            active_chunks: usize_to_u32(self.resident.len()),
            fixed_bodies: usize_to_u32(self.resident.len() + overhang_meshes),
            ground_heightfields: usize_to_u32(self.resident.len()),
            overhang_meshes: usize_to_u32(overhang_meshes),
            terrain_triangles,
            dynamic_bodies: usize_to_u32(dynamic().count()),
            sleeping_bodies: usize_to_u32(dynamic().filter(|body| body.is_sleeping()).count()),
            characters: usize_to_u32(self.walkers.len()),
            grounded_characters: usize_to_u32(
                self.walkers.iter().filter(|walker| walker.grounded).count(),
            ),
            pair_tests: u64_to_u32(report.pair_tests),
            narrow_tests: u64_to_u32(report.narrow_tests),
            contact_points: u64_to_u32(report.contact_points),
            integrated_bodies: u64_to_u32(report.integrated_bodies),
            swept_contacts: u64_to_u32(report.swept_contacts),
            preparations: self.preparations,
            prepared_reuses: self.prepared_reuses,
            compactions: self.compactions,
            retired_heightfields: self.retired_heightfields,
        })
    }

    /// The first terrain surface below `(x, z)` for a vertical ray from `top` down by `depth`.
    pub fn ground_ray(
        &self,
        x: Real,
        z: Real,
        top: Real,
        depth: Real,
    ) -> Result<Option<TerrainHit>, ProbeError> {
        self.terrain_ray(V(x, top, z), V(0.0, -depth, 0.0))
    }

    /// The first terrain surface along a ray.
    pub fn terrain_ray(
        &self,
        origin: V,
        displacement: V,
    ) -> Result<Option<TerrainHit>, ProbeError> {
        let mut hits = Vec::new();
        self.world.cast_ray(
            RayCast::new(origin, displacement),
            QueryFilter::default(),
            &mut hits,
        )?;
        Ok(hits.into_iter().find_map(|hit| {
            let (kind, chunk_x, chunk_z) = decode_shape_key(self.world.body(hit.body)?.key?);
            terrain_kind(kind).then_some(TerrainHit {
                kind,
                chunk_x,
                chunk_z,
                triangle: match hit.feature {
                    RayFeature::HeightfieldTriangle(t) | RayFeature::TriangleMeshTriangle(t) => {
                        Some(t)
                    }
                    _ => None,
                },
                point: [hit.point.0, hit.point.1, hit.point.2],
                normal: [hit.normal.0, hit.normal.1, hit.normal.2],
                fraction: hit.fraction,
            })
        }))
    }

    /// The first terrain surface an upright capsule meets moving by `displacement` from
    /// `centre` (translation only).
    pub fn capsule_sweep(
        &self,
        centre: V,
        displacement: V,
        half_segment: Real,
        radius: Real,
    ) -> Result<Option<TerrainHit>, ProbeError> {
        let mut hits = Vec::new();
        self.world.cast_shape(
            ShapeCast::new(
                QueryPose::new(Shape::capsule(half_segment, radius), centre),
                displacement,
            ),
            QueryFilter::default(),
            &mut hits,
        )?;
        Ok(hits.into_iter().find_map(|hit| {
            let (kind, chunk_x, chunk_z) = decode_shape_key(self.world.body(hit.body)?.key?);
            terrain_kind(kind).then_some(TerrainHit {
                kind,
                chunk_x,
                chunk_z,
                triangle: match hit.feature {
                    Some(RayFeature::HeightfieldTriangle(t))
                    | Some(RayFeature::TriangleMeshTriangle(t)) => Some(t),
                    _ => None,
                },
                point: [hit.target_point.0, hit.target_point.1, hit.target_point.2],
                normal: [hit.normal.0, hit.normal.1, hit.normal.2],
                fraction: hit.fraction,
            })
        }))
    }

    /// Walks a temporary player-sized capsule from `start` (its centre) through Physics
    /// Engine's character controller, one tick per entry of `horizontal` (metres per second
    /// along x and z), with the probe's gravity while airborne. Returns the centre and
    /// grounded state after every tick. The world's other bodies do not step.
    pub fn traverse(
        &mut self,
        start: [Real; 3],
        horizontal: &[[Real; 2]],
    ) -> Result<Vec<TraversalStep>, ProbeError> {
        let key = moving_key(ShapeKind::Character, TRAVERSAL_INDEX);
        let mut body = Body::keyed(
            key,
            Shape::capsule(CHARACTER_HALF_SEGMENT, CHARACTER_RADIUS),
            V(start[0], start[1], start[2]),
            1.0,
        );
        body.external = true;
        let id = self.world.add_body(body)?;
        let walked = self.walk(id, horizontal);
        self.world.remove_body(id);
        walked
    }

    fn walk(
        &mut self,
        id: BodyId,
        horizontal: &[[Real; 2]],
    ) -> Result<Vec<TraversalStep>, ProbeError> {
        let settings = self.world.character_settings();
        self.world.add_character(id, settings)?;
        let dt = TIMESTEP_SECONDS as Real;
        let mut walker = Walker::default();
        let mut path = Vec::with_capacity(horizontal.len());
        for &[vx, vz] in horizontal {
            let dy = walker.vertical(dt);
            self.moves.clear();
            self.moves.push(CharacterMove {
                body: id,
                desired: V(vx * dt, dy, vz * dt),
                exclude: None,
                autostep: None,
            });
            self.world.move_characters(&self.moves, &mut self.moved)?;
            walker.grounded = self.moved[0].grounded;
            let p = self.world.body(id).map_or(V::ZERO, |body| body.position);
            path.push(TraversalStep {
                centre: [p.0, p.1, p.2],
                grounded: walker.grounded,
            });
        }
        Ok(path)
    }

    /// Keys of the resident terrain bodies, in key order.
    pub fn terrain_keys(&self) -> Vec<u64> {
        let mut keys = self
            .world
            .bodies()
            .filter_map(|body| body.key)
            .filter(|&key| terrain_kind(decode_shape_key(key).0))
            .collect::<Vec<_>>();
        keys.sort_unstable();
        keys
    }

    /// Positions of the dynamic bodies and characters, in key order (for determinism checks).
    pub fn moving_positions(&self) -> Vec<(u64, [Real; 3])> {
        let mut positions = self
            .world
            .bodies()
            .filter_map(|body| {
                let key = body.key?;
                (!terrain_kind(decode_shape_key(key).0))
                    .then_some((key, [body.position.0, body.position.1, body.position.2]))
            })
            .collect::<Vec<_>>();
        positions.sort_unstable_by_key(|(key, _)| *key);
        positions
    }

    /// The probe's Physics Engine world, read-only.
    pub fn world(&self) -> &World {
        &self.world
    }

    fn reset_workload(&mut self) -> Result<(), ProbeError> {
        if self.retired_heightfields >= COMPACTION_RETIRED_LIMIT {
            self.compact()?;
        } else {
            for kind in [ShapeKind::Dynamic, ShapeKind::Character] {
                let count = match kind {
                    ShapeKind::Dynamic => DYNAMIC_BODY_COUNT,
                    _ => CHARACTER_COUNT,
                };
                for index in 0..count {
                    if let Some(id) = self.world.body_id(moving_key(kind, index)) {
                        self.world.remove_body(id);
                    }
                }
            }
        }
        self.add_dynamic_bodies()?;
        self.add_characters()?;
        self.steps_since_reset = 0;
        Ok(())
    }

    /// Rebuilds the world from the resident preparations (no preparation runs), releasing the
    /// heightfields the engine retains after removal. Moving bodies are re-added by the caller.
    fn compact(&mut self) -> Result<(), ProbeError> {
        let mut world = new_world()?;
        for resident in self.resident.values_mut() {
            *resident = admit(&mut world, Arc::clone(&resident.prepared))?;
        }
        self.world = world;
        self.retired_heightfields = 0;
        self.compactions = self.compactions.saturating_add(1);
        Ok(())
    }

    fn add_dynamic_bodies(&mut self) -> Result<(), ProbeError> {
        for offset in 0..DYNAMIC_BODY_COUNT {
            let column = (offset % 8) as Real;
            let row = (offset / 8) as Real;
            // Physics Engine gives dynamic spheres and boxes rigid terrain contacts; capsules
            // and wedges would pass through heightfields (see docs/physics-probe.md).
            let sphere = offset % 2 == 1;
            let shape = if sphere {
                Shape::Sphere(0.45)
            } else {
                Shape::Box(V(0.45, 0.45, 0.45))
            };
            let mut body = Body::keyed(
                moving_key(ShapeKind::Dynamic, offset),
                shape,
                V(
                    self.focus.0 + (column - 3.5) * 1.35,
                    self.focus.1 + 6.0 + (offset % 3) as Real * 1.1,
                    self.focus.2 + (row - 2.5) * 1.35,
                ),
                1.0,
            );
            body.velocity = V(
                match offset % 4 {
                    0 => 3.5,
                    1 => -3.5,
                    _ => 0.0,
                },
                0.0,
                match offset % 4 {
                    2 => 2.5,
                    3 => -2.5,
                    _ => 0.0,
                },
            );
            body.friction = 0.7;
            body.restitution = 0.08;
            // Box CCD against meshes is unsupported; spheres sweep terrain and meshes.
            body.ccd = sphere;
            self.world.add_body(body)?;
        }
        Ok(())
    }

    fn add_characters(&mut self) -> Result<(), ProbeError> {
        self.walkers.clear();
        for index in 0..CHARACTER_COUNT {
            let (dx, dz) = heading(index as usize);
            let mut body = Body::keyed(
                moving_key(ShapeKind::Character, index),
                Shape::capsule(CHARACTER_HALF_SEGMENT, CHARACTER_RADIUS),
                V(
                    self.focus.0 + 3.0 * dx,
                    self.focus.1 + 2.0,
                    self.focus.2 + 3.0 * dz,
                ),
                1.0,
            );
            body.external = true;
            let id = self.world.add_body(body)?;
            let settings = self.world.character_settings();
            self.world.add_character(id, settings)?;
            self.walkers.push(Walker::default());
        }
        Ok(())
    }

    /// Walks every character along its heading (turning back every few seconds) under gravity,
    /// through Physics Engine's character controller.
    fn move_characters(&mut self) -> Result<(), ProbeError> {
        let dt = TIMESTEP_SECONDS as Real;
        let leg = self.steps_since_reset / CHARACTER_TURN_STEPS;
        let sign = if leg.is_multiple_of(2) { 1.0 } else { -1.0 };
        self.moves.clear();
        for (index, walker) in self.walkers.iter_mut().enumerate() {
            let Some(body) = self
                .world
                .body_id(moving_key(ShapeKind::Character, index as u32))
            else {
                continue;
            };
            // Walk across the heading, so the four characters cover different ground.
            let (dx, dz) = heading(index);
            let dy = walker.vertical(dt);
            self.moves.push(CharacterMove {
                body,
                desired: V(
                    -dz * CHARACTER_SPEED * sign * dt,
                    dy,
                    dx * CHARACTER_SPEED * sign * dt,
                ),
                exclude: None,
                autostep: None,
            });
        }
        self.world.move_characters(&self.moves, &mut self.moved)?;
        for (walker, result) in self.walkers.iter_mut().zip(&self.moved) {
            walker.grounded = result.grounded;
        }
        Ok(())
    }
}

impl PreparedChunk {
    /// The fingerprint [`PreparedChunk::new`] would record, without preparing anything.
    pub fn fingerprint_of(chunk: ChunkGeometry<'_>) -> u64 {
        terrain::fingerprint(chunk)
    }
}

fn admit(world: &mut World, prepared: Arc<PreparedChunk>) -> Result<Resident, ProbeError> {
    let (x, z) = (prepared.chunk_x, prepared.chunk_z);
    let ground = world.add_prepared_heightfield(
        &prepared.heightfield,
        terrain::terrain_material(),
        Some(shape_key(ShapeKind::Ground, x, z)),
    )?;
    let overhang = match &prepared.overhang {
        Some(mesh) => match world.add_prepared_triangle_mesh(
            mesh,
            V::ZERO,
            terrain::terrain_material(),
            Some(shape_key(ShapeKind::Overhang, x, z)),
        ) {
            Ok(id) => Some(id),
            Err(error) => {
                world.remove_body(ground);
                return Err(error.into());
            }
        },
        None => None,
    };
    Ok(Resident {
        prepared,
        ground,
        overhang,
    })
}

fn new_world() -> Result<World, ProbeError> {
    let config = Config {
        gravity: V(0.0, GRAVITY, 0.0),
        substeps: 2,
        velocity_iterations: 6,
        fixed_position_iterations: 1,
        sleep_speed: 0.15,
        sleep_seconds: 0.75,
        ..Config::default()
    };
    Ok(World::new(config)?)
}

fn moving_key(kind: ShapeKind, index: u32) -> u64 {
    shape_key(kind, 0, index as i32)
}

fn terrain_kind(kind: ShapeKind) -> bool {
    matches!(kind, ShapeKind::Ground | ShapeKind::Overhang)
}

/// Character `index`'s cardinal direction `(x, z)` from the focus: exact on every target.
fn heading(index: usize) -> (Real, Real) {
    [(1.0, 0.0), (0.0, 1.0), (-1.0, 0.0), (0.0, -1.0)][index % 4]
}

fn usize_to_u32(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

fn u64_to_u32(value: u64) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests;
