//! The meadow's grass as a field of blades (#142): per chunk, the drawn
//! lattice's heights and each grass species' coverage at its vertices, which
//! render-engine's procedural grass (render-engine#298) turns into blades on
//! the GPU. Blades sit on render-engine's own world-space lattice, so the
//! field has no chunk seams, and thin with distance continuously, so it has
//! no bands. The kit's flowers stay patches ([`Species::is_flower`]).
//!
//! The coverage follows the patches' ecology: [`vertex_coverage`]'s biome,
//! moisture, water and slope, thinned between the same coherent stands. The
//! four species split it by biome (plains grass, the forest floor's and
//! alpine short grass, the drylands' dry grass), and the dry ground beside
//! water grows bank grass instead, as the patches' tall grass does.

#[cfg(doc)]
use crate::Species;
use crate::{Source, smoothstep, value_noise, vertex_coverage};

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
}

impl FieldSpecies {
    pub const ALL: [Self; 4] = [Self::Plains, Self::Short, Self::Dry, Self::Bank];
}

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
    pub coverage: Vec<[u8; 4]>,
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
        coverage: Vec<[u8; 4]>,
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
pub fn grows_field(source: &Source, cover: &[[u8; 4]]) -> bool {
    source.carries_meadow() && cover.iter().any(|c| c.iter().any(|&v| v > 0))
}

/// Each [`FieldSpecies`]' coverage at every vertex of a chunk's lattice, at
/// any level of detail: what its grass field grows, and what the ground under
/// the grass is tinted by beyond the field's reach, so the grass hands over to
/// the terrain without a line (render-engine's `GrassSpecies::ground_color`).
pub fn grass_cover(source: &Source) -> Vec<[u8; 4]> {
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
            // A building's ground grows nothing, banks included (#146).
            if source.cleared(x, z) {
                coverage.push([0; 4]);
                continue;
            }
            // The patches' stands: a slow noise thins the coverage between them.
            let stands = 1.0 - 0.55 * (1.0 - value_noise(x, z, 9.0, 11));
            // The patches' coverage is the share of ground their tufts stand on;
            // blades cover the ground at a higher coverage (render-engine sharpens
            // it around one half into tufts and clearings), so its square root.
            let grass = (vertex_coverage(source, vertex) * stands).sqrt();
            let biome = usize::from(source.biomes.get(vertex).copied().unwrap_or(0).min(4));
            let banked = if wet(vertex) { 0.0 } else { bank(row, column) };
            let mut shares = [0.0f32; 4];
            for (share, weight) in shares.iter_mut().zip(BIOME_SPECIES[biome]) {
                *share = grass * weight * (1.0 - banked);
            }
            // Banks grow lush, whatever the biome's moisture, in their own stands.
            let upright = source.normals.get(vertex * 3 + 1).copied().unwrap_or(1.0);
            shares[FieldSpecies::Bank as usize] = banked
                * (0.45 + 0.4 * value_noise(x, z, 5.0, 14))
                * smoothstep(0.72, 0.86, upright);
            coverage.push(shares.map(|share| (share.clamp(0.0, 1.0) * 255.0).round() as u8));
        }
    }
    coverage
}
