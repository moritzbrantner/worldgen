//! Grass Lab's meadow (#78, #125): a renderer-owned visual expansion of a
//! chunk snapshot into patches of asset-tooling's `greyhaven-meadow` kit
//! (grass, dry grass, clumps, tall grass and flowers). Generation stays in
//! `worldgen-core`; this only reads the snapshot's drawn surface and its
//! ecological fields (biome, moisture, water depth, normal). Grass is
//! presentation only: it has no colliders and never feeds back into
//! generation, collision or the runtime.
//!
//! The rules are Grass Lab's `meadowBlades.ts`, moved here so the native
//! viewer and both browser lanes draw the same patches:
//!
//! - **Stable identities.** Candidates sit on a world-space grid of
//!   [`CELL`]-metre cells. A cell's jitter, rank, yaw, scale and species are
//!   hashed from its global integer index ([`cell_hash`]), so a patch is the
//!   same whatever chunk LOD or build order produced it, and every cell
//!   belongs to exactly one chunk.
//! - **Coverage from the snapshot.** The biome (plains full, forest floor,
//!   tundra, drylands, alpine progressively sparser), scaled by moisture,
//!   zero under water and thinning above about 35° of slope, interpolated
//!   across each lattice cell and modulated by a slow world-space patch
//!   noise, so meadows come in coherent stands with gaps between them.
//! - **Nested density.** A candidate exists where its rank `r` is below its
//!   coverage; its local rank is `u = r / coverage`. A quality level and a
//!   distance band keep the patches with `u` below their fraction, so lower
//!   densities and thinner bands are subsets of denser ones, never different
//!   patches.
//! - **Terrain-following.** A patch's root is the drawn mesh's height: the
//!   chunk's own lattice split along the same `b`–`c` diagonal as its
//!   triangles. The patch is sheared, not tilted, onto that triangle's plane,
//!   so its cards stay upright and its feet stay on the ground.
//! - **Species.** Tall grass stands on banks next to water, dry grass in the
//!   drylands and tundra, clumps in forests and on alpine ground, short grass
//!   and flower clusters in the plains. Flowers gather where the meadow
//!   blooms ([`bloom`]): in slow patches of the open plains, more at forest
//!   edges and round houses, never in forests, water or on rock; there the
//!   grass field's sward is short, so they stand above it.

pub mod field;

/// Candidate cell side, metres: about two candidates per m². A kit patch
/// covers 0.4–1.2 m², so full density overlaps patches, and the coverage and
/// the stands still leave gaps.
pub const CELL: f32 = 0.7;
/// Side of a drawing tile, metres. Tiles are world-aligned and chunks (64 m,
/// origins on a 16 m grid) hold whole tiles. A tile chooses its density and
/// LOD as one.
pub const TILE: f32 = 16.0;
/// Chunks with a coarser lattice than this (metres between vertices) get no
/// meadow: they lie beyond every quality's coverage.
pub const MAX_LATTICE_STEP: f32 = 4.0;
/// Fractions of the patches kept in the mid and far fields (Grass Lab's).
pub const MID_FRACTION: f32 = 0.45;
pub const FAR_FRACTION: f32 = 0.18;
/// The kit's own draw limit (`maxDistance` in its descriptor), metres.
pub const KIT_MAX_DISTANCE: f32 = 60.0;
/// The kit's asset-tooling release.
pub const KIT: &str = "greyhaven-meadow";
/// The kit's LOD variants, full detail first.
pub const VARIANTS: [&str; 2] = ["default", "lod1"];
/// Floats per packed patch ([`Patch::pack`]).
pub const PATCH_FLOATS: usize = 10;
/// Height above its highest root a tile's box reaches: the tallest piece
/// (0.88 m) at the largest scale (1.25).
pub const TILE_HEADROOM: f32 = 1.2;

/// A piece of the kit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum Species {
    GrassShort = 0,
    GrassTall = 1,
    GrassClump = 2,
    GrassDry = 3,
    FlowersYellow = 4,
    FlowersWhite = 5,
    FlowersRed = 6,
    FlowersMixed = 7,
}

impl Species {
    pub const ALL: [Self; 8] = [
        Self::GrassShort,
        Self::GrassTall,
        Self::GrassClump,
        Self::GrassDry,
        Self::FlowersYellow,
        Self::FlowersWhite,
        Self::FlowersRed,
        Self::FlowersMixed,
    ];

    /// Its asset key in the kit.
    pub fn key(self) -> &'static str {
        match self {
            Self::GrassShort => "greyhaven-meadow.kit.grass-short",
            Self::GrassTall => "greyhaven-meadow.kit.grass-tall",
            Self::GrassClump => "greyhaven-meadow.kit.grass-clump",
            Self::GrassDry => "greyhaven-meadow.kit.grass-dry",
            Self::FlowersYellow => "greyhaven-meadow.kit.flowers-yellow",
            Self::FlowersWhite => "greyhaven-meadow.kit.flowers-white",
            Self::FlowersRed => "greyhaven-meadow.kit.flowers-red",
            Self::FlowersMixed => "greyhaven-meadow.kit.flowers-mixed",
        }
    }

    pub fn from_index(index: u8) -> Option<Self> {
        Self::ALL.get(usize::from(index)).copied()
    }

    /// Whether it is one of the flower clusters, which a grass field (#142)
    /// leaves to the kit.
    pub fn is_flower(self) -> bool {
        self >= Self::FlowersYellow
    }
}

/// Linear tints the kit's greyscale grass takes per biome
/// (`worldgen_core::Biome` order): plains as authored, a darker forest
/// floor, sun-bleached drylands, cool alpine and tundra.
pub const TINTS: [[f32; 3]; 5] = [
    [1.0, 1.0, 1.0],
    [0.78, 0.86, 0.74],
    [1.1, 0.98, 0.7],
    [0.86, 0.92, 0.86],
    [0.92, 0.92, 0.82],
];

/// Grass coverage of a biome (`worldgen_core::Biome` order).
const BIOME_COVERAGE: [f32; 5] = [1.0, 0.55, 0.3, 0.12, 0.45];

/// Species weights per biome: short, tall, clump, dry.
const BIOME_GRASSES: [[f32; 4]; 5] = [
    [0.55, 0.15, 0.22, 0.08],
    [0.45, 0.1, 0.45, 0.0],
    [0.2, 0.0, 0.1, 0.7],
    [0.3, 0.0, 0.6, 0.1],
    [0.1, 0.0, 0.4, 0.5],
];

/// The part of a chunk snapshot the meadow reads.
#[derive(Clone, Copy, Debug)]
pub struct Source<'a> {
    pub coord: [i32; 2],
    pub size: f32,
    pub resolution: u32,
    /// The lattice's `(resolution + 1)²` vertices, row-major along +Z.
    pub positions: &'a [f32],
    pub normals: &'a [f32],
    pub biomes: &'a [u8],
    pub moistures: &'a [f32],
    pub water_depths: &'a [f32],
    /// How wet the ground is at each vertex, 0 to 1 (`worldgen_core`'s
    /// `ChunkSnapshot::wetness`, #127): 1 under water, fading over the bank.
    /// The grass field leaves the wet margin bare (#168); the kit's patches do
    /// not read it. Empty: dry ground everywhere.
    pub wetness: &'a [f32],
    /// The share of light the trees' crowns take at each vertex, 0 (open sky)
    /// to 1 (`worldgen_forest::shade`, #168). The grass field thins under dense
    /// crowns; the kit's patches do not read it. Empty: open sky everywhere.
    pub shade: &'a [f32],
    /// Ground the chunk's buildings keep clear (#146), as
    /// `worldgen_core::BuildingPlacement::clearing`: centre x and z, half
    /// extents along the plan's x and z, yaw. No grass grows in them.
    pub clearings: &'a [[f32; 5]],
    /// How far people tend the ground at each vertex, `0..=255` (`worldgen_core`'s
    /// `ChunkSnapshot::tended`, #255): the grass field grows a mown lawn there instead of the
    /// wild meadow, and nothing blooms. Empty: wild ground everywhere.
    pub tended: &'a [u8],
    /// How far people grow flowers at each vertex, `0..=255` (`worldgen_core`'s
    /// `ChunkSnapshot::flowers`, #268): the front gardens, where the meadow blooms on the lawn.
    /// Empty: none.
    pub flowers: &'a [u8],
    /// How much of the ground people keep bare at each vertex, `0..=255` (`worldgen_core`'s
    /// `ChunkSnapshot::bare`, #259): the roads, streets and houses' clearings, whichever chunk owns
    /// the house. No grass grows there and no patch stands there. Empty: none.
    pub bare: &'a [u8],
}

impl Source<'_> {
    /// How much of the ground at a vertex people keep bare, 0 to 1 ([`Self::bare`]).
    pub fn bare_at(&self, vertex: usize) -> f32 {
        f32::from(self.bare.get(vertex).copied().unwrap_or(0)) / 255.0
    }

    /// [`Self::bare_at`] at the lattice vertex nearest world `(x, z)`.
    pub fn bare_near(&self, x: f32, z: f32) -> f32 {
        if self.bare.is_empty() || self.resolution == 0 {
            return 0.0;
        }
        let step = self.size / self.resolution as f32;
        let last = self.resolution as f32;
        let index = |value: f32, coord: i32| {
            let origin = coord as f32 * self.size - self.size * 0.5;
            ((value - origin) / step).round().clamp(0.0, last) as usize
        };
        let side = self.resolution as usize + 1;
        self.bare_at(index(z, self.coord[1]) * side + index(x, self.coord[0]))
    }

    /// How far people grow flowers at a vertex, 0 to 1 ([`Self::flowers`]).
    pub fn flowers_at(&self, vertex: usize) -> f32 {
        f32::from(self.flowers.get(vertex).copied().unwrap_or(0)) / 255.0
    }

    /// How far people tend the ground at a vertex, 0 wild to 1 kept ([`Self::tended`]).
    pub fn tended_at(&self, vertex: usize) -> f32 {
        f32::from(self.tended.get(vertex).copied().unwrap_or(0)) / 255.0
    }

    /// Whether world `(x, z)` is in one of the buildings' clearings, or on ground people keep
    /// bare ([`Self::bare_near`] at least a half).
    pub fn cleared(&self, x: f32, z: f32) -> bool {
        self.bare_near(x, z) >= 0.5
            || self.clearings.iter().any(|&[cx, cz, hx, hz, yaw]| {
                let (sin, cos) = yaw.sin_cos();
                let (dx, dz) = (x - cx, z - cz);
                (dx * cos - dz * sin).abs() <= hx && (dx * sin + dz * cos).abs() <= hz
            })
    }

    /// Whether this chunk's lattice is fine enough to carry a meadow.
    pub fn carries_meadow(&self) -> bool {
        self.resolution > 0 && self.size / self.resolution as f32 <= MAX_LATTICE_STEP + 1e-4
    }
}

/// One placed kit patch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Patch {
    /// Its root on the drawn surface, world metres.
    pub position: [f32; 3],
    /// Turn about +Y, radians.
    pub yaw: f32,
    pub scale: f32,
    /// The ground's slope under it (dy/dx, dy/dz), which shears it.
    pub slope: [f32; 2],
    /// Local rank `u` in `[0, 1)`: the share of the patches a fraction must
    /// keep for this one to show.
    pub rank: f32,
    pub species: Species,
    /// Index into [`TINTS`].
    pub tint: u8,
}

impl Patch {
    /// `x, y, z, yaw, scale, slope x, slope z, rank, species, tint`.
    pub fn pack(&self) -> [f32; PATCH_FLOATS] {
        let [x, y, z] = self.position;
        let [gx, gz] = self.slope;
        [
            x,
            y,
            z,
            self.yaw,
            self.scale,
            gx,
            gz,
            self.rank,
            f32::from(self.species as u8),
            f32::from(self.tint),
        ]
    }

    pub fn unpack(values: &[f32; PATCH_FLOATS]) -> Option<Self> {
        let [x, y, z, yaw, scale, gx, gz, rank, species, tint] = *values;
        Some(Self {
            position: [x, y, z],
            yaw,
            scale,
            slope: [gx, gz],
            rank,
            species: Species::from_index(species as u8)?,
            tint: (tint as u8).min(TINTS.len() as u8 - 1),
        })
    }

    /// Its model matrix, column-major: scale, turn about +Y, then the shear
    /// that lays its ground plane onto the slope, then its root.
    pub fn world_from_local(&self) -> [f32; 16] {
        let (sin, cos) = self.yaw.sin_cos();
        let s = self.scale;
        let [gx, gz] = self.slope;
        let [x, y, z] = self.position;
        // Columns of R_y(yaw) · S: local x and z axes in the ground plane.
        let ax = [cos * s, 0.0, -sin * s];
        let az = [sin * s, 0.0, cos * s];
        // The shear adds gx·x + gz·z to y.
        [
            ax[0],
            gx * ax[0] + gz * ax[2],
            ax[2],
            0.0,
            0.0,
            s,
            0.0,
            0.0,
            az[0],
            gx * az[0] + gz * az[2],
            az[2],
            0.0,
            x,
            y,
            z,
            1.0,
        ]
    }
}

/// A 32-bit integer hash of a cell and a stream, as a fraction in `[0, 1)`
/// (Grass Lab's `cellHash`, bit for bit).
pub fn cell_hash(ix: i32, iz: i32, stream: u32) -> f32 {
    let mut h = (ix as u32).wrapping_mul(0x8da6_b343)
        ^ (iz as u32).wrapping_mul(0xd816_3841)
        ^ stream.wrapping_mul(0xcb1a_b31f);
    h = (h ^ (h >> 16)).wrapping_mul(0x7feb_352d);
    h = (h ^ (h >> 15)).wrapping_mul(0x846c_a68b);
    h ^= h >> 16;
    (f64::from(h) / 4_294_967_296.0) as f32
}

fn smoothstep(edge0: f32, edge1: f32, value: f32) -> f32 {
    let t = ((value - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Smooth value noise in `[0, 1)` over a world-space lattice of `spacing`
/// metres, from one hash stream.
fn value_noise(x: f32, z: f32, spacing: f32, stream: u32) -> f32 {
    let (fx, fz) = (x / spacing, z / spacing);
    let (ix, iz) = (fx.floor(), fz.floor());
    let (u, v) = (fx - ix, fz - iz);
    let (u, v) = (u * u * (3.0 - 2.0 * u), v * v * (3.0 - 2.0 * v));
    let (ix, iz) = (ix as i32, iz as i32);
    let corner = |dx: i32, dz: i32| cell_hash(ix + dx, iz + dz, stream);
    let top = corner(0, 0) + (corner(1, 0) - corner(0, 0)) * u;
    let bottom = corner(0, 1) + (corner(1, 1) - corner(0, 1)) * u;
    top + (bottom - top) * v
}

/// Ecological coverage in `[0, 1]` at one lattice vertex.
fn vertex_coverage(source: &Source, vertex: usize) -> f32 {
    if source.water_depths.get(vertex).copied().unwrap_or(0.0) > 0.0 {
        return 0.0;
    }
    if !source.clearings.is_empty() {
        let [x, z] = [0, 2].map(|k| source.positions.get(vertex * 3 + k).copied().unwrap_or(0.0));
        if source.cleared(x, z) {
            return 0.0;
        }
    }
    let biome = BIOME_COVERAGE
        .get(usize::from(source.biomes.get(vertex).copied().unwrap_or(0)))
        .copied()
        .unwrap_or(0.0);
    let moisture = source.moistures.get(vertex).copied().unwrap_or(0.0);
    let moisture = 0.55 + 0.45 * ((moisture + 0.6) / 1.2).clamp(0.0, 1.0);
    // The normal's y is cos(slope): grass thins on slopes steeper than ~35°.
    let upright = source.normals.get(vertex * 3 + 1).copied().unwrap_or(1.0);
    biome * moisture * smoothstep(0.72, 0.86, upright)
}

/// The largest share of a meadow's kit patches that are flower clusters,
/// where it is in full bloom ([`bloom`]).
pub const FLOWERS_IN_BLOOM: f32 = 0.7;

/// How much each biome blooms (`worldgen_core::Biome` order): the plains'
/// open meadows, alpine meadows a little; never the forests, the drylands or
/// the tundra.
const BIOME_BLOOM: [f32; 5] = [1.0, 0.0, 0.0, 0.35, 0.0];

/// Crown shade at which a meadow starts to count as a forest edge, and at
/// which it does fully; and the shade at which the forest's own gloom starts
/// to take the flowers, and at which it has taken them all.
const EDGE_SHADE: [f32; 2] = [0.04, 0.2];
const FOREST_SHADE: [f32; 2] = [0.4, 0.65];

/// How far (m) beyond a house's clearing its garden blooms in full, and at
/// which its bloom is gone.
const GARDEN_BLOOM: [f32; 2] = [6.0, 14.0];

/// Clearings this wide (half their narrower side, m) or wider are houses';
/// smaller ones are the forest floor's pieces (`worldgen_forest`).
const HOUSE_CLEARING: f32 = 3.0;

/// How much a lattice vertex blooms, 0 to 1: the meadow's flowers. Open
/// meadows bloom in slow patches of noise (about a third of them); forest
/// edges (light crown shade, [`Source::shade`]) and the ground round houses
/// (a few metres beyond their clearings, [`Source::clearings`]) bloom more
/// often, in their own patches. Nothing blooms in the forests' biome or
/// gloom, under or at the edge of water, on steep ground, on rock (the
/// high ground worldgen-core colours as rock) or on the gardens' mown lawns
/// ([`Source::tended`], #255), whose edge blooms. Where people grow flowers
/// ([`Source::flowers`], #268: the front gardens) it blooms on the lawn too,
/// in clumps. A pure function of the snapshot, so every lane agrees; the
/// grass field shortens its sward where the meadow blooms
/// ([`field::grass_cover`]) and the kit's patches turn to flower clusters
/// ([`FLOWERS_IN_BLOOM`]).
pub fn bloom(source: &Source, vertex: usize) -> f32 {
    let at = |k: usize| source.positions.get(vertex * 3 + k).copied().unwrap_or(0.0);
    bloom_at(source, at(0), at(2), bloom_ground(source, vertex))
}

/// What a vertex's ground lets bloom ([`bloom`]): how much of it may bloom
/// at all (its biome, the water, the slope, rock and the forest's gloom), how
/// much of a forest edge it is, and how far people grow flowers there;
/// interpolated across a lattice cell for a point in it.
fn bloom_ground(source: &Source, vertex: usize) -> [f32; 3] {
    let at = |k: usize| source.positions.get(vertex * 3 + k).copied().unwrap_or(0.0);
    if source.water_depths.get(vertex).copied().unwrap_or(0.0) > 0.0 {
        return [0.0; 3];
    }
    let biome = BIOME_BLOOM[usize::from(source.biomes.get(vertex).copied().unwrap_or(0).min(4))];
    let wetness = source.wetness.get(vertex).copied().unwrap_or(0.0);
    let upright = source.normals.get(vertex * 3 + 1).copied().unwrap_or(1.0);
    let shade = source.shade.get(vertex).copied().unwrap_or(0.0);
    // What any flower needs: dry, gentle ground, below the rock, out of the forest's gloom.
    let grows = (1.0 - smoothstep(0.2, 0.5, wetness))
        * smoothstep(0.8, 0.9, upright)
        * (1.0 - smoothstep(field::ROCK_HEIGHT[0], field::ROCK_HEIGHT[1], at(1)))
        * (1.0 - smoothstep(FOREST_SHADE[0], FOREST_SHADE[1], shade));
    // Tended ground is mown (#255): nothing wild blooms on a lawn, and its edge blooms as it
    // fades; what people grow there blooms all the same (#268).
    let ground = biome * (1.0 - source.tended_at(vertex)) * grows;
    [
        ground,
        smoothstep(EDGE_SHADE[0], EDGE_SHADE[1], shade),
        source.flowers_at(vertex) * grows,
    ]
}

/// Over how many metres the clumps of flowers people grow come and go (#268).
const GROWN_CLUMPS: f32 = 2.5;

/// How much world `(x, z)` blooms on ground `[ground, edge, grown]`
/// ([`bloom_ground`]): the patches' noise is read at the point itself, so a
/// patch's flowers are the same at every level of detail of its chunk.
fn bloom_at(source: &Source, x: f32, z: f32, [ground, edge, grown]: [f32; 3]) -> f32 {
    if source.cleared(x, z) {
        return 0.0;
    }
    // Flowers people grow, in clumps.
    let grown = grown * smoothstep(0.3, 0.55, value_noise(x, z, GROWN_CLUMPS, 17));
    if ground <= 0.0 {
        return grown;
    }
    let open = smoothstep(0.55, 0.78, value_noise(x, z, 13.0, 12));
    let edge = edge * smoothstep(0.3, 0.55, value_noise(x, z, 6.0, 15));
    let garden = source
        .clearings
        .iter()
        .filter(|c| c[2].min(c[3]) >= HOUSE_CLEARING)
        .map(|&[cx, cz, hx, hz, yaw]| {
            let (sin, cos) = yaw.sin_cos();
            let (dx, dz) = (x - cx, z - cz);
            let (lx, lz) = (dx * cos - dz * sin, dx * sin + dz * cos);
            let beyond = (lx.abs() - hx).max(0.0).hypot((lz.abs() - hz).max(0.0));
            1.0 - smoothstep(GARDEN_BLOOM[0], GARDEN_BLOOM[1], beyond)
        })
        .fold(0.0f32, f32::max);
    let garden = if garden > 0.0 {
        garden * smoothstep(0.2, 0.45, value_noise(x, z, 5.0, 16))
    } else {
        0.0
    };
    (open.max(0.9 * edge).max(garden) * ground).max(grown)
}

/// What a point inside lattice cell `(column, row)` at fractions `(u, v)`
/// stands on.
struct Ground {
    height: f32,
    /// dy/dx and dy/dz of the drawn triangle under it.
    slope: [f32; 2],
    coverage: f32,
    /// Share of the cell's corners (by weight) under water.
    wet: f32,
    /// Biome of the nearest corner.
    biome: u8,
    /// What its ground lets bloom ([`bloom_ground`]), interpolated across
    /// the cell.
    bloom: [f32; 3],
}

fn ground(
    source: &Source,
    blooms: &[[f32; 3]],
    column: usize,
    row: usize,
    u: f32,
    v: f32,
    step: f32,
) -> Ground {
    let side = source.resolution as usize + 1;
    let a = row * side + column;
    let b = a + 1;
    let c = a + side;
    let d = c + 1;
    let y = |index: usize| source.positions.get(index * 3 + 1).copied().unwrap_or(0.0);
    // The chunk's triangles [a, c, b] and [b, c, d]: split along b–c.
    let (height, slope) = if u + v <= 1.0 {
        (
            y(a) + (y(b) - y(a)) * u + (y(c) - y(a)) * v,
            [(y(b) - y(a)) / step, (y(c) - y(a)) / step],
        )
    } else {
        (
            y(d) + (y(c) - y(d)) * (1.0 - u) + (y(b) - y(d)) * (1.0 - v),
            [(y(d) - y(c)) / step, (y(d) - y(b)) / step],
        )
    };
    let weights = [(1.0 - u) * (1.0 - v), u * (1.0 - v), (1.0 - u) * v, u * v];
    let corners = [a, b, c, d];
    let mut coverage = 0.0;
    let mut wet = 0.0;
    let mut bloom = [0.0f32; 3];
    let mut nearest = (0usize, -1.0f32);
    for (corner, weight) in corners.into_iter().zip(weights) {
        coverage += vertex_coverage(source, corner) * weight;
        let [g, e, f] = blooms.get(corner).copied().unwrap_or_default();
        bloom = [
            bloom[0] + g * weight,
            bloom[1] + e * weight,
            bloom[2] + f * weight,
        ];
        if source.water_depths.get(corner).copied().unwrap_or(0.0) > 0.0 {
            wet += weight;
        }
        if weight > nearest.1 {
            nearest = (corner, weight);
        }
    }
    Ground {
        height,
        slope: slope.map(|g| g.clamp(-0.75, 0.75)),
        coverage,
        wet,
        biome: source.biomes.get(nearest.0).copied().unwrap_or(0).min(4),
        bloom,
    }
}

/// The species of the candidate in cell `(ix, iz)` at world `(x, z)`.
fn species(ix: i32, iz: i32, ground: &Ground, bloom: f32) -> Species {
    let pick = cell_hash(ix, iz, 6);
    if ground.wet > 0.0 {
        // Banks: tall grass at the water, with a few clumps.
        return if pick < 0.75 {
            Species::GrassTall
        } else {
            Species::GrassClump
        };
    }
    let biome = usize::from(ground.biome);
    // Flower clusters where the meadow blooms.
    let flowers = FLOWERS_IN_BLOOM * bloom;
    if pick < flowers {
        let which = cell_hash(ix, iz, 8);
        return match which {
            w if w < 0.35 => Species::FlowersYellow,
            w if w < 0.65 => Species::FlowersWhite,
            w if w < 0.8 => Species::FlowersRed,
            _ => Species::FlowersMixed,
        };
    }
    let pick = (pick - flowers) / (1.0 - flowers).max(1e-6);
    let weights = BIOME_GRASSES[biome];
    let grasses = [
        Species::GrassShort,
        Species::GrassTall,
        Species::GrassClump,
        Species::GrassDry,
    ];
    let mut sum = 0.0;
    for (grass, weight) in grasses.into_iter().zip(weights) {
        sum += weight;
        if pick < sum {
            return grass;
        }
    }
    Species::GrassShort
}

/// Candidate cells along one chunk side.
pub fn cells_per_chunk_side(size: f32) -> i32 {
    (size / CELL).round() as i32
}

/// Every patch of a chunk at full density, in cell order. Deterministic for a
/// snapshot; empty for a chunk too coarse to carry a meadow.
pub fn place(source: &Source) -> Vec<Patch> {
    if !source.carries_meadow() {
        return Vec::new();
    }
    let resolution = source.resolution as usize;
    let size = source.size;
    let cells = cells_per_chunk_side(size);
    let cell = size / cells as f32;
    let step = size / source.resolution as f32;
    let origin = [
        source.coord[0] as f32 * size - size * 0.5,
        source.coord[1] as f32 * size - size * 0.5,
    ];
    let base = [source.coord[0] * cells, source.coord[1] * cells];
    let blooms: Vec<[f32; 3]> = (0..(resolution + 1) * (resolution + 1))
        .map(|vertex| bloom_ground(source, vertex))
        .collect();
    let mut patches = Vec::new();
    for row in 0..cells {
        for column in 0..cells {
            let (ix, iz) = (base[0] + column, base[1] + row);
            let rank = cell_hash(ix, iz, 1);
            let local = [
                (column as f32 + cell_hash(ix, iz, 2)) * cell,
                (row as f32 + cell_hash(ix, iz, 3)) * cell,
            ];
            let (x, z) = (origin[0] + local[0], origin[1] + local[1]);
            // Coherent stands: a slow noise thins the coverage between them.
            let stands = 1.0 - 0.55 * (1.0 - value_noise(x, z, 9.0, 11));
            let lattice = [
                ((local[0] / step).floor() as usize).min(resolution - 1),
                ((local[1] / step).floor() as usize).min(resolution - 1),
            ];
            let ground = ground(
                source,
                &blooms,
                lattice[0],
                lattice[1],
                local[0] / step - lattice[0] as f32,
                local[1] / step - lattice[1] as f32,
                step,
            );
            let limit = ground.coverage * stands;
            if rank >= limit || ground.wet >= 0.5 || source.cleared(x, z) {
                continue;
            }
            patches.push(Patch {
                position: [x, ground.height, z],
                yaw: cell_hash(ix, iz, 4) * std::f32::consts::TAU,
                scale: 0.8 + cell_hash(ix, iz, 5) * 0.45,
                slope: ground.slope,
                rank: rank / limit,
                species: species(ix, iz, &ground, bloom_at(source, x, z, ground.bloom)),
                tint: ground.biome,
            });
        }
    }
    patches
}

/// The patches of one tile with one mesh and material, sorted by rank, so
/// the first `n` are the patches of any fraction that keeps `≥ rank[n-1]`.
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub species: Species,
    pub tint: u8,
    pub patches: Vec<Patch>,
}

impl Group {
    /// How many of its patches a fraction keeps.
    pub fn shown(&self, fraction: f32) -> usize {
        self.patches.partition_point(|patch| patch.rank < fraction)
    }
}

/// One world-aligned [`TILE`] of a chunk's meadow.
#[derive(Clone, Debug, PartialEq)]
pub struct Tile {
    /// Its box: the tile's square, from its lowest root to its highest root
    /// plus [`TILE_HEADROOM`].
    pub min: [f32; 3],
    pub max: [f32; 3],
    pub groups: Vec<Group>,
}

impl Tile {
    /// Distance from `eye` to the box, metres.
    pub fn distance(&self, eye: [f32; 3]) -> f32 {
        let mut squared = 0.0;
        for axis in 0..3 {
            let outside = (self.min[axis] - eye[axis])
                .max(0.0)
                .max(eye[axis] - self.max[axis]);
            squared += outside * outside;
        }
        squared.sqrt()
    }
}

/// A chunk's meadow, by tile.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MeadowChunk {
    pub tiles: Vec<Tile>,
}

impl MeadowChunk {
    /// Sorts `patches` into world-aligned tiles and, per tile, groups by
    /// species and tint, each by rank (ties by position, so the order does
    /// not depend on the input's).
    pub fn new(patches: impl IntoIterator<Item = Patch>) -> Self {
        use std::collections::BTreeMap;
        type Key = (i32, i32);
        let mut tiles: BTreeMap<Key, BTreeMap<(Species, u8), Vec<Patch>>> = BTreeMap::new();
        for patch in patches {
            let [x, _, z] = patch.position;
            let key = ((x / TILE).floor() as i32, (z / TILE).floor() as i32);
            tiles
                .entry(key)
                .or_default()
                .entry((patch.species, patch.tint))
                .or_default()
                .push(patch);
        }
        let tiles = tiles
            .into_iter()
            .map(|((tx, tz), groups)| {
                let mut low = f32::INFINITY;
                let mut high = f32::NEG_INFINITY;
                let groups = groups
                    .into_iter()
                    .map(|((species, tint), mut patches)| {
                        patches.sort_by(|a, b| {
                            a.rank
                                .total_cmp(&b.rank)
                                .then(a.position[0].total_cmp(&b.position[0]))
                                .then(a.position[2].total_cmp(&b.position[2]))
                        });
                        for patch in &patches {
                            low = low.min(patch.position[1]);
                            high = high.max(patch.position[1]);
                        }
                        Group {
                            species,
                            tint,
                            patches,
                        }
                    })
                    .collect();
                Tile {
                    min: [tx as f32 * TILE, low, tz as f32 * TILE],
                    max: [
                        (tx + 1) as f32 * TILE,
                        high + TILE_HEADROOM,
                        (tz + 1) as f32 * TILE,
                    ],
                    groups,
                }
            })
            .collect();
        Self { tiles }
    }

    /// From [`PATCH_FLOATS`] floats a patch ([`pack`]); malformed patches
    /// are skipped.
    pub fn from_packed(values: &[f32]) -> Self {
        Self::new(
            values
                .as_chunks::<PATCH_FLOATS>()
                .0
                .iter()
                .filter_map(Patch::unpack),
        )
    }

    pub fn patches(&self) -> usize {
        self.tiles
            .iter()
            .flat_map(|tile| &tile.groups)
            .map(|group| group.patches.len())
            .sum()
    }

    pub fn is_empty(&self) -> bool {
        self.tiles.is_empty()
    }
}

/// Every patch packed [`PATCH_FLOATS`] floats each, for the page.
pub fn pack(patches: &[Patch]) -> Vec<f32> {
    patches.iter().flat_map(Patch::pack).collect()
}

/// A rung of the meadow's quality ladder (asset-tooling #960's tiers).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Quality {
    /// Integrated GPUs (Radeon 680M at 720p/30): a short, sparse, unshadowed
    /// meadow.
    Low,
    /// Mid-range GPUs (GTX 1660 at 1080p/60): mid density and reach, no grass
    /// shadows.
    Medium,
    /// RTX 3060 Ti at 1080p/60: full density out to the kit's reach, full
    /// detail to 36 m, shadows into the nearest sun cascade.
    #[default]
    High,
}

impl Quality {
    pub const ALL: [Self; 3] = [Self::Low, Self::Medium, Self::High];

    pub fn name(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|quality| quality.name() == name)
    }

    pub fn ladder(self) -> Ladder {
        match self {
            Self::Low => Ladder {
                density: 0.35,
                coverage: 28.0,
                transition: 8.0,
                detail: 12.0,
                shadow_cascades: 0,
            },
            Self::Medium => Ladder {
                density: 0.6,
                coverage: 42.0,
                transition: 10.0,
                detail: 22.0,
                shadow_cascades: 0,
            },
            Self::High => Ladder {
                density: 1.0,
                coverage: KIT_MAX_DISTANCE,
                transition: 12.0,
                detail: 36.0,
                shadow_cascades: 1,
            },
        }
    }
}

/// How much meadow a quality draws, and how far.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ladder {
    /// Share of the full-density patches kept in the near field.
    pub density: f32,
    /// Distance from the eye beyond which nothing is drawn, metres.
    pub coverage: f32,
    /// Width of each smooth transition between fields, metres.
    pub transition: f32,
    /// Distance out to which tiles draw the full-detail meshes, metres; the
    /// kit's `lod1` beyond.
    pub detail: f32,
    /// Sun cascades (nearest first) the meadow casts into; 0 casts none.
    pub shadow_cascades: u8,
}

impl Ladder {
    /// Share of the full-density patches kept at `distance`: the visible
    /// fraction of Grass Lab's fields times the quality's density.
    pub fn fraction(&self, distance: f32) -> f32 {
        self.density * visible_fraction(distance, self.coverage, self.transition)
    }

    /// What a tile draws seen from `eye`.
    pub fn view(&self, tile: &Tile, eye: [f32; 3]) -> TileView {
        let distance = tile.distance(eye);
        TileView {
            fraction: self.fraction(distance),
            detailed: distance < self.detail,
        }
    }
}

/// What one tile draws from one eye.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TileView {
    /// Every group draws its patches of rank below this.
    pub fraction: f32,
    /// Full-detail meshes, else the kit's `lod1`.
    pub detailed: bool,
}

/// Share of the patches visible at `distance`: 1 in the near field (to 35 %
/// of `coverage`), [`MID_FRACTION`] in the mid field (to 70 %),
/// [`FAR_FRACTION`] in the far field, 0 beyond `coverage`, with smooth
/// transitions `transition` metres wide centred on each edge (Grass Lab's
/// `visibleFraction`). Non-increasing in distance, so the fields nest.
pub fn visible_fraction(distance: f32, coverage: f32, transition: f32) -> f32 {
    let half = transition * 0.5;
    let step = |edge: f32| smoothstep(edge - half, edge + half, distance);
    let to_mid = 1.0 - (1.0 - MID_FRACTION) * step(coverage * 0.35);
    let to_far = (MID_FRACTION - FAR_FRACTION) * step(coverage * 0.7);
    let to_none = FAR_FRACTION * step(coverage);
    (to_mid - to_far - to_none).max(0.0)
}

#[cfg(test)]
mod tests;
