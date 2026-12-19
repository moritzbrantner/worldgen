//! The meadow's grass as a field of blades (#142): per chunk, the drawn
//! lattice's heights and each grass species' coverage at its vertices, which
//! render-engine's procedural grass (render-engine#298) turns into blades on
//! the GPU. Blades sit on render-engine's own world-space lattice, so the
//! field has no chunk seams, and thin with distance continuously, so it has
//! no bands. The kit's flowers stay patches ([`Species::is_flower`]).
//!
//! The coverage is the share of the ground the blades close over (#168):
//! open meadows and forest floors on deep, moist, gentle ground
//! grow a continuous sward. It thins to clumps under dense crowns (the
//! trees' [`Source::shade`]), on thin dry soil (the drylands' moisture), on
//! steep slopes, on the wet margin at the water's edge and on rock (the high
//! ground worldgen-core colours as rock), and is bare under water, on the wet
//! margin, on the pale rock above 12 m, on steep ground and in the buildings'
//! clearings and on the bare ground of roads, streets and houses (#259). Slow stands of
//! noise open the marginal ground into clumps and clearings but never the
//! full sward. The four species split it by biome (plains grass, the forest
//! floor's and alpine short grass, the drylands' dry grass), and the dry
//! ground beside water grows bank grass instead, as the patches' tall grass
//! does. Tended ground ([`Source::tended`], #255: the gardens round the
//! houses) grows a mown lawn instead of all of these, fading into them as its
//! tending fades. The kit's patches keep their own, sparser ecology, so their
//! placement is unchanged; only their flowers keep off the lawns.

#[cfg(doc)]
use crate::Species;
use crate::{Source, smoothstep, value_noise};

/// Species of a grass field, in coverage order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum FieldSpecies {
    /// Lush grass of the plains.
    Plains = 0,
    /// Short grass of forest floors, tundra and alpine ground.
    Short = 1,
    /// Tall dry grass of the drylands.
    Dry = 2,
    /// Tall lush grass on the banks of water.
    Bank = 3,
    /// A mown lawn on tended ground (#255, render-engine's `GrassSpecies::LAWN`): the gardens
    /// round the houses.
    Lawn = 4,
}

impl FieldSpecies {
    pub const ALL: [Self; SPECIES] = [Self::Plains, Self::Short, Self::Dry, Self::Bank, Self::Lawn];
}

/// How many [`FieldSpecies`] there are: the bytes of a vertex's cover.
pub const SPECIES: usize = 5;

/// Each [`FieldSpecies`]' coverage at a vertex, in their order, 0 none to 255 full density.
pub type Cover = [u8; SPECIES];

/// Share of each biome's grass (`worldgen_core::Biome` order) per species
/// (plains, short, dry): the patches' grasses (`BIOME_GRASSES`) grouped by
/// look.
const BIOME_SPECIES: [[f32; 3]; 5] = [
    [0.92, 0.0, 0.08],
    [0.1, 0.9, 0.0],
    [0.3, 0.0, 0.7],
    [0.0, 0.9, 0.1],
    [0.0, 0.5, 0.5],
];

/// How far from water (metres) dry ground grows bank grass, fading out.
const BANK_METRES: f32 = 6.0;

/// The sward a biome's grass closes into (`worldgen_core::Biome` order) on
/// open, deep, moist and gentle ground (#168): plains and forest floors
/// whole, the tundra's short grass nearly, the drylands' a little less before
/// their dry soil thins it, alpine ground in clumps.
const BIOME_SWARD: [f32; 5] = [1.0, 1.0, 0.85, 0.5, 0.8];

/// Moisture at which the soil starts to dry and thin, and at which it is
/// thinnest (the snapshot's moisture: the drylands lie below -0.2, the
/// forests above 0.12).
const DRY_SOIL: [f32; 2] = [-0.05, -0.45];
/// How much of the sward the thinnest, driest soil takes.
const DRY_THINNING: f32 = 0.55;

/// The normal's y (cos of the slope) at which the grass is gone and at which
/// it is whole: clumps from about 22°, bare beyond about 42°.
const SLOPE: [f32; 2] = [0.74, 0.93];

/// The light under the crowns (1 − shade) below which the grass keeps only
/// [`UNDER_CROWNS`] of its sward, and above which it keeps it all: a deep
/// beech or spruce shade leaves tufts, a light birch or pine one a lush floor.
const CROWN_LIGHT: [f32; 2] = [0.2, 0.7];
/// The share of the sward under the deepest shade.
const UNDER_CROWNS: f32 = 0.35;

/// The ground's wetness at which the grass starts to thin towards the water,
/// and above which the wet margin is bare.
const WET_MARGIN: [f32; 2] = [0.35, 0.85];

/// Heights (m) over which the ground turns to rock (worldgen-core colours
/// the ground above 8 m as rock) and the grass to [`ON_ROCK`] of its sward,
/// tufts on thin soil; and over which those give out to the bare, pale rock
/// above 12 m.
pub(crate) const ROCK_HEIGHT: [f32; 2] = [7.0, 10.0];
const BARE_ROCK_HEIGHT: [f32; 2] = [11.0, 12.5];
/// The share of the sward the rock's thin soil keeps.
const ON_ROCK: f32 = 0.35;

/// The share of the plains grass that turns to short grass where the meadow
/// is in full bloom ([`crate::bloom`]), so its flowers stand above the sward.
const BLOOM_SHORTENS: f32 = 0.85;

/// How deep the stands' noise thins marginal ground: a sward of `s` keeps
/// between `s · (1 − STANDS · (1 − s))` and `s`, so the full sward stays
/// whole and the thinner ground breaks into clumps and clearings.
const STANDS: f32 = 1.0;

/// How much of a vertex's ground the grass closes over, 0 to 1, before the
/// stands and the banks (#168): its biome's sward on deep, moist soil,
/// thinned by dry soil, rock, and what the ground and the crowns leave.
fn sward(source: &Source, vertex: usize) -> f32 {
    let biome = usize::from(source.biomes.get(vertex).copied().unwrap_or(0).min(4));
    let moisture = source.moistures.get(vertex).copied().unwrap_or(0.0);
    let soil = 1.0 - DRY_THINNING * smoothstep(DRY_SOIL[0], DRY_SOIL[1], moisture);
    BIOME_SWARD[biome]
        * soil
        * rock(source, vertex)
        * ground(source, vertex)
        * crowns(source, vertex)
}

/// How much of a vertex's ground a mown lawn closes over where it is tended (#255): whole, as
/// people water and keep it whatever the biome and the soil, but not on rock, steep ground, the
/// wet margin or under the crowns' shade, which take it as they take the wild grass.
fn lawn(source: &Source, vertex: usize) -> f32 {
    rock(source, vertex) * ground(source, vertex) * crowns(source, vertex)
}

/// What rock leaves of any grass at a vertex: 1 below the rock, [`ON_ROCK`] on its thin soil,
/// none on the bare rock above.
fn rock(source: &Source, vertex: usize) -> f32 {
    let height = source.positions.get(vertex * 3 + 1).copied().unwrap_or(0.0);
    (1.0 - (1.0 - ON_ROCK) * smoothstep(ROCK_HEIGHT[0], ROCK_HEIGHT[1], height))
        * (1.0 - smoothstep(BARE_ROCK_HEIGHT[0], BARE_ROCK_HEIGHT[1], height))
}

/// What the slope and the wet margin by the water leave of any grass at a
/// vertex, the banks' included: 1 on gentle, dry ground.
fn ground(source: &Source, vertex: usize) -> f32 {
    let upright = source.normals.get(vertex * 3 + 1).copied().unwrap_or(1.0);
    let wetness = source.wetness.get(vertex).copied().unwrap_or(0.0);
    smoothstep(SLOPE[0], SLOPE[1], upright)
        * (1.0 - smoothstep(WET_MARGIN[0], WET_MARGIN[1], wetness))
}

/// What the crowns' shade leaves of any grass at a vertex: 1 in the open and
/// under light crowns, [`UNDER_CROWNS`] in the deepest shade.
fn crowns(source: &Source, vertex: usize) -> f32 {
    let light = 1.0 - source.shade.get(vertex).copied().unwrap_or(0.0);
    UNDER_CROWNS + (1.0 - UNDER_CROWNS) * smoothstep(CROWN_LIGHT[0], CROWN_LIGHT[1], light)
}

/// One chunk's grass field.
#[derive(Clone, Debug, PartialEq)]
pub struct GrassField {
    /// World x and z of the lattice's first vertex (metres).
    pub origin: [f32; 2],
    /// Side length (metres).
    pub size: f32,
    /// Vertices per side.
    pub samples: u32,
    /// World y of every vertex, row-major along +Z.
    pub heights: Vec<f32>,
    /// Coverage of each [`FieldSpecies`] at every vertex, 0 none to 255 full
    /// density.
    pub coverage: Vec<Cover>,
}

impl GrassField {
    /// The field on a chunk's lattice: the chunk at `coord`, `size` metres
    /// across, with `(resolution + 1)²` vertices at `positions` (x, y, z,
    /// row-major along +Z) and `coverage` ([`grass_cover`]'s) at each. The
    /// browser's WebGPU lane builds it from the snapshot's arrays, as
    /// [`grass_field`] does from the [`Source`].
    pub fn on_lattice(
        coord: [i32; 2],
        size: f32,
        resolution: u32,
        positions: &[f32],
        coverage: Vec<Cover>,
    ) -> Self {
        let side = resolution as usize + 1;
        let heights = (0..side * side)
            .map(|vertex| positions.get(vertex * 3 + 1).copied().unwrap_or(0.0))
            .collect();
        Self {
            origin: [
                coord[0] as f32 * size - size * 0.5,
                coord[1] as f32 * size - size * 0.5,
            ],
            size,
            samples: side as u32,
            heights,
            coverage,
        }
    }

    /// Whether any vertex grows grass.
    pub fn is_empty(&self) -> bool {
        self.coverage.iter().all(|c| c.iter().all(|&v| v == 0))
    }

    /// Bytes of its heights and coverage.
    pub fn bytes(&self) -> usize {
        self.heights.len() * 4 + self.coverage.len() * 4
    }
}

/// The grass field of a chunk: `None` for a chunk too coarse to carry a
/// meadow or with no grass at all. Deterministic for a snapshot; a vertex on
/// a border shared by two chunks gets the same coverage from both.
pub fn grass_field(source: &Source) -> Option<GrassField> {
    if !source.carries_meadow() {
        return None;
    }
    let cover = grass_cover(source);
    grows_field(source, &cover).then(|| {
        GrassField::on_lattice(
            source.coord,
            source.size,
            source.resolution,
            source.positions,
            cover,
        )
    })
}

/// Whether a chunk whose [`grass_cover`] is `cover` grows a grass field
/// ([`grass_field`]): fine enough to carry a meadow, with grass somewhere.
pub fn grows_field(source: &Source, cover: &[Cover]) -> bool {
    source.carries_meadow() && cover.iter().any(|c| c.iter().any(|&v| v > 0))
}

/// Each [`FieldSpecies`]' coverage at every vertex of a chunk's lattice, at
/// any level of detail: what its grass field grows, and what the ground under
/// the grass is tinted by beyond the field's reach, so the grass hands over to
/// the terrain without a line (render-engine's `GrassSpecies::ground_color`).
pub fn grass_cover(source: &Source) -> Vec<Cover> {
    if source.resolution == 0 {
        return Vec::new();
    }
    let side = source.resolution as usize + 1;
    let wet = |vertex: usize| source.water_depths.get(vertex).copied().unwrap_or(0.0) > 0.0;
    // Banks: how much bank a dry vertex is, 1 beside water, fading to 0 at
    // BANK_METRES (counted in lattice steps, so in metres at every level of
    // detail). A vertex on the chunk's border looks along that border only,
    // whose vertices the neighbouring chunk shares, so both give it the same
    // coverage; a corner (shared by four chunks) is never a bank.
    let last = side - 1;
    let step = source.size / source.resolution as f32;
    let reach = (BANK_METRES / step).ceil() as usize;
    let bank = |row: usize, column: usize| -> f32 {
        let span = |at: usize| at.saturating_sub(reach)..=(at + reach).min(last);
        let (rows, columns) = match (row == 0 || row == last, column == 0 || column == last) {
            (true, true) => return 0.0,
            (true, false) => (row..=row, span(column)),
            (false, true) => (span(row), column..=column),
            (false, false) => (span(row), span(column)),
        };
        let nearest = rows
            .flat_map(|r| columns.clone().map(move |c| (r, c)))
            .filter(|&(r, c)| wet(r * side + c))
            .map(|(r, c)| r.abs_diff(row).max(c.abs_diff(column)))
            .min();
        nearest.map_or(0.0, |steps| {
            (1.0 - (steps.max(1) - 1) as f32 * step / BANK_METRES).clamp(0.0, 1.0)
        })
    };
    let mut coverage = Vec::with_capacity(side * side);
    for row in 0..side {
        for column in 0..side {
            let vertex = row * side + column;
            let [x, z] =
                [0, 2].map(|k| source.positions.get(vertex * 3 + k).copied().unwrap_or(0.0));
            // A building's ground grows nothing, banks included (#146), nor
            // the ground under water.
            if source.cleared(x, z) || wet(vertex) {
                coverage.push([0; SPECIES]);
                continue;
            }
            // The stands: a slow noise opens marginal ground into clumps and
            // clearings, and leaves the full sward whole (#168).
            let sward = sward(source, vertex);
            let stands = 1.0 - STANDS * (1.0 - sward) * (1.0 - value_noise(x, z, 9.0, 11));
            let grass = sward * stands;
            let biome = usize::from(source.biomes.get(vertex).copied().unwrap_or(0).min(4));
            let banked = bank(row, column);
            let mut shares = [0.0f32; SPECIES];
            for (share, weight) in shares.iter_mut().zip(BIOME_SPECIES[biome]) {
                *share = grass * weight * (1.0 - banked);
            }
            // Where the meadow blooms, its tall plains grass gives way to a
            // short sward the kit's flower clusters stand above.
            let bloom = crate::bloom(source, vertex) * (1.0 - banked);
            let plains = shares[FieldSpecies::Plains as usize];
            shares[FieldSpecies::Plains as usize] = plains * (1.0 - BLOOM_SHORTENS * bloom);
            shares[FieldSpecies::Short as usize] += plains * BLOOM_SHORTENS * bloom;
            // Banks grow lush, whatever the biome's moisture, in their own
            // stands, from beyond the wet margin.
            shares[FieldSpecies::Bank as usize] = banked
                * (0.45 + 0.4 * value_noise(x, z, 5.0, 14))
                * ground(source, vertex)
                * crowns(source, vertex);
            // Tended ground grows a mown lawn instead of the wild mix, banks included (#255),
            // handing over to the meadow as its tending fades.
            let tended = source.tended_at(vertex);
            if tended > 0.0 {
                for share in &mut shares {
                    *share *= 1.0 - tended;
                }
                shares[FieldSpecies::Lawn as usize] = tended * lawn(source, vertex);
            }
            // Roads and streets are bare, easing into the grass at their edges (#259).
            let kept = 1.0 - source.bare_at(vertex);
            if kept < 1.0 {
                for share in &mut shares {
                    *share *= kept;
                }
            }
            coverage.push(shares.map(|share| (share.clamp(0.0, 1.0) * 255.0).round() as u8));
        }
    }
    coverage
}
