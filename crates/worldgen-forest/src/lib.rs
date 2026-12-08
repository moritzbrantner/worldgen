//! The forests (#155): worldgen-core's trees and shrubs drawn from asset-tooling's Greyhaven kits
//! instead of shared primitives, as render-engine's vegetation benchmark draws worldgen's
//! synthetic valley (render-engine `examples/vegetation.rs`).
//!
//! - **Species to kit entries.** Each tree carries the species worldgen-core grew there from the
//!   ground's ecology ([`worldgen_core::tree_species`]); [`plant_tree`] maps it to a kit entry,
//!   a young or windswept one for the smallest trees. Shrubs are the nature kit's bushes.
//! - **Individuals.** Every tree entry has three individuals with their own silhouettes
//!   (`<key>`, `<key>-2`, `<key>-3`, asset-tooling#987); a hash of the placement picks one, and
//!   a lighter or darker, warmer or cooler tint.
//! - **Levels of detail.** The kits' levels switch at the distances their descriptor declares
//!   for an unscaled instance at 60° (`referenceMaxDistance`), scaled by the instance and the
//!   quality profile ([`lod_scale`]), with a dithered cross-fade over the last [`FADE_BAND`] of
//!   each switch distance ([`levels_at`]).
//!
//! Planting has no renderer types, so the browser's generation worker plants a chunk through
//! `worldgen-wasm` for the WebGL 2 lane; the `render` feature draws plants through render-engine
//! for the native viewer and the browser's WebGPU lane ([`render`]). Presentation only:
//! placement, scale and collision stay worldgen-core's.

use glam::{Mat4, Quat, Vec3};
use worldgen_core::{TreeSpecies, WorldInstance};

#[cfg(feature = "render")]
pub mod render;

/// render-engine's foliage treatment as the forests draw it (render-engine's vegetation
/// benchmark's values): what `render::foliage_material` sets on WebGPU and natively, and the
/// WebGL 2 lane hands three-lighting's `LitMaterial` (`apps/web-three/src/render/forest.ts`,
/// checked against `fixtures/forest.json`). Translucency and the card fade are render-engine's
/// `FOLIAGE` presets.
pub mod foliage {
    /// The main bend: how far a plant's top leans per metre of its height.
    pub const SWAY_PER_METRE: f32 = 0.018;
    /// Branch motion.
    pub const BRANCH: f32 = 0.05;
    /// Leaf flutter, on the cards; bark flutters only by `_WIND`'s leaf weight.
    pub const FLUTTER: f32 = 0.03;
    /// Detail repeats per bark cell of the tree kits' 2 × 2 bark atlas (1024 px cells of 480 px
    /// inside 16 px gutters): a whole number of repeats around a branch, so the detail wraps
    /// without a seam.
    pub const BARK_DETAIL_REPEATS: f32 = 7.0 / (480.0 / 1024.0);
    /// The bark detail's strength, and its fade (m): trees are seen from farther than the ground
    /// the set's 8–24 m fade is for.
    pub const BARK_DETAIL_STRENGTH: f32 = 2.5;
    pub const BARK_DETAIL_FADE: [f32; 2] = [15.0, 40.0];

    /// Moss on the bark: render-engine's `Moss::FOREST` with these.
    pub struct BarkMoss {
        pub amount: f32,
        pub facing: f32,
        pub softness: f32,
    }

    /// Moss on the tops of limbs and on the root flare.
    pub const BARK_MOSS: BarkMoss = BarkMoss {
        amount: 0.7,
        facing: 0.55,
        softness: 0.2,
    };
}

/// The kits the forests draw from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum KitName {
    /// `greyhaven-trees`: the broadleaves.
    Trees,
    /// `greyhaven-pines`: the conifers.
    Pines,
    /// `greyhaven-nature`: the bushes.
    Nature,
}

impl KitName {
    pub const ALL: [Self; 3] = [Self::Trees, Self::Pines, Self::Nature];

    /// Its release, and its directory under the page's `public/kits`.
    pub fn release(self) -> &'static str {
        match self {
            Self::Trees => "greyhaven-trees",
            Self::Pines => "greyhaven-pines",
            Self::Nature => "greyhaven-nature",
        }
    }
}

/// One kit entry the forests draw: its kit, its key (the first individual's) and how many
/// individuals the kit has of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    pub kit: KitName,
    pub key: &'static str,
    pub individuals: u8,
}

const fn tree(key: &'static str) -> Entry {
    Entry {
        kit: KitName::Trees,
        key,
        individuals: 3,
    }
}

const fn pine(key: &'static str) -> Entry {
    Entry {
        kit: KitName::Pines,
        key,
        individuals: 3,
    }
}

const fn bush(key: &'static str) -> Entry {
    Entry {
        kit: KitName::Nature,
        key,
        individuals: 1,
    }
}

/// Every entry the forests draw, by index ([`Model::entry`]).
pub const ENTRIES: [Entry; 13] = [
    tree("greyhaven-trees.kit.oak"),
    tree("greyhaven-trees.kit.oak-young"),
    tree("greyhaven-trees.kit.beech"),
    tree("greyhaven-trees.kit.beech-young"),
    tree("greyhaven-trees.kit.alder"),
    tree("greyhaven-trees.kit.birch"),
    pine("greyhaven-pines.kit.scots-pine"),
    pine("greyhaven-pines.kit.scots-pine-windswept"),
    pine("greyhaven-pines.kit.spruce"),
    pine("greyhaven-pines.kit.spruce-young"),
    bush("greyhaven.nature.bush.1"),
    bush("greyhaven.nature.bush.2"),
    bush("greyhaven.nature.bush.3"),
];

const BUSHES: usize = 10;

/// The entries of a species: its grown tree and the one its smallest trees take.
fn species_entries(species: TreeSpecies) -> [usize; 2] {
    match species {
        TreeSpecies::Oak => [0, 1],
        TreeSpecies::Beech => [2, 3],
        TreeSpecies::Alder => [4, 4],
        TreeSpecies::Birch => [5, 5],
        TreeSpecies::ScotsPine => [6, 7],
        TreeSpecies::Spruce => [8, 9],
    }
}

/// A kit model: an entry of [`ENTRIES`] and one of its individuals (1-based).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Model {
    pub entry: u8,
    pub individual: u8,
}

impl Model {
    /// Every model of [`ENTRIES`], individuals included.
    pub fn all() -> impl Iterator<Item = Self> {
        ENTRIES.iter().enumerate().flat_map(|(entry, e)| {
            (1..=e.individuals).map(move |individual| Self {
                entry: entry as u8,
                individual,
            })
        })
    }

    pub fn entry(self) -> &'static Entry {
        &ENTRIES[usize::from(self.entry)]
    }

    /// Its kit entry key: the entry's for the first individual, `<key>-<n>` for the others.
    pub fn key(self) -> String {
        let key = self.entry().key;
        if self.individual > 1 {
            format!("{key}-{}", self.individual)
        } else {
            key.to_owned()
        }
    }

    /// The first individual of the same entry, which a kit without the others draws.
    pub fn first(self) -> Self {
        Self {
            individual: 1,
            ..self
        }
    }

    pub fn is_bush(self) -> bool {
        self.entry().kit == KitName::Nature
    }
}

/// One tree or bush as the kits draw it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plant {
    pub model: Model,
    pub world_from_local: Mat4,
    /// Where it stands: its levels of detail follow the distance from here.
    pub origin: Vec3,
    /// The instance's scale, which scales its switch distances as the kit's rule does.
    pub scale: f32,
    /// Linear RGB multiplying its colours: each individual a little lighter or darker, warmer or
    /// cooler.
    pub tint: Vec3,
}

/// A deterministic value in `0..1` per placement and stream: FNV-1a over the position's bits,
/// then a final mix.
fn hash(position: [f32; 3], stream: u32) -> f32 {
    let mut h: u32 = 0x811c_9dc5 ^ stream.wrapping_mul(0x9e37_79b9);
    for value in position {
        for byte in value.to_bits().to_le_bytes() {
            h = (h ^ u32::from(byte)).wrapping_mul(0x0100_0193);
        }
    }
    h ^= h >> 16;
    h = h.wrapping_mul(0x7feb_352d);
    h ^= h >> 15;
    (h >> 8) as f32 / 16_777_216.0
}

/// The tint of a placement (render-engine's vegetation benchmark's).
fn tint(position: [f32; 3]) -> Vec3 {
    let value = 0.88 + 0.24 * hash(position, 2);
    let warm = hash(position, 3) - 0.5;
    Vec3::new(
        value * (1.0 + 0.08 * warm),
        value,
        value * (1.0 - 0.1 * warm),
    )
}

/// Below this size (0..1 of worldgen-core's tree scale range) a tree is drawn as its species'
/// young or windswept entry.
pub const YOUNG: f32 = 0.2;

/// A tree's plant, or `None` without a species (#155).
pub fn plant_tree(tree: &WorldInstance) -> Option<Plant> {
    let species = tree.species?;
    // worldgen-core's tree scale: 0.58 + size · 1.2 in the forests, · 0.72 elsewhere.
    let size = ((tree.scale - 0.58) / 1.2).clamp(0.0, 1.0);
    let [grown, young] = species_entries(species);
    let (entry, scale) = if size < YOUNG && young != grown {
        (young, 0.85 + size * 0.75)
    } else {
        (grown, 0.8 + size * 0.35)
    };
    Some(place(tree, entry, scale))
}

/// A shrub's plant: one of the nature kit's three bushes, about 0.7 to 1.6 times its size.
pub fn plant_shrub(shrub: &WorldInstance) -> Plant {
    // worldgen-core's shrub scale: 0.24 + size · 0.48.
    let size = ((shrub.scale - 0.24) / 0.48).clamp(0.0, 1.0);
    let entry = BUSHES + (hash(shrub.position, 5) * 3.0) as usize % 3;
    place(shrub, entry, 0.7 + size * 0.9)
}

fn place(instance: &WorldInstance, entry: usize, scale: f32) -> Plant {
    let position = instance.position;
    let individuals = ENTRIES[entry].individuals;
    let individual = 1 + (hash(position, 4) * f32::from(individuals)) as u8 % individuals;
    // A little taller or squatter than its neighbours.
    let stretch = 0.94 + 0.12 * hash(position, 6);
    let origin = Vec3::from_array(position);
    Plant {
        model: Model {
            entry: entry as u8,
            individual,
        },
        world_from_local: Mat4::from_scale_rotation_translation(
            Vec3::new(scale, scale * stretch, scale),
            Quat::from_rotation_y(instance.rotation),
            origin,
        ),
        origin,
        scale,
        tint: tint(position),
    }
}

/// A chunk's plants: its trees, then its shrubs.
pub fn plants(trees: &[WorldInstance], shrubs: &[WorldInstance]) -> Vec<Plant> {
    trees
        .iter()
        .filter_map(plant_tree)
        .chain(shrubs.iter().map(plant_shrub))
        .collect()
}

/// What a packed plant stands for: a chunk's tree or shrub, by index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Tree(usize),
    Shrub(usize),
}

/// Floats per packed plant ([`pack`]): its source (0 a tree, 1 a shrub) and index, its model's
/// entry and individual, its scale, its tint (RGB) and its `world_from_local` (column-major).
pub const PLANT_FLOATS: usize = 24;

/// A chunk's plants packed for the browser ([`PLANT_FLOATS`] floats each), as the page's
/// generation worker hands them to both lanes; trees without a species have none.
pub fn pack(trees: &[WorldInstance], shrubs: &[WorldInstance]) -> Vec<f32> {
    let trees = trees
        .iter()
        .enumerate()
        .filter_map(|(i, tree)| Some((0.0, i, plant_tree(tree)?)));
    let shrubs = shrubs
        .iter()
        .enumerate()
        .map(|(i, shrub)| (1.0, i, plant_shrub(shrub)));
    let mut packed = Vec::new();
    for (source, index, plant) in trees.chain(shrubs) {
        packed.extend([
            source,
            index as f32,
            f32::from(plant.model.entry),
            f32::from(plant.model.individual),
            plant.scale,
        ]);
        packed.extend(plant.tint.to_array());
        packed.extend(plant.world_from_local.to_cols_array());
    }
    packed
}

/// The plants [`pack`] packed, with what each stands for; `None` for a malformed row.
pub fn unpack(packed: &[f32]) -> Vec<Option<(Source, Plant)>> {
    packed
        .chunks_exact(PLANT_FLOATS)
        .map(|row| {
            let index = row[1] as usize;
            let source = if row[0] == 0.0 {
                Source::Tree(index)
            } else {
                Source::Shrub(index)
            };
            let model = Model {
                entry: row[2] as u8,
                individual: row[3] as u8,
            };
            let valid = usize::from(model.entry) < ENTRIES.len()
                && (1..=model.entry().individuals).contains(&model.individual);
            let world_from_local = Mat4::from_cols_slice(&row[8..24]);
            valid.then(|| {
                (
                    source,
                    Plant {
                        model,
                        world_from_local,
                        origin: world_from_local.w_axis.truncate(),
                        scale: row[4],
                        tint: Vec3::new(row[5], row[6], row[7]),
                    },
                )
            })
        })
        .collect()
}

/// Leaf litter under the crowns (#155), as render-engine's vegetation benchmark tints its ground:
/// the trees sit in their own shade and fall. Each tree covers the ground under its crown towards
/// [`litter::COLOR`], fully at its trunk and not at all at its crown's reach.
pub mod litter {
    /// Linear RGB: the benchmark's leaf litter.
    pub const COLOR: [f32; 3] = [0.075, 0.05, 0.028];
    /// How much of the ground's own colour the litter covers under a trunk.
    pub const STRENGTH: f32 = 0.7;
    /// The litter's reach at most (m): trees stand at least 6 m inside their chunk, so a chunk's
    /// litter never reaches its border and neighbouring chunks meet without a seam.
    pub const MAX_REACH: f32 = 5.5;
    /// Where under its reach the litter is full, as a share of the reach.
    pub const FULL: f32 = 0.3;
}

/// The litter's reach (m) of an unscaled model of entry `entry`: about its crown's radius.
fn crown_reach(entry: u8) -> f32 {
    match ENTRIES.get(usize::from(entry)).map(|e| e.key) {
        Some("greyhaven-trees.kit.oak") => 6.0,
        Some("greyhaven-trees.kit.beech") => 5.5,
        Some("greyhaven-trees.kit.oak-young" | "greyhaven-trees.kit.beech-young") => 3.0,
        Some("greyhaven-pines.kit.scots-pine" | "greyhaven-pines.kit.scots-pine-windswept") => 4.0,
        Some("greyhaven-pines.kit.spruce-young") => 2.0,
        _ => 3.5,
    }
}

/// Per vertex of `positions` (x, y, z each), how much litter the crowns of `trees` lay there,
/// 0..=255 ([`litter`]).
pub fn canopy(positions: &[f32], trees: &[WorldInstance]) -> Vec<u8> {
    let crowns: Vec<(f32, f32, f32)> = trees
        .iter()
        .filter_map(plant_tree)
        .map(|plant| {
            let reach = (crown_reach(plant.model.entry) * plant.scale).min(litter::MAX_REACH);
            (plant.origin.x, plant.origin.z, reach)
        })
        .collect();
    positions
        .chunks_exact(3)
        .map(|p| {
            let bare = crowns.iter().fold(1.0f32, |bare, &(x, z, reach)| {
                let d = ((p[0] - x).powi(2) + (p[2] - z).powi(2)).sqrt();
                if d >= reach {
                    return bare;
                }
                let t = ((reach - d) / (reach * (1.0 - litter::FULL))).clamp(0.0, 1.0);
                bare * (1.0 - t * t * (3.0 - 2.0 * t))
            });
            ((1.0 - bare) * 255.0).round() as u8
        })
        .collect()
}

/// How much of the light the crown of an entry's model takes at its middle, 0 to 1 (#168):
/// beeches and spruces cast a deep shade, under which the grass keeps only tufts; birches and
/// Scots pines a light one, under which it stays lush; oaks and alders between. Young trees'
/// crowns are thinner than grown ones'. Bushes cast none: the grass grows up through them.
fn crown_density(entry: u8) -> f32 {
    match ENTRIES.get(usize::from(entry)).map(|e| e.key) {
        Some("greyhaven-trees.kit.beech") => 0.9,
        Some("greyhaven-pines.kit.spruce") => 0.88,
        Some("greyhaven-trees.kit.beech-young") => 0.7,
        Some("greyhaven-trees.kit.oak") => 0.65,
        Some("greyhaven-pines.kit.spruce-young") => 0.6,
        Some("greyhaven-trees.kit.alder") => 0.6,
        Some("greyhaven-trees.kit.oak-young") => 0.45,
        Some("greyhaven-pines.kit.scots-pine") => 0.4,
        Some("greyhaven-trees.kit.birch") => 0.35,
        Some("greyhaven-pines.kit.scots-pine-windswept") => 0.35,
        _ => 0.0,
    }
}

/// The share of a crown's reach about its trunk under which its shade is whole; it fades out
/// smoothly over the rest.
const SHADE_FULL: f32 = 0.5;

/// The lattice step (m) above which [`shade`] averages each vertex's cell instead of reading the
/// vertex alone.
const SHADE_SAMPLE: f32 = 2.0;

/// How much light the crowns of `plants` (their trees; bushes cast none) take at every vertex of
/// a chunk's lattice, 0 (open sky) to 1 (#168): `1 − Π (1 − density · w)` over the crowns, the
/// density by species ([`crown_density`]) and `w` 1 within half a crown's reach of its trunk,
/// falling smoothly to 0 at the reach (the litter's crowns, [`canopy`]). The lattice is the
/// chunk's, `size` metres across with `resolution + 1` vertices a side at `positions` (x, y, z
/// each, row-major along +Z). Where its step is coarser than 2 m, each vertex averages the shade
/// over its cell, so a coarse level's ground sees the crowns' mean shade, not whether a vertex
/// happens to fall by a trunk. Crowns never reach a chunk's border ([`litter::MAX_REACH`]), so a
/// vertex on it is open from both chunks.
pub fn shade(positions: &[f32], size: f32, resolution: u32, plants: &[Plant]) -> Vec<f32> {
    let crowns = shading_crowns(plants);
    let lit = |x: f32, z: f32| light_under(&crowns, x, z);
    let side = resolution as usize + 1;
    let last = side.saturating_sub(1);
    let step = if resolution > 0 {
        size / resolution as f32
    } else {
        size
    };
    let samples = (step / SHADE_SAMPLE).ceil().max(1.0) as usize;
    positions
        .chunks_exact(3)
        .enumerate()
        .map(|(vertex, p)| {
            let (row, column) = (vertex / side, vertex % side);
            if crowns.is_empty() || row == 0 || column == 0 || row == last || column == last {
                return 0.0;
            }
            let offset = |k: usize| ((k as f32 + 0.5) / samples as f32 - 0.5) * step;
            let mut sum = 0.0;
            for i in 0..samples {
                for j in 0..samples {
                    sum += lit(p[0] + offset(j), p[2] + offset(i));
                }
            }
            1.0 - sum / (samples * samples) as f32
        })
        .collect()
}

/// A crown that shades the grass: its trunk's x and z, its reach (m) and its density.
type ShadingCrown = (f32, f32, f32, f32);

/// The crowns of `plants` that shade the grass: the trees', at the litter's reach.
fn shading_crowns(plants: &[Plant]) -> Vec<ShadingCrown> {
    plants
        .iter()
        .filter(|plant| !plant.model.is_bush())
        .map(|plant| {
            let reach = (crown_reach(plant.model.entry) * plant.scale).min(litter::MAX_REACH);
            let density = crown_density(plant.model.entry);
            (plant.origin.x, plant.origin.z, reach, density)
        })
        .filter(|&(.., density)| density > 0.0)
        .collect()
}

/// The share of the light that reaches the ground at `(x, z)` through `crowns`.
fn light_under(crowns: &[ShadingCrown], x: f32, z: f32) -> f32 {
    crowns
        .iter()
        .fold(1.0f32, |lit, &(cx, cz, reach, density)| {
            let d = ((x - cx).powi(2) + (z - cz).powi(2)).sqrt();
            if d >= reach {
                return lit;
            }
            let t = ((reach - d) / (reach * (1.0 - SHADE_FULL))).clamp(0.0, 1.0);
            lit * (1.0 - density * t * t * (3.0 - 2.0 * t))
        })
}

/// `color` (linear RGB) under `canopy` (0..=255) of litter.
pub fn litter(color: [f32; 3], canopy: u8) -> [f32; 3] {
    let t = f32::from(canopy) / 255.0 * litter::STRENGTH;
    [0, 1, 2].map(|i| color[i] + (litter::COLOR[i] - color[i]) * t)
}

/// The switch distances of a kit without a descriptor (the nature kit's bushes): render-engine's
/// vegetation benchmark's.
pub const BUSH_SWITCH: [f32; 2] = [40.0, 120.0];

/// The tree kits' switch distances where their descriptor names none: its usual
/// `referenceMaxDistance`s.
pub const TREE_SWITCH: [f32; 2] = [90.0, 300.0];

/// The share of each switch distance, before it, over which the outgoing level dissolves into
/// the incoming one.
pub const FADE_BAND: f32 = 0.08;

/// Cross-fade steps: the fade is kept in steps of `1 / FADE_STEPS`, so a camera standing still
/// edits nothing and one moving edits a tree about once every `FADE_BAND · switch / FADE_STEPS`
/// metres.
pub const FADE_STEPS: u8 = 16;

/// The scale of the switch distances per quality profile (render-engine's names): the high
/// profile draws the kits' own distances.
pub fn lod_scale(profile: &str) -> f32 {
    match profile {
        "low" => 0.5,
        "medium" => 0.7,
        _ => 1.0,
    }
}

/// Which levels a plant draws: `level` whole when `step` is 0, else cross-faded into
/// `level + 1` at `step / FADE_STEPS`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct LevelState {
    pub level: u8,
    pub step: u8,
}

impl LevelState {
    /// The levels to draw and their render-engine fades (`Appearance::fade`): the outgoing level
    /// keeps `1 − t` of its pixels, the incoming one exactly the others (`−t`).
    pub fn draws(self) -> impl Iterator<Item = (usize, f32)> {
        let level = usize::from(self.level);
        let t = f32::from(self.step) / f32::from(FADE_STEPS);
        let next = (self.step > 0).then_some((level + 1, -t));
        std::iter::once((level, 1.0 - t)).chain(next)
    }
}

/// The level state at `distance` for `switch` distances (already scaled) and `levels` levels.
pub fn levels_at(switch: &[f32], levels: usize, distance: f32) -> LevelState {
    let last = levels.saturating_sub(1);
    let level = switch.iter().filter(|&&s| distance >= s).count().min(last);
    let step = match switch.get(level) {
        Some(&s) if level < last && distance > (1.0 - FADE_BAND) * s => {
            let t = (distance - (1.0 - FADE_BAND) * s) / (FADE_BAND * s);
            (t * f32::from(FADE_STEPS)).round() as u8
        }
        _ => 0,
    };
    if step >= FADE_STEPS {
        // Wholly the next level: drawn so, without a dither.
        return LevelState {
            level: (level + 1).min(last) as u8,
            step: 0,
        };
    }
    LevelState {
        level: level as u8,
        step,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use worldgen_core::{ChunkConfig, ChunkCoord, WorldConfig, generate_chunk};

    fn instance(position: [f32; 3], scale: f32, species: Option<TreeSpecies>) -> WorldInstance {
        WorldInstance {
            position,
            rotation: 0.5,
            scale,
            species,
        }
    }

    #[test]
    fn every_species_maps_to_entries_of_the_tree_kits() {
        for species in TreeSpecies::ALL {
            for entry in species_entries(species) {
                let kit = ENTRIES[entry].kit;
                let expected = if species.is_conifer() {
                    KitName::Pines
                } else {
                    KitName::Trees
                };
                assert_eq!(kit, expected, "{species:?}");
            }
        }
        assert_eq!(Model::all().count(), 10 * 3 + 3);
        let model = Model {
            entry: 0,
            individual: 3,
        };
        assert_eq!(model.key(), "greyhaven-trees.kit.oak-3");
        assert_eq!(model.first().key(), "greyhaven-trees.kit.oak");
    }

    #[test]
    fn plants_are_deterministic_and_mix_individuals_and_tints() {
        let world = WorldConfig::from_seed_text("green hills");
        let config = ChunkConfig::new(64.0, 16).unwrap();
        let mut individuals = [0u32; 3];
        let mut young = 0;
        let mut all = Vec::new();
        for (x, z) in [(0, 0), (1, 0), (2, 1), (-3, 2), (4, -4)] {
            let chunk = generate_chunk(world, ChunkCoord::new(x, z), config).unwrap();
            let first = plants(&chunk.trees, &chunk.shrubs);
            assert_eq!(first, plants(&chunk.trees, &chunk.shrubs));
            assert_eq!(first.len(), chunk.trees.len() + chunk.shrubs.len());
            for (plant, tree) in first.iter().zip(&chunk.trees) {
                assert!(!plant.model.is_bush());
                assert_eq!(plant.origin, Vec3::from_array(tree.position));
                // Rooted where worldgen-core placed it, turned as it turned it.
                let root = plant.world_from_local.transform_point3(Vec3::ZERO);
                assert!((root - plant.origin).length() < 1e-4);
                individuals[usize::from(plant.model.individual) - 1] += 1;
                if ENTRIES[usize::from(plant.model.entry)]
                    .key
                    .ends_with("young")
                {
                    young += 1;
                }
            }
            all.extend(first);
        }
        assert!(individuals.iter().all(|&n| n > 0), "{individuals:?}");
        assert!(young > 0);
        let tints: Vec<_> = all.iter().map(|p| p.tint).collect();
        assert!(tints.iter().any(|t| *t != tints[0]));
        assert!(
            tints
                .iter()
                .all(|t| t.min_element() > 0.8 && t.max_element() < 1.25)
        );
        // Shrubs are bushes; a tree without a species has no plant.
        assert!(
            plant_shrub(&instance([1.0, 2.0, 3.0], 0.5, None))
                .model
                .is_bush()
        );
        assert_eq!(plant_tree(&instance([1.0, 2.0, 3.0], 1.0, None)), None);
    }

    /// What the WebGL 2 lane's mirror (`apps/web-three/src/render/forest.ts`) must agree with.
    fn forest_fixture() -> serde_json::Value {
        let round = |v: f32| (f64::from(v) * 1e6).round() / 1e6;
        let switch = [60.0, 200.0];
        let distances = [
            0.0, 10.0, 55.0, 56.0, 57.5, 58.0, 59.0, 59.9, 60.0, 61.0, 150.0, 184.0, 190.0, 199.0,
            200.0, 1000.0,
        ];
        let levels: Vec<_> = [3, 2]
            .into_iter()
            .flat_map(|levels| {
                distances.map(|distance| {
                    let state = levels_at(&switch, levels, distance);
                    serde_json::json!({
                        "levels": levels,
                        "distance": distance,
                        "state": [state.level, state.step],
                        "draws": state.draws().map(|(l, f)| [l as f64, f64::from(round(f))]).collect::<Vec<_>>(),
                    })
                })
            })
            .collect();
        let litter_samples = [0u8, 64, 128, 255].map(|c| {
            serde_json::json!({ "canopy": c, "tinted": super::litter([0.3, 0.4, 0.2], c).map(round) })
        });
        let lod_scales = ["low", "medium", "high"].map(|p| serde_json::json!([p, lod_scale(p)]));
        let moss = [
            foliage::BARK_MOSS.amount,
            foliage::BARK_MOSS.facing,
            foliage::BARK_MOSS.softness,
        ]
        .map(round);
        serde_json::json!({
            "entries": ENTRIES.iter().map(|e| serde_json::json!({
                "kit": e.kit.release(),
                "key": e.key,
                "individuals": e.individuals,
            })).collect::<Vec<_>>(),
            "plantFloats": PLANT_FLOATS,
            "fade": { "band": round(FADE_BAND), "steps": FADE_STEPS },
            "switch": { "tree": TREE_SWITCH, "bush": BUSH_SWITCH },
            "lodScale": lod_scales,
            "foliage": {
                "swayPerMetre": round(foliage::SWAY_PER_METRE),
                "branch": round(foliage::BRANCH),
                "flutter": round(foliage::FLUTTER),
                "barkDetailRepeats": round(foliage::BARK_DETAIL_REPEATS),
                "barkDetailStrength": round(foliage::BARK_DETAIL_STRENGTH),
                "barkDetailFade": foliage::BARK_DETAIL_FADE,
                "barkMoss": moss,
            },
            "switchAt": switch,
            "levels": levels,
            "litter": {
                "color": litter::COLOR,
                "strength": round(litter::STRENGTH),
                "samples": litter_samples,
            },
        })
    }

    /// The committed fixture the WebGL 2 lane's mirror is checked against
    /// (`apps/web-three/tests/forest.test.ts`) holds these values; `WORLDGEN_WRITE_FIXTURES=1`
    /// rewrites it.
    #[test]
    fn the_forest_fixture_holds_the_entries_levels_and_foliage() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/forest.json");
        let expected = forest_fixture();
        if std::env::var_os("WORLDGEN_WRITE_FIXTURES").is_some() {
            let text = serde_json::to_string_pretty(&expected).expect("json");
            std::fs::write(path, text + "\n").expect("write the fixture");
        }
        let committed: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(path).expect("the fixture"))
                .expect("json");
        assert_eq!(
            committed, expected,
            "the forest changed: WORLDGEN_WRITE_FIXTURES=1 rewrites {path}"
        );
    }

    #[test]
    fn packed_plants_unpack_to_the_same_plants() {
        let world = WorldConfig::from_seed_text("green hills");
        let chunk = generate_chunk(
            world,
            ChunkCoord::new(1, 0),
            ChunkConfig::new(64.0, 16).unwrap(),
        )
        .unwrap();
        let packed = pack(&chunk.trees, &chunk.shrubs);
        assert_eq!(
            packed.len(),
            (chunk.trees.len() + chunk.shrubs.len()) * PLANT_FLOATS
        );
        let unpacked: Vec<_> = unpack(&packed).into_iter().map(Option::unwrap).collect();
        let expected = plants(&chunk.trees, &chunk.shrubs);
        assert_eq!(
            unpacked.iter().map(|(_, p)| *p).collect::<Vec<_>>(),
            expected
        );
        assert_eq!(unpacked[0].0, Source::Tree(0));
        if !chunk.shrubs.is_empty() {
            assert_eq!(unpacked[chunk.trees.len()].0, Source::Shrub(0));
        }
        // A row naming no model is refused.
        let mut broken = packed[..PLANT_FLOATS].to_vec();
        broken[2] = 99.0;
        assert_eq!(unpack(&broken), vec![None]);
    }

    /// Litter lies under the crowns, full at a trunk, none beyond its reach and never at a chunk's
    /// border; deterministic.
    #[test]
    fn litter_lies_under_the_crowns_and_stays_in_the_chunk() {
        let world = WorldConfig::from_seed_text("green hills");
        let config = ChunkConfig::new(64.0, 32).unwrap();
        let mut covered = 0;
        for (x, z) in [(0, 0), (1, 0), (2, 1), (-3, 2)] {
            let chunk = generate_chunk(world, ChunkCoord::new(x, z), config).unwrap();
            let canopy = canopy(&chunk.positions, &chunk.trees);
            assert_eq!(canopy, super::canopy(&chunk.positions, &chunk.trees));
            assert_eq!(canopy.len(), chunk.positions.len() / 3);
            let [ox, oz] = [x as f32 * 64.0 - 32.0, z as f32 * 64.0 - 32.0];
            for (p, &c) in chunk.positions.chunks_exact(3).zip(&canopy) {
                let border = p[0] <= ox + 0.01
                    || p[0] >= ox + 63.99
                    || p[2] <= oz + 0.01
                    || p[2] >= oz + 63.99;
                if border {
                    assert_eq!(c, 0, "litter at the chunk border {p:?}");
                }
                covered += usize::from(c > 0);
            }
        }
        assert!(covered > 0);
        assert_eq!(litter([0.3, 0.4, 0.2], 0), [0.3, 0.4, 0.2]);
        let full = litter([0.3, 0.4, 0.2], 255);
        assert!(full[1] < 0.4 && full[1] > litter::COLOR[1]);
    }

    #[test]
    fn small_trees_take_the_young_entries() {
        let small = plant_tree(&instance([5.0, 0.0, 5.0], 0.6, Some(TreeSpecies::Spruce))).unwrap();
        let grown = plant_tree(&instance([5.0, 0.0, 5.0], 1.5, Some(TreeSpecies::Spruce))).unwrap();
        assert_eq!(small.model.entry().key, "greyhaven-pines.kit.spruce-young");
        assert_eq!(grown.model.entry().key, "greyhaven-pines.kit.spruce");
        assert!(grown.scale > 1.0);
    }

    #[test]
    fn levels_switch_with_a_cross_fade_before_each_switch() {
        let switch = [60.0, 200.0];
        let at = |d| levels_at(&switch, 3, d);
        assert_eq!(at(10.0), LevelState { level: 0, step: 0 });
        // Inside the band before 60 m the outgoing level dissolves into the next.
        let mid = at(60.0 * (1.0 - FADE_BAND / 2.0));
        assert_eq!(
            mid,
            LevelState {
                level: 0,
                step: FADE_STEPS / 2
            }
        );
        let fades: Vec<_> = mid.draws().collect();
        assert_eq!(fades, vec![(0, 0.5), (1, -0.5)]);
        // At the switch the next level is whole, and stays whole until its own band.
        assert_eq!(at(60.0), LevelState { level: 1, step: 0 });
        assert_eq!(at(150.0), LevelState { level: 1, step: 0 });
        assert_eq!(at(150.0).draws().collect::<Vec<_>>(), vec![(1, 1.0)]);
        // The last level never fades out.
        assert_eq!(at(1000.0), LevelState { level: 2, step: 0 });
        // Fewer levels than switches: the last one stays.
        assert_eq!(
            levels_at(&switch, 2, 199.0),
            LevelState { level: 1, step: 0 }
        );
        // The step only grows with the distance across a band.
        let steps: Vec<u8> = (0..=100).map(|i| at(55.0 + i as f32 * 0.05).step).collect();
        assert!(steps.windows(2).all(|w| w[1] >= w[0] || w[1] == 0));
    }

    /// A flat lattice over the chunk at the origin, 64 m across.
    fn lattice(resolution: u32) -> Vec<f32> {
        let step = 64.0 / resolution as f32;
        (0..=resolution)
            .flat_map(|row| {
                (0..=resolution).flat_map(move |column| {
                    [column as f32 * step - 32.0, 0.0, row as f32 * step - 32.0]
                })
            })
            .collect()
    }

    #[test]
    fn crowns_shade_the_grass_by_how_densely_they_leaf() {
        // A grown beech and a grown birch, apart, and a bush.
        let trees = [
            instance([-12.0, 0.0, 0.0], 1.5, Some(TreeSpecies::Beech)),
            instance([12.0, 0.0, 0.0], 1.5, Some(TreeSpecies::Birch)),
        ];
        let shrubs = [instance([0.0, 0.0, 12.0], 0.6, None)];
        let planted = plants(&trees, &shrubs);
        let positions = lattice(32);
        let shaded = shade(&positions, 64.0, 32, &planted);
        let at =
            |x: f32, z: f32| shaded[((z + 32.0) / 2.0) as usize * 33 + ((x + 32.0) / 2.0) as usize];
        // Deep under the beech, light under the birch, open beside and under the bush.
        assert!(at(-12.0, 0.0) > 0.85, "{}", at(-12.0, 0.0));
        assert!((0.3..0.4).contains(&at(12.0, 0.0)), "{}", at(12.0, 0.0));
        assert_eq!(at(0.0, 0.0), 0.0);
        assert_eq!(at(0.0, 12.0), 0.0);
        // A coarse lattice sees each cell's mean shade: less than at the trunk, more than none.
        let coarse = shade(&lattice(8), 64.0, 8, &planted);
        let beech = coarse[4 * 9 + 2];
        assert!(beech > 0.1 && beech < at(-12.0, 0.0), "{beech}");
        // No crown reaches a chunk's border, so the border's vertices, open by rule, are open
        // in fact, from both chunks.
        let world = WorldConfig::from_seed_text("green hills");
        let config = ChunkConfig::new(64.0, 32).unwrap();
        for x in -2..=0 {
            let chunk = generate_chunk(world, ChunkCoord::new(x, -1), config).unwrap();
            let crowns = shading_crowns(&plants(&chunk.trees, &[]));
            assert!(!crowns.is_empty());
            for (vertex, p) in chunk.positions.chunks_exact(3).enumerate() {
                let (row, column) = (vertex / 33, vertex % 33);
                if row == 0 || column == 0 || row == 32 || column == 32 {
                    assert_eq!(light_under(&crowns, p[0], p[2]), 1.0);
                }
            }
        }
    }
}
