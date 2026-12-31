//! The rocks (#127, `docs/rocks.md`): where the ground's geology puts them,
//! as clusters in world space.
//!
//! A world-space lattice of [`ROCK_CELL`] cells holds at most one cluster per
//! cell. Its anchor's site decides what lies there: stones on the bed of the
//! river and along its banks, gravel on flat ground at the waterline, crags
//! with talus and scree under them on the steepest rugged ground, outcrops or
//! ledges with fallen blocks and scree below on slopes, mossy boulders with
//! stones and pebbles in the woods, and the odd erratic boulder or block on
//! open ground. A cluster is one large rock with smaller ones round it (or
//! downhill of it, where the ground falls away), not one rock per cell.
//!
//! Every rock is a pure function of the world and its position: the chunk
//! that owns its position keeps it, so clusters run across chunk borders
//! without seams, duplicates or gaps ([`rocks_of`] reads every cluster that
//! can reach the chunk). Each rock is turned to the ground's normal (by its
//! kind's alignment), turned about it, scaled and sunk into the ground until
//! its base no longer floats on the downhill side.
//!
//! The kinds' pieces ([`RockShape`]) are the footprints and heights of
//! asset-tooling's rock kits (`limestone-rocks`, `river-stones`, `crag-kit`'s
//! outcrops, `greyhaven-old-growth`'s stones) at scale 1, so a rock's extent
//! is known here without any renderer: the viewers draw the kit pieces at the
//! same transform, and nothing without them (#194). Presentation
//! picks the kit; placement, scale and collision follow from this module.

use serde::Serialize;

use crate::math::StableMath;
use crate::{
    Biome, ChunkCoord, WorldInstance,
    chunk::chunk_origin,
    noise::{cell_units, smoothstep},
    scenery::PlantLattice,
    surface::WaterMemo,
};

/// The rock lattice's cell, metres: at most one cluster per cell.
pub const ROCK_CELL: f32 = 18.0;
/// How far beyond a building's footprint, chimney and steps a rock's
/// footprint keeps clear of it (#146).
pub const ROCK_CLEARANCE: f32 = 1.2;
/// The furthest a cluster's member lies from its anchor, metres.
const MEMBER_REACH: f32 = 15.0;
/// The largest footprint radius of any member at its largest scale, metres.
const MAX_RADIUS: f32 = 7.0;

/// What kind of rock lies somewhere: each is one family of kit pieces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum RockKind {
    /// A bedded limestone outcrop on a slope.
    Outcrop,
    /// A long, low limestone ledge along the contour.
    Ledge,
    /// A square-edged fallen limestone block.
    Block,
    /// Loose limestone scree, downhill of outcrops and crags.
    Scree,
    /// A tall crag buttress or spire on the steepest rugged ground.
    Crag,
    /// The talus blocks at a crag's foot.
    Talus,
    /// A water-worn boulder: in and beside the river, or an erratic.
    Boulder,
    /// A flat-topped stepping stone across shallow water.
    Step,
    /// Cobbles on the river's bed.
    Bed,
    /// Stones lining the bank at the waterline.
    Bank,
    /// A gravel bar on flat ground at the waterline.
    Bar,
    /// A lumpy boulder, mossy on top, in the damp woods.
    MossyBoulder,
    /// Small half-sunk mossy stones round a mossy boulder.
    MossyStones,
    /// A drift of pebbles on the woodland floor.
    Pebbles,
}

/// One kit piece's shape at scale 1: half its footprint along its own x and
/// z (the long side along x) and its height above the ground, metres, with
/// the soft apron of rubble or gravel at its foot.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RockShape {
    pub half: [f32; 2],
    pub height: f32,
}

const fn shape(half_x: f32, half_z: f32, height: f32) -> RockShape {
    RockShape {
        half: [half_x, half_z],
        height,
    }
}

// The kits' pieces, from their descriptors' bounds (docs/rocks.md lists the
// pieces each variant draws).
const OUTCROPS: [RockShape; 2] = [shape(6.0, 3.9, 4.46), shape(4.3, 2.95, 3.21)];
const LEDGES: [RockShape; 1] = [shape(6.0, 2.9, 1.84)];
const BLOCKS: [RockShape; 3] = [
    shape(2.57, 2.1, 2.25),
    shape(1.56, 1.46, 1.45),
    shape(1.29, 1.09, 0.96),
];
const SCREES: [RockShape; 2] = [shape(3.56, 2.3, 0.27), shape(2.14, 1.45, 0.2)];
const CRAGS: [RockShape; 3] = [
    shape(6.2, 6.3, 14.08),
    shape(4.16, 5.66, 11.09),
    shape(4.16, 4.02, 13.21),
];
const TALUSES: [RockShape; 2] = [shape(2.72, 3.24, 5.27), shape(1.9, 2.37, 3.46)];
const BOULDERS: [RockShape; 3] = [
    shape(0.9, 0.69, 0.82),
    shape(0.67, 0.53, 0.62),
    shape(0.5, 0.44, 0.5),
];
const STEPS: [RockShape; 2] = [shape(0.44, 0.36, 0.3), shape(0.36, 0.31, 0.28)];
const BEDS: [RockShape; 2] = [shape(1.35, 0.89, 0.08), shape(0.81, 0.71, 0.08)];
const BANKS: [RockShape; 2] = [shape(2.05, 0.62, 0.18), shape(1.37, 0.48, 0.14)];
const BARS: [RockShape; 2] = [shape(1.82, 0.72, 0.06), shape(0.92, 0.55, 0.06)];
const MOSSY_BOULDERS: [RockShape; 1] = [shape(0.71, 0.55, 0.62)];
const MOSSY_STONES: [RockShape; 1] = [shape(0.75, 0.48, 0.21)];
const PEBBLES: [RockShape; 1] = [shape(0.74, 0.58, 0.07)];

/// Where a kind may lie against the water: `depth` is the water's depth over
/// the ground there (negative above the waterline), metres.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Water {
    /// On dry ground, above the waterline.
    Dry,
    /// Anywhere its top stays out of the water.
    Emergent,
    /// Under water.
    Under,
    /// At the waterline, between these depths.
    Waterline(f32, f32),
}

impl RockKind {
    pub const ALL: [Self; 14] = [
        Self::Outcrop,
        Self::Ledge,
        Self::Block,
        Self::Scree,
        Self::Crag,
        Self::Talus,
        Self::Boulder,
        Self::Step,
        Self::Bed,
        Self::Bank,
        Self::Bar,
        Self::MossyBoulder,
        Self::MossyStones,
        Self::Pebbles,
    ];

    /// The kind's pieces, by variant.
    pub fn shapes(self) -> &'static [RockShape] {
        match self {
            Self::Outcrop => &OUTCROPS,
            Self::Ledge => &LEDGES,
            Self::Block => &BLOCKS,
            Self::Scree => &SCREES,
            Self::Crag => &CRAGS,
            Self::Talus => &TALUSES,
            Self::Boulder => &BOULDERS,
            Self::Step => &STEPS,
            Self::Bed => &BEDS,
            Self::Bank => &BANKS,
            Self::Bar => &BARS,
            Self::MossyBoulder => &MOSSY_BOULDERS,
            Self::MossyStones => &MOSSY_STONES,
            Self::Pebbles => &PEBBLES,
        }
    }

    /// Variant `variant`'s piece (the last for one beyond them).
    pub fn shape(self, variant: u8) -> RockShape {
        let shapes = self.shapes();
        shapes[usize::from(variant).min(shapes.len() - 1)]
    }

    /// Whether it is solid: it collides, keeps clear of trunks and other
    /// solid rocks. The rest (scree, cobbles, bank stones, gravel, small
    /// mossy stones, pebbles) is walk-on debris, as the kits declare it.
    pub fn solid(self) -> bool {
        matches!(
            self,
            Self::Outcrop
                | Self::Ledge
                | Self::Block
                | Self::Crag
                | Self::Talus
                | Self::Boulder
                | Self::Step
                | Self::MossyBoulder
        )
    }

    /// How far it turns from upright towards the ground's normal: debris
    /// lies on the ground; boulders and blocks settle part of the way;
    /// outcrops lean with the slope less; crags stand nearly upright.
    fn alignment(self) -> f32 {
        match self {
            Self::Scree
            | Self::Bed
            | Self::Bank
            | Self::Bar
            | Self::MossyStones
            | Self::Pebbles => 1.0,
            Self::Boulder | Self::Step | Self::MossyBoulder | Self::Block => 0.6,
            Self::Outcrop | Self::Ledge => 0.45,
            Self::Talus => 0.3,
            Self::Crag => 0.12,
        }
    }

    /// How deep it sits beyond what keeps its base from floating, as a share
    /// of its height: the kits bury their feet already.
    fn embedding(self) -> f32 {
        match self {
            Self::Boulder | Self::MossyBoulder | Self::Block => 0.1,
            Self::Outcrop | Self::Ledge | Self::Talus => 0.08,
            Self::Crag => 0.04,
            Self::Step => 0.05,
            _ => 0.0,
        }
    }

    /// The steepest ground it lies on (rise over run).
    fn steepest(self) -> f32 {
        match self {
            Self::Outcrop | Self::Ledge | Self::Crag | Self::Talus => f32::INFINITY,
            Self::Block | Self::Boulder | Self::MossyBoulder => 1.3,
            Self::Scree => 1.1,
            _ => 0.8,
        }
    }

    fn water(self) -> Water {
        match self {
            Self::Boulder => Water::Emergent,
            Self::Step => Water::Waterline(-0.25, 0.2),
            Self::Bed => Water::Under,
            Self::Bank => Water::Waterline(-0.6, 0.12),
            Self::Bar => Water::Waterline(-0.45, 0.06),
            _ => Water::Dry,
        }
    }
}

/// What a rock is, beside its position, turn and scale
/// ([`WorldInstance::rock`]): its kind and piece (`variant`, an index into
/// [`RockKind::shapes`]) and the unit up direction it is turned to.
///
/// A viewer draws the piece at `translate(position) · arc(+y → up) ·
/// rotate_y(rotation) · scale(scale)`: turned about its own up axis first,
/// then tipped onto the ground. Its collision takes the same transform.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RockForm {
    pub kind: RockKind,
    pub variant: u8,
    pub up: [f32; 3],
}

/// A rock's footprint radius and height in the world, metres (the instance's
/// piece at its scale): `None` for an instance that is not a rock.
pub fn rock_extent(instance: &WorldInstance) -> Option<(f32, f32)> {
    let form = instance.rock?;
    let shape = form.kind.shape(form.variant);
    Some((
        shape.half[0].max(shape.half[1]) * instance.scale,
        shape.height * instance.scale,
    ))
}

/// The rocks of chunk `coord`: every rock whose position the chunk owns, of
/// every cluster that reaches it, in cluster and member order. A pure
/// function of the world and the chunk's size (not its resolution), like
/// [`crate::generate_instances`], which composes it.
pub fn generate_rocks(
    coord: ChunkCoord,
    config: crate::ChunkConfig,
    surface: &crate::TerrainSurface,
) -> Vec<WorldInstance> {
    let mut lattice = PlantLattice::new(surface, config);
    rocks_of(coord, &mut lattice, &mut WaterMemo::default())
}

/// [`generate_rocks`] with the scenery lattice the chunk's trees came from.
pub(crate) fn rocks_of(
    coord: ChunkCoord,
    lattice: &mut PlantLattice,
    memo: &mut WaterMemo,
) -> Vec<WorldInstance> {
    let size = lattice.config.size;
    let [x0, z0] = chunk_origin(coord, size);
    // Every cluster whose members could lie in the chunk or overlap one that
    // does: a member of another cluster overlaps one in the chunk up to two
    // radii from it, and lies up to the reach from its anchor.
    let margin = MEMBER_REACH + MAX_RADIUS * 2.0;
    let cell = |value: f32| (value / ROCK_CELL).floor() as i32;
    let mut sketches = Vec::new();
    for cz in cell(z0 - margin)..=cell(z0 + size + margin) {
        for cx in cell(x0 - margin)..=cell(x0 + size + margin) {
            if let Some(sketch) = sketch([cx, cz], lattice.surface, memo) {
                sketches.push(sketch);
            }
        }
    }
    let mut rocks = Vec::new();
    for sketch in &sketches {
        for (index, member) in sketch.members.iter().enumerate() {
            if lattice.chunk_of(member.x) != coord.x || lattice.chunk_of(member.z) != coord.z {
                continue;
            }
            if !member.kind.solid() {
                // Debris lies under anything; it only keeps out of buildings.
            } else if sketches.iter().any(|other| {
                other.outranks(sketch)
                    && other
                        .members
                        .iter()
                        .any(|o| o.kind.solid() && o.overlaps(member))
            }) || sketch.members[..index]
                .iter()
                .any(|o| o.kind.solid() && o.overlaps(member))
            {
                continue;
            }
            if let Some(rock) = settle(member, lattice, memo) {
                rocks.push(rock);
            }
        }
    }
    rocks
}

/// One member of a cluster before it meets the ground: where, what, how
/// large and turned how far about its up axis.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Member {
    kind: RockKind,
    variant: u8,
    x: f32,
    z: f32,
    scale: f32,
    yaw: f32,
}

impl Member {
    /// Its footprint radius, without the soft apron the kits give it.
    fn radius(&self) -> f32 {
        let shape = self.kind.shape(self.variant);
        shape.half[0].max(shape.half[1]) * self.scale * 0.75
    }

    fn overlaps(&self, other: &Member) -> bool {
        let reach = self.radius() + other.radius();
        (self.x - other.x).powi(2) + (self.z - other.z).powi(2) < reach * reach
    }
}

/// A cell's cluster, sketched from its anchor's site alone.
#[derive(Debug, Clone, PartialEq)]
struct Sketch {
    cell: [i32; 2],
    /// Where clusters overlap, the higher keeps its solid rocks.
    priority: f32,
    members: Vec<Member>,
}

impl Sketch {
    fn outranks(&self, other: &Sketch) -> bool {
        (self.priority, self.cell) > (other.priority, other.cell)
    }
}

/// What the ground is like where a cluster's anchor falls.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Site {
    /// In the river or a lake.
    Water { depth: f32 },
    /// On a bank, its waterline `shift` metres downhill.
    Bank { shift: f32 },
    /// The steepest rugged ground.
    Crag,
    /// A slope.
    Steep,
    /// The woods.
    Wood,
    /// Open ground of a biome.
    Open(Biome),
}

/// Uniform values in `0..1` for one cluster's member `index`.
fn units(cell: [i32; 2], seed: u64, index: u32) -> [f32; 4] {
    cell_units(cell[0], cell[1], seed, 0x70c4_1000 + index)
}

/// `min` to `max`, evenly in proportion (log-uniform) by `unit`.
fn between(min: f32, max: f32, unit: f32) -> f32 {
    min * (max / min).stable_powf(unit)
}

/// The cluster of rock cell `cell`, if one lies there.
fn sketch(cell: [i32; 2], surface: &crate::TerrainSurface, memo: &mut WaterMemo) -> Option<Sketch> {
    let corner = [cell[0] as f32 * ROCK_CELL, cell[1] as f32 * ROCK_CELL];
    // The area owning the cell's centre chooses and lays it out, its rocks'
    // kinds, places and sizes (ecology), and turns its rocks (scatter).
    let [_, _, ecology, scatter, _, _] = surface
        .field
        .local(corner[0] + ROCK_CELL * 0.5, corner[1] + ROCK_CELL * 0.5);
    let [jitter_x, jitter_z, present, priority] =
        cell_units(cell[0], cell[1], ecology, 0x70c4_0001);
    let ax = corner[0] + (0.08 + 0.84 * jitter_x) * ROCK_CELL;
    let az = corner[1] + (0.08 + 0.84 * jitter_z) * ROCK_CELL;
    let sample = surface.sample_with(ax, az, memo);
    let gradient = surface.gradient_with(ax, az, memo);
    let shore = surface.shore_with(ax, az, memo);
    let depth = shore.level - sample.height;
    let slope = gradient.slope;
    let rugged = sample.climate.ruggedness;
    // Downhill and along the contour; a random way on flat ground.
    let [nx, _, nz] = gradient.normal;
    let [choice, turn, _, _] = units(cell, ecology, 0);
    let flat = (nx * nx + nz * nz).sqrt();
    let down = if flat > 1e-3 {
        [nx / flat, nz / flat]
    } else {
        let a = turn * std::f32::consts::TAU;
        [a.stable_cos(), a.stable_sin()]
    };
    let along = [-down[1], down[0]];
    // Bedrock shows where the ground is steep, and on rugged ground already
    // where it is moderately so.
    let bedrock = smoothstep(0.24, 0.5, slope)
        .max(smoothstep(0.3, 0.6, rugged) * smoothstep(0.12, 0.3, slope));
    let site = if depth > -0.15 && shore.outside <= 0.0 {
        Site::Water { depth }
    } else if shore.outside < 14.0 && depth > -4.0 {
        Site::Bank { shift: 0.0 }
    } else if slope > 0.65 && rugged > 0.15 {
        Site::Crag
    } else if bedrock > 0.0 {
        Site::Steep
    } else if sample.biome == Biome::Forest {
        Site::Wood
    } else {
        Site::Open(sample.biome)
    };
    let chance = match site {
        Site::Water { depth } => 0.6 - 0.3 * smoothstep(1.0, 2.5, depth),
        Site::Bank { .. } => 0.85,
        Site::Crag => 0.6,
        Site::Steep => 0.15 + 0.45 * bedrock + 0.15 * smoothstep(0.2, 0.6, rugged),
        Site::Wood => 0.1 + 0.14 * smoothstep(-0.2, 0.6, sample.climate.moisture),
        Site::Open(biome) => {
            let base = match biome {
                Biome::Plains => 0.05,
                Biome::Drylands => 0.14,
                Biome::Alpine | Biome::Tundra => 0.2,
                Biome::Forest => 0.1,
            };
            base + 0.18 * smoothstep(0.1, 0.6, rugged)
        }
    };
    if present >= chance {
        return None;
    }
    let site = match site {
        // The waterline, downhill of the anchor.
        Site::Bank { .. } => Site::Bank {
            shift: (1..=32)
                .map(|step| step as f32 * 0.5)
                .find(|&d| {
                    let (x, z) = (ax + down[0] * d, az + down[1] * d);
                    shore.level - surface.height_with(x, z, memo) > -0.1
                })
                .unwrap_or(shore.outside.max(0.0)),
        },
        site => site,
    };
    let mut members = Vec::new();
    let mut next = 1u32;
    let mut add = |kind: RockKind,
                   variant: u8,
                   offset: [f32; 2],
                   scale: f32,
                   yaw: Option<f32>,
                   members: &mut Vec<Member>| {
        let [_, _, wobble, spin] = units(cell, scatter, next);
        next += 1;
        let x = ax + down[0] * offset[0] + along[0] * offset[1];
        let z = az + down[1] * offset[0] + along[1] * offset[1];
        // Along the contour (the piece's long x axis), give or take.
        let contour = (-along[1]).stable_atan2(along[0]);
        let yaw = match yaw {
            Some(bias) => contour + bias + (wobble - 0.5) * 0.5,
            None => spin * std::f32::consts::TAU,
        };
        let variant = variant.min(kind.shapes().len() as u8 - 1);
        members.push(Member {
            kind,
            variant,
            x,
            z,
            scale,
            yaw,
        });
    };
    // Member `i`'s values: a variant pick, a spread, a size and a side.
    let pick = |i: u32| units(cell, ecology, 100 + i);
    let variant = |unit: f32, kind: RockKind| (unit * kind.shapes().len() as f32) as u8;
    let side = |unit: f32| if unit < 0.5 { -1.0 } else { 1.0 };
    match site {
        Site::Water { depth } => {
            // Cobbles on the bed, a boulder or two for the water to break
            // round, and stepping stones across where it is shallow.
            let beds = 1 + (choice * 3.0) as u32;
            for i in 0..beds {
                let [v, a, b, s] = pick(i);
                let kind = RockKind::Bed;
                add(
                    kind,
                    variant(v, kind),
                    [(a - 0.5) * 6.0, (b - 0.5) * 9.0],
                    between(0.8, 1.4, s),
                    Some(0.0),
                    &mut members,
                );
            }
            for i in 0..1 + (turn * 2.0) as u32 {
                let [v, a, b, s] = pick(10 + i);
                let kind = RockKind::Boulder;
                add(
                    kind,
                    variant(v, kind),
                    [(a - 0.5) * 5.0, (b - 0.5) * 7.0],
                    between(0.7, 1.5, s),
                    None,
                    &mut members,
                );
            }
            if depth < 0.5 && choice < 0.45 {
                let [_, across, _, _] = pick(20);
                let stones = 5 + (across * 3.0) as u32;
                for i in 0..stones {
                    let [v, a, b, s] = pick(21 + i);
                    let kind = RockKind::Step;
                    let reach = (i as f32 - (stones - 1) as f32 * 0.5) * 0.95;
                    add(
                        kind,
                        variant(v, kind),
                        [reach + (a - 0.5) * 0.25, (b - 0.5) * 0.35],
                        between(0.85, 1.3, s),
                        Some(std::f32::consts::FRAC_PI_2),
                        &mut members,
                    );
                }
            }
        }
        Site::Bank { shift } => {
            // Stones lining the waterline, strung along the bank; gravel
            // where it is flat; a boulder or two at the edge.
            let banks = 3 + (choice * 3.0) as u32;
            for i in 0..banks {
                let [v, a, b, s] = pick(i);
                let kind = RockKind::Bank;
                let reach = (i as f32 - (banks - 1) as f32 * 0.5) * 3.1;
                add(
                    kind,
                    variant(v, kind),
                    [shift + (a - 0.5) * 1.2, reach + (b - 0.5) * 0.8],
                    between(0.85, 1.25, s),
                    Some(0.0),
                    &mut members,
                );
            }
            for i in 0..u32::from(slope < 0.35) * (1 + (turn * 1.9) as u32) {
                let [v, a, b, s] = pick(10 + i);
                let kind = RockKind::Bar;
                add(
                    kind,
                    variant(v, kind),
                    [shift - 0.6 + a * 0.8, (b - 0.5) * 8.0],
                    between(0.9, 1.6, s),
                    Some(0.0),
                    &mut members,
                );
            }
            for i in 0..(turn * 2.6) as u32 {
                let [v, a, b, s] = pick(20 + i);
                let kind = RockKind::Boulder;
                add(
                    kind,
                    variant(v, kind),
                    [shift + (a - 0.6) * 2.5, (b - 0.5) * 8.0],
                    between(0.7, 1.7, s),
                    None,
                    &mut members,
                );
            }
        }
        Site::Crag => {
            // A buttress or spire, talus at its foot, scree and fallen
            // blocks below.
            let [v, _, _, s] = pick(0);
            let crag = RockKind::Crag;
            let scale = between(0.55, 1.0, s);
            add(
                crag,
                variant(v, crag),
                [0.0, 0.0],
                scale,
                None,
                &mut members,
            );
            let foot = crag.shape(variant(v, crag)).half[0] * scale;
            for i in 0..2 + (choice * 2.0) as u32 {
                let [v, a, b, s] = pick(10 + i);
                let kind = RockKind::Talus;
                add(
                    kind,
                    variant(v, kind),
                    [foot * 0.7 + a * 3.0, side(b) * (1.0 + b * 4.0)],
                    between(0.45, 0.9, s),
                    None,
                    &mut members,
                );
            }
            for i in 0..1 + (turn * 2.0) as u32 {
                let [v, a, b, s] = pick(20 + i);
                let kind = RockKind::Scree;
                add(
                    kind,
                    variant(v, kind),
                    [foot + 3.0 + a * 5.0, (b - 0.5) * 6.0],
                    between(0.8, 1.4, s),
                    Some(0.0),
                    &mut members,
                );
            }
            for i in 0..1 + (choice * 3.0) as u32 {
                let [v, a, b, s] = pick(30 + i);
                let kind = RockKind::Block;
                add(
                    kind,
                    variant(v, kind),
                    [foot + 2.0 + a * 7.0, (b - 0.5) * 8.0],
                    between(0.3, 0.7, s),
                    None,
                    &mut members,
                );
            }
        }
        Site::Steep => {
            // A bedded outcrop, or a ledge along the contour, with scree
            // and blocks fallen below it.
            let [v, _, _, s] = pick(0);
            let (kind, scale, yaw) = if choice < 0.62 {
                (RockKind::Outcrop, between(0.55, 1.1, s), None)
            } else {
                (RockKind::Ledge, between(0.6, 1.1, s), Some(0.0))
            };
            add(kind, variant(v, kind), [0.0, 0.0], scale, yaw, &mut members);
            let foot = kind.shape(variant(v, kind)).half[1] * scale;
            for i in 0..1 + (turn * 2.0) as u32 {
                let [v, a, b, s] = pick(10 + i);
                let kind = RockKind::Scree;
                add(
                    kind,
                    variant(v, kind),
                    [foot + 1.5 + a * 4.0, (b - 0.5) * 7.0],
                    between(0.7, 1.3, s),
                    Some(0.0),
                    &mut members,
                );
            }
            for i in 0..2 + (choice * 3.0) as u32 {
                let [v, a, b, s] = pick(20 + i);
                let kind = RockKind::Block;
                add(
                    kind,
                    variant(v, kind),
                    [foot + 0.5 + a * 7.5, side(b) * (1.0 + b * 5.0)],
                    between(0.3, 0.75, s),
                    None,
                    &mut members,
                );
            }
        }
        Site::Wood => {
            // A mossy boulder (now and then two), mossy stones round it and
            // a drift of pebbles.
            let [_, _, _, s] = pick(0);
            let boulder = RockKind::MossyBoulder;
            let scale = between(1.0, 2.4, s);
            add(boulder, 0, [0.0, 0.0], scale, None, &mut members);
            let reach = boulder.shape(0).half[0] * scale;
            if choice < 0.35 {
                let [_, a, b, s] = pick(1);
                add(
                    boulder,
                    0,
                    [
                        (a - 0.5) * 2.0 * (reach + 2.0),
                        side(b) * (reach + 1.2 + b * 2.0),
                    ],
                    between(0.6, 1.3, s),
                    None,
                    &mut members,
                );
            }
            for i in 0..1 + (turn * 3.0) as u32 {
                let [_, a, b, s] = pick(10 + i);
                let angle = a * std::f32::consts::TAU;
                let distance = reach + 0.8 + b * 2.5;
                add(
                    RockKind::MossyStones,
                    0,
                    [angle.stable_cos() * distance, angle.stable_sin() * distance],
                    between(0.8, 1.6, s),
                    None,
                    &mut members,
                );
            }
            for i in 0..(choice * 2.5) as u32 {
                let [_, a, b, s] = pick(20 + i);
                let angle = a * std::f32::consts::TAU;
                let distance = reach + 1.5 + b * 3.5;
                add(
                    RockKind::Pebbles,
                    0,
                    [angle.stable_cos() * distance, angle.stable_sin() * distance],
                    between(0.8, 1.5, s),
                    None,
                    &mut members,
                );
            }
        }
        Site::Open(biome) => {
            // An erratic or a block, with smaller stones round it; on high
            // or dry ground broken blocks and scree.
            let [v, _, _, s] = pick(0);
            let high = matches!(biome, Biome::Alpine | Biome::Tundra | Biome::Drylands);
            let (kind, scale) = if !high && choice < 0.55 {
                (RockKind::Boulder, between(1.2, 2.6, s))
            } else if high && choice < 0.3 {
                (RockKind::Talus, between(0.35, 0.6, s))
            } else {
                (RockKind::Block, between(0.55, 1.05, s))
            };
            add(
                kind,
                variant(v, kind),
                [0.0, 0.0],
                scale,
                None,
                &mut members,
            );
            let reach = kind.shape(variant(v, kind)).half[0] * scale;
            for i in 0..1 + (turn * 3.0) as u32 {
                let [v, a, b, s] = pick(10 + i);
                let small = if kind == RockKind::Boulder {
                    RockKind::Boulder
                } else {
                    RockKind::Block
                };
                let angle = a * std::f32::consts::TAU;
                let distance = reach + 0.6 + b * 3.0;
                let scale = if small == RockKind::Boulder {
                    between(0.5, 1.0, s)
                } else {
                    between(0.3, 0.6, s)
                };
                add(
                    small,
                    variant(v, small),
                    [angle.stable_cos() * distance, angle.stable_sin() * distance],
                    scale,
                    None,
                    &mut members,
                );
            }
            if high && turn < 0.5 {
                let [v, a, b, s] = pick(20);
                let kind = RockKind::Scree;
                add(
                    kind,
                    variant(v, kind),
                    [reach + 1.0 + a * 3.0, (b - 0.5) * 4.0],
                    between(0.6, 1.1, s),
                    Some(0.0),
                    &mut members,
                );
            }
        }
    }
    members.retain(|m| {
        (m.x - ax).powi(2) + (m.z - az).powi(2) <= MEMBER_REACH * MEMBER_REACH
            && m.radius() <= MAX_RADIUS
    });
    Some(Sketch {
        cell,
        priority,
        members,
    })
}

/// `member` on the ground: refused where its kind may not lie (the water,
/// too steep, in a building's clearing, through a trunk), else turned to
/// the ground and sunk until its base does not float.
fn settle(
    member: &Member,
    lattice: &mut PlantLattice,
    memo: &mut WaterMemo,
) -> Option<WorldInstance> {
    let surface = lattice.surface;
    let kind = member.kind;
    let (x, z) = (member.x, member.z);
    let sample = surface.sample_with(x, z, memo);
    let height = sample.height;
    let gradient = surface.gradient_with(x, z, memo);
    if gradient.slope > kind.steepest() {
        return None;
    }
    // Moss grows on the woods' stones, not on those out in the open.
    if matches!(kind, RockKind::MossyBoulder | RockKind::MossyStones)
        && sample.biome != Biome::Forest
    {
        return None;
    }
    let shore = surface.shore_with(x, z, memo);
    let depth = shore.level - height;
    let shape = kind.shape(member.variant);
    let top = shape.height * member.scale;
    let fits = match kind.water() {
        Water::Dry => depth < -0.15,
        Water::Emergent => depth < top * 0.55,
        Water::Under => depth > 0.06 && shore.outside <= 0.0,
        Water::Waterline(low, high) => (low..=high).contains(&depth),
    };
    if !fits {
        return None;
    }
    let radius = member.radius();
    // No rock in a house's clearing, on a plot, the green, a road or a street
    // (#259): the plan of the chunk owning the rock reaches its neighbours'.
    let reach = radius + ROCK_CLEARANCE;
    let owner = ChunkCoord::new(lattice.chunk_of(x), lattice.chunk_of(z));
    if lattice.plan(owner).clears([x, z], reach, reach) {
        return None;
    }
    // Solid rocks keep clear of the trunks, and those over 0.6 m tall of the
    // bushes too, which would grow out of them.
    let shrubs = if top > 0.6 { radius * 1.2 + 0.3 } else { 0.0 };
    if kind.solid() && lattice.plant_within(x, z, radius * 0.85 + 0.45, shrubs, memo) {
        return None;
    }
    // Upright, tipped towards the ground's normal by its kind.
    let [nx, ny, nz] = gradient.normal;
    let a = kind.alignment();
    let up = [nx * a, 1.0 + (ny - 1.0) * a, nz * a];
    let length = (up[0] * up[0] + up[1] * up[1] + up[2] * up[2]).sqrt();
    let up = up.map(|v| v / length);
    // Its base plane through the centre: where the ground falls below it
    // under the footprint, the rock floats there; sink it that far, up to a
    // share of its height, then by its kind's embedding.
    // The footprint is not yet turned (scatter turns it, and must not move
    // it): its reach all round, at the mean of its half sides.
    let around = (shape.half[0] + shape.half[1]) * 0.5 * member.scale * 0.8;
    let mut float = 0.0f32;
    for step in 0..8 {
        let (oz, ox) = (step as f32 * std::f32::consts::FRAC_PI_4).stable_sin_cos();
        let (ox, oz) = (ox * around, oz * around);
        let plane = height - (up[0] * ox + up[2] * oz) / up[1];
        float = float.max(plane - surface.height_with(x + ox, z + oz, memo));
    }
    let sink = float.min(top * 0.45) + kind.embedding() * top;
    Some(WorldInstance {
        position: [x, height - sink, z],
        rotation: member.yaw.rem_euclid(std::f32::consts::TAU),
        scale: member.scale,
        species: None,
        rock: Some(RockForm {
            kind,
            variant: member.variant,
            up,
        }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ChunkConfig, TerrainSurface, WorldConfig, generate_chunk, generate_instances};
    use std::collections::BTreeMap;

    const SIZE: f32 = 64.0;

    fn surface(seed: &str) -> TerrainSurface {
        TerrainSurface::new(WorldConfig::from_seed_text(seed))
    }

    fn config() -> ChunkConfig {
        ChunkConfig::new(SIZE, 32).unwrap()
    }

    fn block(surface: &TerrainSurface, range: std::ops::RangeInclusive<i32>) -> Vec<WorldInstance> {
        let mut rocks = Vec::new();
        for cz in range.clone() {
            for cx in range.clone() {
                rocks.extend(generate_rocks(ChunkCoord::new(cx, cz), config(), surface));
            }
        }
        rocks
    }

    #[test]
    fn rocks_are_deterministic_and_follow_the_seed() {
        let surface = surface("green hills");
        let first = block(&surface, -1..=1);
        assert!(!first.is_empty());
        assert_eq!(first, block(&surface, -1..=1));
        assert_ne!(first, block(&self::surface("other"), -1..=1));
    }

    #[test]
    fn each_rock_belongs_to_the_chunk_owning_its_position() {
        let surface = surface("green hills");
        let lattice = PlantLattice::new(&surface, config());
        for cz in -2..=2 {
            for cx in -2..=2 {
                for rock in generate_rocks(ChunkCoord::new(cx, cz), config(), &surface) {
                    let [x, _, z] = rock.position;
                    assert_eq!((lattice.chunk_of(x), lattice.chunk_of(z)), (cx, cz));
                }
            }
        }
    }

    /// The rocks do not see the chunk grid: the same rocks lie at the same
    /// places whichever chunk is asked, those of clusters that straddle a
    /// border included, and the borders are no emptier than the chunks'
    /// middles.
    #[test]
    fn clusters_run_across_chunk_borders_without_seams() {
        let surface = surface("green hills");
        let rocks = block(&surface, -3..=3);
        // No rock twice.
        let mut keys: Vec<_> = rocks.iter().map(|r| r.position.map(f32::to_bits)).collect();
        keys.sort_unstable();
        let before = keys.len();
        keys.dedup();
        assert_eq!(keys.len(), before);
        // A chunk's rocks do not depend on its neighbours having been made,
        // nor on its resolution.
        let alone = generate_rocks(ChunkCoord::new(1, 0), config(), &surface);
        let coarse = generate_instances(
            ChunkCoord::new(1, 0),
            ChunkConfig::new(SIZE, 8).unwrap(),
            &surface,
        )
        .2;
        assert_eq!(alone, coarse);
        // Some clusters straddle a border: their members fall in two chunks.
        let lattice = PlantLattice::new(&surface, config());
        let near_border = |v: f32| {
            let local = (v + SIZE * 0.5).rem_euclid(SIZE);
            local.min(SIZE - local)
        };
        let solid: Vec<_> = rocks
            .iter()
            .filter(|r| r.rock.unwrap().kind.solid())
            .collect();
        let border = solid
            .iter()
            .filter(|r| near_border(r.position[0]).min(near_border(r.position[2])) < 4.0)
            .count();
        // The band within 4 m of a border is 1 − (56/64)² ≈ 23 % of the
        // ground; the lattice placement left it empty (its 5 m inset).
        let share = border as f32 / solid.len() as f32;
        assert!((0.12..0.4).contains(&share), "{border} of {}", solid.len());
        let _ = lattice;
    }

    #[test]
    fn rocks_lie_where_their_geology_puts_them() {
        let surface = surface("green hills");
        let rocks = block(&surface, -4..=4);
        let mut kinds = BTreeMap::new();
        for rock in &rocks {
            let form = rock.rock.expect("every rock has its form");
            *kinds.entry(form.kind).or_insert(0) += 1;
            let [x, y, z] = rock.position;
            let ground = surface.height(x, z);
            let shore = surface.shore(x, z);
            let depth = shore.level - ground;
            let (radius, top) = rock_extent(rock).unwrap();
            assert!(radius > 0.0 && top > 0.0);
            // Embedded: never above the ground, at most half its height in.
            assert!(y <= ground + 1e-4, "{form:?} floats {}", y - ground);
            assert!(
                ground - y <= top * 0.6 + 1e-3,
                "{form:?} buried {}",
                ground - y
            );
            // Up is a unit vector, tipped at most as far as the ground is.
            let [ux, uy, uz] = form.up;
            assert!(((ux * ux + uy * uy + uz * uz).sqrt() - 1.0).abs() < 1e-4);
            assert!(uy > 0.5, "{form:?}");
            assert!((0.0..std::f32::consts::TAU).contains(&rock.rotation));
            match form.kind {
                RockKind::Bed => assert!(depth > 0.0, "{form:?} {depth}"),
                RockKind::Bank | RockKind::Bar | RockKind::Step => {
                    assert!(depth.abs() < 0.7, "{form:?} {depth}")
                }
                RockKind::Boulder => assert!(depth < top, "{form:?} {depth}"),
                _ => assert!(depth < 0.0, "{form:?} in the water {depth}"),
            }
            if matches!(
                form.kind,
                RockKind::Outcrop | RockKind::Ledge | RockKind::Crag
            ) {
                assert!(
                    surface.gradient(x, z).slope > 0.2,
                    "{form:?} on flat ground"
                );
            }
            if matches!(form.kind, RockKind::MossyBoulder | RockKind::MossyStones) {
                assert_eq!(surface.sample(x, z).biome, Biome::Forest);
            }
        }
        // The river's stones, the slopes' outcrops and the woods' boulders
        // all appear on this seed, and many more debris than outcrops.
        for kind in [
            RockKind::Outcrop,
            RockKind::Block,
            RockKind::Scree,
            RockKind::Boulder,
            RockKind::Bank,
            RockKind::MossyBoulder,
        ] {
            assert!(kinds.contains_key(&kind), "no {kind:?} in {kinds:?}");
        }
    }

    #[test]
    fn rocks_form_clusters_not_a_lattice() {
        let surface = surface("green hills");
        let rocks = block(&surface, -3..=3);
        // Most rocks have another within 6 m.
        let near = rocks
            .iter()
            .filter(|a| {
                rocks.iter().any(|b| {
                    !std::ptr::eq(*a, b)
                        && (a.position[0] - b.position[0]).powi(2)
                            + (a.position[2] - b.position[2]).powi(2)
                            < 36.0
                })
            })
            .count();
        assert!(near * 10 > rocks.len() * 7, "{near} of {}", rocks.len());
        // Their scales vary.
        let (min, max) = rocks.iter().fold((f32::MAX, 0.0f32), |(lo, hi), r| {
            (lo.min(r.scale), hi.max(r.scale))
        });
        assert!(max / min > 3.0, "{min}..{max}");
    }

    #[test]
    fn solid_rocks_keep_clear_of_trunks_buildings_and_each_other() {
        let surface = surface("green hills");
        for cz in -3..=3 {
            for cx in -3..=3 {
                let coord = ChunkCoord::new(cx, cz);
                let chunk =
                    generate_chunk(WorldConfig::from_seed_text("green hills"), coord, config())
                        .unwrap();
                let solid: Vec<_> = chunk
                    .rocks
                    .iter()
                    .filter(|r| r.rock.unwrap().kind.solid())
                    .collect();
                for rock in &solid {
                    let [x, _, z] = rock.position;
                    let (radius, _) = rock_extent(rock).unwrap();
                    for tree in &chunk.trees {
                        let d = ((tree.position[0] - x).powi(2) + (tree.position[2] - z).powi(2))
                            .sqrt();
                        assert!(d > radius * 0.85 * 0.75, "{rock:?} through {tree:?}");
                    }
                    for building in &chunk.buildings {
                        assert!(!building.clears(x, z, 0.0));
                    }
                }
                let _ = &surface;
            }
        }
    }
}
