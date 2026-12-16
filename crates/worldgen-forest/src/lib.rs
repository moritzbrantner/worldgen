//! The forests (#155): worldgen-core's trees and shrubs drawn from asset-tooling's Greyhaven kits
//! instead of shared primitives, as render-engine's vegetation benchmark draws worldgen's
//! synthetic valley (render-engine `examples/vegetation.rs`).
//!
//! - **Species to kit entries.** Each tree carries the species worldgen-core grew there from the
//!   ground's ecology ([`worldgen_core::tree_species`]); [`plant_tree`] maps it to a kit entry,
//!   a young or windswept one for the smallest trees. A few of the largest oaks and beeches are
//!   the old-growth kit's ancient oak, beech or yew ([`plant_tree`]).
//! - **Bushes.** Shrubs are `woodland-bushes`' hazel, holly, bramble, hawthorn, juniper and elder,
//!   chosen by the trees around them ([`plant_shrub`]): juniper and holly under conifers, elder
//!   by the alders of damp ground, hazel and holly under broadleaves, hawthorn and bramble in the
//!   open.
//! - **Understory.** Under each tree [`understory`] lays the forest floor from the forest-floor,
//!   old-growth and deadwood kits: ferns, bracken, bluebells, wood anemones, mushrooms and leaf
//!   litter by the tree's species, surface roots at the feet of grown broadleaves, and now and
//!   then a fallen log, a stump or a pile of branches, set on the chunk's drawn ground.
//! - **Individuals.** Every tree entry has three individuals with their own silhouettes
//!   (`<key>`, `<key>-2`, `<key>-3`, asset-tooling#987); a hash of the placement picks one, and
//!   a lighter or darker, warmer or cooler tint.
//! - **Levels of detail.** The kits' levels switch at the distances their descriptor declares
//!   for an unscaled instance at 60° (`referenceMaxDistance`), scaled by the instance and the
//!   quality profile ([`lod_scale`]), with a dithered cross-fade over the last [`FADE_BAND`] of
//!   each switch distance ([`levels_at`]).
//!
//! Planting has no renderer types, so the browser's generation worker plants a chunk through
//! `worldgen-wasm` for the WebGL 2 lane; `worldgen-scene`'s forest layer draws plants through
//! render-engine for the native viewer and the browser's WebGPU lane. Presentation only:
//! placement, scale and collision stay worldgen-core's.

use glam::{Mat4, Quat, Vec3};
use worldgen_core::{BuildingPlacement, ChunkSnapshot, TreeSpecies, WorldInstance};

pub mod overgrowth;

pub use overgrowth::overgrowth;

/// The kits the forests draw from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum KitName {
    /// `greyhaven-trees`: the broadleaves.
    Trees,
    /// `greyhaven-pines`: the conifers.
    Pines,
    /// `greyhaven-nature`: its bushes, kept as entries for older consumers; no shrub takes them.
    Nature,
    /// `woodland-bushes`: the shrubs.
    WoodlandBushes,
    /// `greyhaven-old-growth`: ancient trees, surface roots, mossy branches and ferns.
    OldGrowth,
    /// `greyhaven-forest-floor`: ferns, bracken, flowers, mushrooms and leaf litter.
    ForestFloor,
    /// `greyhaven-deadwood`: logs, stumps, a root plate and branches.
    Deadwood,
    /// `ivy`: wall patches, runners, corner and column wraps and ground creepers
    /// ([`overgrowth`]).
    Ivy,
    /// `moss`: caps, rings, strips and mats for rocks, tree feet, foundations and damp ground
    /// ([`overgrowth`]).
    Moss,
}

impl KitName {
    pub const ALL: [Self; 9] = [
        Self::Trees,
        Self::Pines,
        Self::Nature,
        Self::WoodlandBushes,
        Self::OldGrowth,
        Self::ForestFloor,
        Self::Deadwood,
        Self::Ivy,
        Self::Moss,
    ];

    /// Its release, and its directory under the page's `public/kits`.
    pub fn release(self) -> &'static str {
        match self {
            Self::Trees => "greyhaven-trees",
            Self::Pines => "greyhaven-pines",
            Self::Nature => "greyhaven-nature",
            Self::WoodlandBushes => "woodland-bushes",
            Self::OldGrowth => "greyhaven-old-growth",
            Self::ForestFloor => "greyhaven-forest-floor",
            Self::Deadwood => "greyhaven-deadwood",
            Self::Ivy => "ivy",
            Self::Moss => "moss",
        }
    }
}

/// What a model is in the forest, which sets how it is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Role {
    /// A tree: its crown volume, its shell's shadow in the far cascades, its bark detail; it
    /// shades the grass.
    Tree,
    /// A bush: its crown volume; it casts into the near cascades only.
    Bush,
    /// Ground cover: ferns, flowers, litter and roots. No crown; cards flutter, the rest stays
    /// still; it casts into the near cascades only.
    Cover,
    /// Dead wood: logs, stumps and branches. No crown and no wind; bark detail; it casts into
    /// the near cascades only.
    Wood,
    /// Ivy on the trunks and walls and creeping over the ground ([`overgrowth`]): drawn as ground
    /// cover (its leaf cards flutter, no crown, the near cascades only); it clears no grass.
    Climber,
    /// Moss on rocks, feet, foundations and damp ground ([`overgrowth`]): flat mats drawn in the
    /// kit's material as it states it (no wind, no fading as the cards turn edge-on, which would
    /// hide a mat seen from eye height); the near cascades only; it clears no grass.
    Mat,
}

impl Role {
    /// Whether it is ivy or moss ([`overgrowth`]).
    pub fn is_overgrowth(self) -> bool {
        matches!(self, Self::Climber | Self::Mat)
    }
}

/// One kit entry the forests draw: its kit, its key (the first individual's), how many
/// individuals the kit has of it and what it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    pub kit: KitName,
    pub key: &'static str,
    pub individuals: u8,
    pub role: Role,
}

const fn tree(key: &'static str) -> Entry {
    Entry {
        kit: KitName::Trees,
        key,
        individuals: 3,
        role: Role::Tree,
    }
}

const fn pine(key: &'static str) -> Entry {
    Entry {
        kit: KitName::Pines,
        key,
        individuals: 3,
        role: Role::Tree,
    }
}

const fn bush(key: &'static str) -> Entry {
    Entry {
        kit: KitName::Nature,
        key,
        individuals: 1,
        role: Role::Bush,
    }
}

const fn woodland(key: &'static str) -> Entry {
    Entry {
        kit: KitName::WoodlandBushes,
        key,
        individuals: 1,
        role: Role::Bush,
    }
}

const fn ancient(key: &'static str) -> Entry {
    Entry {
        kit: KitName::OldGrowth,
        key,
        individuals: 1,
        role: Role::Tree,
    }
}

const fn cover(kit: KitName, key: &'static str) -> Entry {
    Entry {
        kit,
        key,
        individuals: 1,
        role: Role::Cover,
    }
}

const fn wood(key: &'static str) -> Entry {
    Entry {
        kit: KitName::Deadwood,
        key,
        individuals: 1,
        role: Role::Wood,
    }
}

const fn overgrown(kit: KitName, key: &'static str) -> Entry {
    Entry {
        kit,
        key,
        individuals: 1,
        role: match kit {
            KitName::Moss => Role::Mat,
            _ => Role::Climber,
        },
    }
}

/// Every entry the forests draw, by index ([`Model::entry`]).
pub const ENTRIES: [Entry; 60] = [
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
    woodland("woodland-bushes.kit.hazel-1"),
    woodland("woodland-bushes.kit.hazel-2"),
    woodland("woodland-bushes.kit.holly-1"),
    woodland("woodland-bushes.kit.holly-2"),
    woodland("woodland-bushes.kit.bramble-1"),
    woodland("woodland-bushes.kit.bramble-2"),
    woodland("woodland-bushes.kit.hawthorn-1"),
    woodland("woodland-bushes.kit.hawthorn-2"),
    woodland("woodland-bushes.kit.juniper-1"),
    woodland("woodland-bushes.kit.juniper-2"),
    woodland("woodland-bushes.kit.elder-1"),
    woodland("woodland-bushes.kit.elder-2"),
    ancient("greyhaven-old-growth.kit.ancient-oak"),
    ancient("greyhaven-old-growth.kit.ancient-beech"),
    ancient("greyhaven-old-growth.kit.ancient-yew"),
    cover(
        KitName::OldGrowth,
        "greyhaven-old-growth.kit.roots-trunk-ring",
    ),
    cover(KitName::OldGrowth, "greyhaven-old-growth.kit.roots-sprawl"),
    cover(
        KitName::OldGrowth,
        "greyhaven-old-growth.kit.branches-mossy",
    ),
    cover(
        KitName::OldGrowth,
        "greyhaven-old-growth.kit.fern-hartstongue",
    ),
    cover(
        KitName::OldGrowth,
        "greyhaven-old-growth.kit.fern-hartstongue-small",
    ),
    cover(KitName::OldGrowth, "greyhaven-old-growth.kit.fern-polypody"),
    cover(KitName::ForestFloor, "greyhaven-forest-floor.kit.fern"),
    cover(
        KitName::ForestFloor,
        "greyhaven-forest-floor.kit.fern-large",
    ),
    cover(KitName::ForestFloor, "greyhaven-forest-floor.kit.bracken"),
    cover(KitName::ForestFloor, "greyhaven-forest-floor.kit.bluebells"),
    cover(
        KitName::ForestFloor,
        "greyhaven-forest-floor.kit.wood-anemone",
    ),
    cover(KitName::ForestFloor, "greyhaven-forest-floor.kit.mushrooms"),
    cover(
        KitName::ForestFloor,
        "greyhaven-forest-floor.kit.leaf-litter",
    ),
    wood("greyhaven-deadwood.kit.log-oak"),
    wood("greyhaven-deadwood.kit.log-pine"),
    wood("greyhaven-deadwood.kit.log-hollow"),
    wood("greyhaven-deadwood.kit.stump-oak"),
    wood("greyhaven-deadwood.kit.stump-pine"),
    wood("greyhaven-deadwood.kit.root-plate"),
    wood("greyhaven-deadwood.kit.branch-pile"),
    wood("greyhaven-deadwood.kit.branches-scatter"),
    overgrown(KitName::Ivy, "ivy.kit.wall-patch"),
    overgrown(KitName::Ivy, "ivy.kit.runner"),
    overgrown(KitName::Ivy, "ivy.kit.corner-wrap"),
    overgrown(KitName::Ivy, "ivy.kit.column-wrap"),
    overgrown(KitName::Ivy, "ivy.kit.ground-creeper"),
    overgrown(KitName::Moss, "moss.kit.top-cap"),
    overgrown(KitName::Moss, "moss.kit.foot-ring"),
    overgrown(KitName::Moss, "moss.kit.step-strip"),
    overgrown(KitName::Moss, "moss.kit.corner-strip"),
    overgrown(KitName::Moss, "moss.kit.ground-mat"),
    overgrown(KitName::Moss, "moss.kit.scatter"),
];

/// What a forest model's kit declares of its fit, as placement reads it (#205): its footprint
/// (`assets[].footprint`) and, for the ivy and moss pieces fitted to a host, the length they are
/// sized for (`assets[].fit`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PieceFit {
    /// Width along its x, depth along its z and height (m, unscaled).
    pub footprint: [f32; 3],
    /// The length its `fit` declares it is sized for (m, unscaled), by how it attaches: a
    /// column's `radius` (`column-wrap`), a corner's `front` (`corner-wrap`) and the `halfWidth`
    /// of the stone or trunk a foot ring rings (`foot-ring`); 0 for every other piece.
    pub fitted: f32,
    /// Bark radii at foot and middle, then the signed local X/Z offset.
    pub trunk: Option<[f32; 4]>,
}

/// What the forests' kits declare of each model's fit, as placement reads it (#205): its
/// [`PieceFit`]. Generation reads no kit: the apps read the fits through render-engine's kit
/// reader where they load the kits (`worldgen_scene::forest::plant_fit`) and hand them over as
/// these plain numbers, natively to the generation pool and in the browser to the generation
/// worker ([`Self::to_floats`]). Placement is deterministic for a given seed, configuration and
/// table. There is no default table: without the forests' kits nothing is planted.
#[derive(Clone, Debug, PartialEq)]
pub struct PlantFit {
    /// By [`Model::index`].
    pieces: Vec<PieceFit>,
}

/// A trunk's flare (m, unscaled), which no kit declares: how far a tree's foot spreads over the
/// ground ([`PlantFit::reach`]).
const TRUNK_FLARE: f32 = 0.45;

/// An ancient tree's flare (m, unscaled): its buttresses.
const ANCIENT_FLARE: f32 = 1.0;

/// The narrowest piece of the understory (the wider side of its footprint, m, unscaled) that
/// clears any grass ([`PlantFit::floor_footprint`]): hart's-tongue and mushrooms are smaller.
const FLOOR_PIECE: f32 = 1.0;

impl PlantFit {
    /// Floats per model in [`Self::to_floats`]: its footprint's width, depth and height, and its
    /// fitted length and four trunk measurements (zero when absent).
    pub const FLOATS: usize = 8;

    /// The fit `piece` gives every model of [`Model::all`].
    pub fn from_fn(piece: impl FnMut(Model) -> PieceFit) -> Self {
        Self {
            pieces: Model::all().map(piece).collect(),
        }
    }

    /// The table as the browser hands it to its generation worker: [`Self::FLOATS`] per model,
    /// in [`Model::all`]'s order.
    pub fn to_floats(&self) -> Vec<f32> {
        self.pieces
            .iter()
            .flat_map(|p| {
                let [width, depth, height] = p.footprint;
                {
                    let [foot, middle, x, z] = p.trunk.unwrap_or_default();
                    [width, depth, height, p.fitted, foot, middle, x, z]
                }
            })
            .collect()
    }

    /// The table [`Self::to_floats`] gave, or why `floats` is not one.
    pub fn from_floats(floats: &[f32]) -> Result<Self, String> {
        let models = Model::all().count();
        if floats.len() != models * Self::FLOATS {
            return Err(format!(
                "a plant fit has {} floats, not {}",
                models * Self::FLOATS,
                floats.len()
            ));
        }
        for row in floats.chunks_exact(Self::FLOATS) {
            if row.iter().any(|v| !v.is_finite())
                || row[..6].iter().any(|v| *v < 0.0)
                || (row[4..] != [0.0; 4] && (row[4] == 0.0 || row[5] == 0.0))
            {
                return Err(format!("invalid plant fit {row:?}"));
            }
        }
        Ok(Self {
            pieces: floats
                .chunks_exact(Self::FLOATS)
                .map(|f| PieceFit {
                    footprint: [f[0], f[1], f[2]],
                    fitted: f[3],
                    trunk: (f[4] > 0.0).then_some([f[4], f[5], f[6], f[7]]),
                })
                .collect(),
        })
    }

    /// What `model`'s kit declares of its fit.
    pub fn piece(&self, model: Model) -> PieceFit {
        self.pieces[model.index()]
    }

    /// The footprint `model`'s kit declares: width along its x and depth along its z (m,
    /// unscaled).
    pub fn footprint(&self, model: Model) -> [f32; 2] {
        let [width, depth, _] = self.piece(model).footprint;
        [width, depth]
    }

    /// Half the wider side of `model`'s footprint (m, unscaled).
    fn half_width(&self, model: Model) -> f32 {
        let [width, depth] = self.footprint(model);
        0.5 * width.max(depth)
    }

    /// How far (m, unscaled) `model`'s foot spreads from its origin over the ground: half the
    /// wider side of a bush's footprint, a trunk's flare for a tree, nothing for the understory,
    /// which [`understory`] sets on the drawn ground itself. [`root`] lowers a plant on sloping
    /// ground so this much of its foot meets the ground ([`Ground::foot`]).
    pub fn reach(&self, model: Model) -> f32 {
        match (model.role(), model.entry().kit) {
            (Role::Tree, KitName::OldGrowth) => ANCIENT_FLARE,
            (Role::Tree, _) => TRUNK_FLARE,
            (Role::Bush, _) => self.half_width(model),
            (Role::Cover | Role::Wood | Role::Climber | Role::Mat, _) => 0.0,
        }
    }

    /// How far (m, unscaled) a tree's crown spreads about its trunk: half the wider side of its
    /// footprint. The litter lies under it ([`canopy`]) and it shades the grass ([`shade`]).
    pub fn crown_reach(&self, model: Model) -> f32 {
        self.half_width(model)
    }

    /// An understory piece's footprint, `None` for pieces too small to clear any grass
    /// ([`FLOOR_PIECE`]) and for trees and bushes.
    fn floor_footprint(&self, model: Model) -> Option<[f32; 2]> {
        let [width, depth] = self.footprint(model);
        (matches!(model.role(), Role::Cover | Role::Wood) && width.max(depth) >= FLOOR_PIECE)
            .then_some([width, depth])
    }
}

/// The index in [`ENTRIES`] of the entry keyed `key` (`<kit>.kit.<piece>`).
///
/// # Panics
/// If no entry has that key: the tables below name only [`ENTRIES`]' keys, which a test checks.
fn entry_of(key: &str) -> usize {
    ENTRIES
        .iter()
        .position(|e| e.key == key)
        .unwrap_or_else(|| panic!("no forest entry {key}"))
}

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

    /// Its place in [`Self::all`].
    pub fn index(self) -> usize {
        let before: usize = ENTRIES[..usize::from(self.entry)]
            .iter()
            .map(|e| usize::from(e.individuals))
            .sum();
        before + usize::from(self.individual) - 1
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

    pub fn role(self) -> Role {
        self.entry().role
    }

    pub fn is_bush(self) -> bool {
        self.role() == Role::Bush
    }

    /// Whether it is a tree, whose crown shades the ground and casts its shell far.
    pub fn is_tree(self) -> bool {
        self.role() == Role::Tree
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

/// From this size (0..1 of worldgen-core's tree scale range) an oak or beech may be an ancient
/// one: the largest fifth.
pub const ANCIENT_SIZE: f32 = 0.8;

/// The share of those that are: about one oak or beech in thirty is ancient.
pub const ANCIENT_SHARE: f32 = 0.16;

/// worldgen-core's tree size, 0..1: its scale is 0.58 + size · 1.2 in the forests, · 0.72
/// elsewhere.
fn tree_size(tree: &WorldInstance) -> f32 {
    ((tree.scale - 0.58) / 1.2).clamp(0.0, 1.0)
}

/// A tree's plant, or `None` without a species (#155). A few of the largest oaks are the
/// old-growth kit's ancient oak, and of the largest beeches its ancient beech or, in their
/// shade, an ancient yew ([`ANCIENT_SIZE`], [`ANCIENT_SHARE`]); they are drawn a little smaller
/// than the kit's 16–25 m so their crowns stand among their neighbours'.
pub fn plant_tree(tree: &WorldInstance) -> Option<Plant> {
    let species = tree.species?;
    let size = tree_size(tree);
    if size >= ANCIENT_SIZE && hash(tree.position, 7) < ANCIENT_SHARE {
        let key = match species {
            TreeSpecies::Oak => Some("greyhaven-old-growth.kit.ancient-oak"),
            TreeSpecies::Beech if hash(tree.position, 8) < 0.3 => {
                Some("greyhaven-old-growth.kit.ancient-yew")
            }
            TreeSpecies::Beech => Some("greyhaven-old-growth.kit.ancient-beech"),
            _ => None,
        };
        if let Some(key) = key {
            let scale = 0.62 + 0.2 * (size - ANCIENT_SIZE) / (1.0 - ANCIENT_SIZE);
            return Some(place(tree, entry_of(key), scale));
        }
    }
    let [grown, young] = species_entries(species);
    let (entry, scale) = if size < YOUNG && young != grown {
        (young, 0.85 + size * 0.75)
    } else {
        (grown, 0.8 + size * 0.35)
    };
    Some(place(tree, entry, scale))
}

/// How far (m) a shrub looks for the tree it grows by.
const SHRUB_NEIGHBOURHOOD: f32 = 9.0;

/// A shrub's plant: a woodland bush, chosen by the nearest tree within
/// [`SHRUB_NEIGHBOURHOOD`] of it: juniper or holly under conifers, elder or hazel by alders
/// (damp ground), hazel or bramble by birches, holly or hazel under oaks and beeches, and in the
/// open hawthorn, bramble or elder. Each kind's two variants alternate by a hash; the kit's
/// bushes are life-sized, so they are scaled 0.75 to 1.2.
pub fn plant_shrub(shrub: &WorldInstance, trees: &[WorldInstance]) -> Plant {
    // worldgen-core's shrub scale: 0.24 + size · 0.48.
    let size = ((shrub.scale - 0.24) / 0.48).clamp(0.0, 1.0);
    let [x, _, z] = shrub.position;
    let nearest = trees
        .iter()
        .filter_map(|t| {
            let d = ((t.position[0] - x).powi(2) + (t.position[2] - z).powi(2)).sqrt();
            Some((d, t.species?))
        })
        .filter(|&(d, _)| d < SHRUB_NEIGHBOURHOOD)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, species)| species);
    let pick = hash(shrub.position, 5);
    let kind = match nearest {
        Some(TreeSpecies::ScotsPine | TreeSpecies::Spruce) => {
            if pick < 0.7 {
                "juniper"
            } else {
                "holly"
            }
        }
        Some(TreeSpecies::Alder) => {
            if pick < 0.6 {
                "elder"
            } else {
                "hazel"
            }
        }
        Some(TreeSpecies::Birch) => {
            if pick < 0.55 {
                "hazel"
            } else {
                "bramble"
            }
        }
        Some(TreeSpecies::Oak | TreeSpecies::Beech) => {
            if pick < 0.45 {
                "holly"
            } else {
                "hazel"
            }
        }
        None => {
            if pick < 0.45 {
                "hawthorn"
            } else if pick < 0.8 {
                "bramble"
            } else {
                "elder"
            }
        }
    };
    let variant = 1 + usize::from(hash(shrub.position, 9) >= 0.5);
    let entry = entry_of(&format!("woodland-bushes.kit.{kind}-{variant}"));
    place(shrub, entry, 0.75 + size * 0.45)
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
        .chain(shrubs.iter().map(|shrub| plant_shrub(shrub, trees)))
        .collect()
}

/// The ground a chunk's understory stands on: its lattice as it is drawn (`positions`, x, y, z
/// each, row-major along +Z with `resolution + 1` vertices a side; the cells split along their
/// `b`–`c` diagonal, as the chunk's `indices` and the Rapier heightfield do), its buildings,
/// whose clearings stay bare, and what the ivy and moss grow on and by ([`overgrowth`]): its
/// rocks, and per lattice vertex its wetness (1 under water) and biome.
#[derive(Clone, Copy, Debug)]
pub struct Ground<'a> {
    pub positions: &'a [f32],
    pub resolution: u32,
    pub buildings: &'a [BuildingPlacement],
    pub rocks: &'a [WorldInstance],
    pub wetness: &'a [f32],
    pub biomes: &'a [u8],
}

impl<'a> Ground<'a> {
    pub fn of(chunk: &'a ChunkSnapshot) -> Self {
        Self {
            positions: &chunk.positions,
            resolution: chunk.config.resolution,
            buildings: &chunk.buildings,
            rocks: &chunk.rocks,
            wetness: &chunk.wetness,
            biomes: &chunk.biomes,
        }
    }

    /// The lattice's first vertex (x, z) and its step (m); `None` for a degenerate lattice.
    fn frame(&self) -> Option<(f32, f32, f32)> {
        let side = self.resolution as usize + 1;
        if self.resolution == 0 || self.positions.len() < side * side * 3 {
            return None;
        }
        let step = self.positions[3] - self.positions[0];
        (step > 0.0).then_some((self.positions[0], self.positions[2], step))
    }

    /// The drawn ground's height and normal at `(x, z)`, `None` off the lattice.
    pub fn sample(&self, x: f32, z: f32) -> Option<(f32, Vec3)> {
        self.sample_every(1, x, z)
    }

    /// Every how many vertices the lattice holds the [`COARSE_STEP`] lattice's, `None` where
    /// it does not hold it whole.
    fn coarse_stride(&self) -> Option<usize> {
        let (_, _, step) = self.frame()?;
        let stride = (COARSE_STEP / step).round().max(1.0) as usize;
        let exact = (stride as f32 * step - COARSE_STEP).abs() < 1e-3;
        (exact && (self.resolution as usize).is_multiple_of(stride)).then_some(stride)
    }

    /// The ground's height and normal at `(x, z)` on the [`COARSE_STEP`] lattice the chunk's
    /// finer lattices all hold: the same at every level of detail, so what [`overgrowth`]
    /// decides by it is. `None` off the lattice or where it does not hold that lattice.
    pub fn coarse(&self, x: f32, z: f32) -> Option<(f32, Vec3)> {
        self.sample_every(self.coarse_stride()?, x, z)
    }

    /// The wettest of the [`COARSE_STEP`] lattice's vertices round `(x, z)` (1 under water),
    /// the same at every level of detail; 1 off the lattice.
    pub fn coarse_wetness(&self, x: f32, z: f32) -> f32 {
        self.coarse_corners(x, z)
            .and_then(|corners| {
                corners
                    .into_iter()
                    .map(|i| self.wetness.get(i).copied())
                    .try_fold(0.0f32, |wet, w| Some(wet.max(w?)))
            })
            .unwrap_or(1.0)
    }

    /// Whether any of the [`COARSE_STEP`] lattice's vertices round `(x, z)` is of `biome`
    /// (`worldgen_core::Biome` as a byte).
    pub fn coarse_biome(&self, x: f32, z: f32, biome: u8) -> bool {
        self.coarse_corners(x, z).is_some_and(|corners| {
            corners
                .into_iter()
                .any(|i| self.biomes.get(i) == Some(&biome))
        })
    }

    /// The four vertices of the [`COARSE_STEP`] lattice's cell under `(x, z)`, as indices
    /// into the chunk's per-vertex fields.
    fn coarse_corners(&self, x: f32, z: f32) -> Option<[usize; 4]> {
        let stride = self.coarse_stride()?;
        let (x0, z0, step) = self.frame()?;
        let cells = self.resolution as usize / stride;
        let big = step * stride as f32;
        let (fx, fz) = ((x - x0) / big, (z - z0) / big);
        if !(0.0..=cells as f32).contains(&fx) || !(0.0..=cells as f32).contains(&fz) {
            return None;
        }
        let (c, r) = ((fx as usize).min(cells - 1), (fz as usize).min(cells - 1));
        let side = self.resolution as usize + 1;
        let at = |r: usize, c: usize| r * stride * side + c * stride;
        Some([at(r, c), at(r, c + 1), at(r + 1, c), at(r + 1, c + 1)])
    }

    /// [`Self::sample`] on the lattice of every `stride`th vertex.
    fn sample_every(&self, stride: usize, x: f32, z: f32) -> Option<(f32, Vec3)> {
        let (x0, z0, fine) = self.frame()?;
        let step = fine * stride as f32;
        let last = self.resolution as usize / stride;
        if last == 0 {
            return None;
        }
        let (fx, fz) = ((x - x0) / step, (z - z0) / step);
        if !(0.0..=last as f32).contains(&fx) || !(0.0..=last as f32).contains(&fz) {
            return None;
        }
        let (column, row) = ((fx as usize).min(last - 1), (fz as usize).min(last - 1));
        let (u, v) = (fx - column as f32, fz - row as f32);
        let side = self.resolution as usize + 1;
        let h = |r: usize, c: usize| self.positions[(r * stride * side + c * stride) * 3 + 1];
        let (a, b, c, d) = (
            h(row, column),
            h(row, column + 1),
            h(row + 1, column),
            h(row + 1, column + 1),
        );
        let (height, dx, dz) = if u + v <= 1.0 {
            (a + u * (b - a) + v * (c - a), b - a, c - a)
        } else {
            (d + (1.0 - u) * (c - d) + (1.0 - v) * (b - d), d - c, d - b)
        };
        Some((height, Vec3::new(-dx / step, 1.0, -dz / step).normalize()))
    }

    /// Where a plant whose foot spreads `reach` metres from `(x, z)` stands on the drawn
    /// ground: the drawn height at `(x, z)`, lowered to the lowest drawn ground under the lower
    /// rim of its foot (eight points round it at [`FOOT_RING`] of its reach), at most
    /// [`FOOT_SINK`] of its reach, so on a slope its downhill side meets the ground instead of
    /// hanging over it, and a fold of the lattice under it does not lift it. `None` off the
    /// lattice.
    pub fn foot(&self, x: f32, z: f32, reach: f32) -> Option<f32> {
        let (centre, _) = self.sample(x, z)?;
        if reach <= 0.0 {
            return Some(centre);
        }
        let lowest = (0..8)
            .filter_map(|i| {
                let ring = FOOT_RING * reach;
                let angle = i as f32 * std::f32::consts::FRAC_PI_4;
                self.sample(x + ring * angle.cos(), z + ring * angle.sin())
            })
            .map(|(height, _)| height)
            .fold(centre, f32::min);
        Some(centre - (centre - lowest).min(FOOT_SINK * reach))
    }

    /// Whether a building's clearing, `margin` wider, covers `(x, z)`.
    fn built(&self, x: f32, z: f32, margin: f32) -> bool {
        self.buildings.iter().any(|b| b.clears(x, z, margin))
    }
}

/// The lattice step (m) of a chunk's coarsest ring, which its finer lattices hold every 2nd or
/// 4th vertex of ([`Ground::coarse`]).
pub const COARSE_STEP: f32 = 8.0;

/// Where [`Ground::foot`] looks for the lowest ground under a plant's foot, as a share of its
/// reach: its lower leaves on the downhill side.
pub const FOOT_RING: f32 = 0.4;

/// The most [`Ground::foot`] lowers a plant, as a share of its reach: 0.5 m for a grown hazel.
/// Deeper, a bush on a bank's lip vanishes into the bank and the grass in front of it.
pub const FOOT_SINK: f32 = 0.3;

/// `plant` set on the ground that is drawn: its base moved, height only, to
/// [`Ground::foot`] of its model's [`PlantFit::reach`] at its scale. worldgen-core roots its trees
/// and shrubs on the exact surface, which the chunk's lattice draws as flat triangles 2, 4 or
/// 8 m across: between its vertices the two differ by up to a metre or more on folded ground,
/// so a plant stood on the one floated over or sank into the other. The plant's model, turn,
/// scale and tint are still hashed from worldgen-core's placement, so they are the same at every
/// level of detail of its chunk. A plant off the lattice keeps its height.
pub fn root(mut plant: Plant, ground: &Ground, fit: &PlantFit) -> Plant {
    let reach = fit.reach(plant.model) * plant.scale;
    if let Some(height) = ground.foot(plant.origin.x, plant.origin.z, reach) {
        plant.origin.y = height;
        plant.world_from_local.w_axis.y = height;
    }
    plant
}

/// A chunk's trees and shrubs planted ([`plant_tree`], [`plant_shrub`]) and set on `ground`
/// ([`root`]) by `fit`: one entry per tree (`None` for a tree without a species, which no kit
/// draws) and one per shrub, in their order.
pub fn rooted(
    trees: &[WorldInstance],
    shrubs: &[WorldInstance],
    ground: &Ground,
    fit: &PlantFit,
) -> (Vec<Option<Plant>>, Vec<Plant>) {
    (
        trees
            .iter()
            .map(|tree| plant_tree(tree).map(|plant| root(plant, ground, fit)))
            .collect(),
        shrubs
            .iter()
            .map(|shrub| root(plant_shrub(shrub, trees), ground, fit))
            .collect(),
    )
}

/// The coarsest lattice step (m) that carries an understory: the two nearer rings' chunks
/// (2 and 4 m). Ground cover ends at 60 m and the coarser ring starts farther out.
pub const UNDERSTORY_STEP: f32 = 4.0;

/// The steepest ground (its normal's height) an understory piece lies on.
const UNDERSTORY_SLOPE: f32 = 0.72;

/// How far (m) below its tree's foot a piece may lie: no further down a bank.
const UNDERSTORY_DROP: f32 = 1.2;

/// A weighted choice among entry keys.
type Weights = &'static [(&'static str, f32)];

const BROADLEAF_COVER: Weights = &[
    ("greyhaven-forest-floor.kit.leaf-litter", 0.22),
    ("greyhaven-forest-floor.kit.fern", 0.16),
    ("greyhaven-forest-floor.kit.bluebells", 0.13),
    ("greyhaven-forest-floor.kit.wood-anemone", 0.12),
    ("greyhaven-forest-floor.kit.fern-large", 0.1),
    ("greyhaven-forest-floor.kit.bracken", 0.07),
    ("greyhaven-forest-floor.kit.mushrooms", 0.06),
    ("greyhaven-old-growth.kit.fern-hartstongue", 0.06),
    ("greyhaven-old-growth.kit.fern-hartstongue-small", 0.04),
    ("greyhaven-old-growth.kit.fern-polypody", 0.04),
];

/// Alders stand on damp ground: big ferns and hart's-tongue.
const ALDER_COVER: Weights = &[
    ("greyhaven-forest-floor.kit.fern-large", 0.3),
    ("greyhaven-old-growth.kit.fern-hartstongue", 0.25),
    ("greyhaven-forest-floor.kit.fern", 0.2),
    ("greyhaven-old-growth.kit.fern-hartstongue-small", 0.1),
    ("greyhaven-forest-floor.kit.leaf-litter", 0.15),
];

/// Birches stand on poorer, open ground: bracken.
const BIRCH_COVER: Weights = &[
    ("greyhaven-forest-floor.kit.bracken", 0.4),
    ("greyhaven-forest-floor.kit.fern", 0.2),
    ("greyhaven-forest-floor.kit.leaf-litter", 0.15),
    ("greyhaven-forest-floor.kit.wood-anemone", 0.1),
    ("greyhaven-forest-floor.kit.mushrooms", 0.15),
];

/// Under conifers: no broadleaf litter or spring flowers.
const CONIFER_COVER: Weights = &[
    ("greyhaven-forest-floor.kit.fern-large", 0.27),
    ("greyhaven-forest-floor.kit.bracken", 0.25),
    ("greyhaven-old-growth.kit.fern-polypody", 0.15),
    ("greyhaven-forest-floor.kit.fern", 0.15),
    ("greyhaven-forest-floor.kit.mushrooms", 0.1),
    ("greyhaven-deadwood.kit.branches-scatter", 0.08),
];

const BROADLEAF_WOOD: Weights = &[
    ("greyhaven-deadwood.kit.log-oak", 0.24),
    ("greyhaven-deadwood.kit.stump-oak", 0.22),
    ("greyhaven-deadwood.kit.branch-pile", 0.14),
    ("greyhaven-deadwood.kit.branches-scatter", 0.14),
    ("greyhaven-deadwood.kit.log-hollow", 0.1),
    ("greyhaven-old-growth.kit.branches-mossy", 0.1),
    ("greyhaven-deadwood.kit.root-plate", 0.06),
];

const CONIFER_WOOD: Weights = &[
    ("greyhaven-deadwood.kit.log-pine", 0.4),
    ("greyhaven-deadwood.kit.stump-pine", 0.35),
    ("greyhaven-deadwood.kit.branches-scatter", 0.25),
];

fn choose(weights: Weights, unit: f32) -> &'static str {
    let total: f32 = weights.iter().map(|(_, w)| w).sum();
    let mut at = unit * total;
    for &(key, weight) in weights {
        if at < weight {
            return key;
        }
        at -= weight;
    }
    weights[weights.len() - 1].0
}

/// Whether a piece lies along the ground (litter, roots, branches, logs) rather than standing
/// upright on it (ferns, flowers, mushrooms, stumps, the root plate).
fn lies_flat(key: &str) -> bool {
    ["litter", "roots-", "branch", "log-"]
        .iter()
        .any(|part| key.contains(part))
}

/// The understory under `trees` on `ground` (#155 follow-up): per tree, a hash of its position
/// lays
/// - two or three ground-cover patches 1.2 to 4.5 m from its trunk, by its species (spring
///   flowers, litter and ferns under oaks and beeches, ferns and hart's-tongue by alders, bracken
///   by birches, big ferns and bracken under conifers);
/// - surface roots round the foot of a grown broadleaf (two in five), not of an ancient one,
///   whose own buttresses run into the ground;
/// - now and then (one tree in eight) dead wood 2.5 to 5 m out: a log, a stump, a root plate or
///   branches, oak or pine by the tree;
///
/// each turned and scaled 0.85 to 1.2 as the kits ask, tinted, and set on the chunk's drawn
/// ground: pieces that lie along it tilt with it, upright ones stand. Pieces off the lattice, on
/// steep ground, down a bank or in a building's clearing are left out. A chunk coarser than
/// [`UNDERSTORY_STEP`] has none. Deterministic, a pure function of the trees and the ground.
pub fn understory(trees: &[WorldInstance], ground: &Ground) -> Vec<Plant> {
    let Some((_, _, step)) = ground.frame() else {
        return Vec::new();
    };
    if step > UNDERSTORY_STEP + 1e-3 {
        return Vec::new();
    }
    let mut plants = Vec::new();
    for tree in trees {
        let Some(planted) = plant_tree(tree) else {
            continue;
        };
        let Some(species) = tree.species else {
            continue;
        };
        let p = tree.position;
        let ancient = planted.model.entry().kit == KitName::OldGrowth;
        let reach = 0.85 + 0.3 * tree_size(tree);
        let mut lay = |key: &str, distance: f32, stream: u32| {
            let angle = std::f32::consts::TAU * hash(p, stream);
            let (x, z) = (p[0] + distance * angle.cos(), p[2] + distance * angle.sin());
            let Some((height, normal)) = ground.sample(x, z) else {
                return;
            };
            if normal.y < UNDERSTORY_SLOPE
                || height < p[1] - UNDERSTORY_DROP
                || ground.built(x, z, 0.5)
            {
                return;
            }
            let at = [x, height, z];
            let turn = Quat::from_rotation_y(std::f32::consts::TAU * hash(at, 1));
            let rotation = if lies_flat(key) {
                Quat::from_rotation_arc(Vec3::Y, normal) * turn
            } else {
                turn
            };
            let scale = 0.85 + 0.35 * hash(at, 10);
            let origin = Vec3::from_array(at);
            plants.push(Plant {
                model: Model {
                    entry: entry_of(key) as u8,
                    individual: 1,
                },
                world_from_local: Mat4::from_scale_rotation_translation(
                    Vec3::splat(scale),
                    rotation,
                    origin,
                ),
                origin,
                scale,
                tint: tint(at),
            });
        };
        let cover = match species {
            TreeSpecies::ScotsPine | TreeSpecies::Spruce => CONIFER_COVER,
            TreeSpecies::Alder => ALDER_COVER,
            TreeSpecies::Birch => BIRCH_COVER,
            TreeSpecies::Oak | TreeSpecies::Beech => BROADLEAF_COVER,
        };
        let patches = 2 + usize::from(hash(p, 20) < 0.5);
        for k in 0..patches as u32 {
            let key = choose(cover, hash(p, 21 + 3 * k));
            let distance = (1.2 + 3.3 * hash(p, 22 + 3 * k)) * reach;
            lay(key, distance, 23 + 3 * k);
        }
        let conifer = species.is_conifer();
        if !conifer && !ancient && tree_size(tree) > 0.45 && hash(p, 40) < 0.4 {
            lay("greyhaven-old-growth.kit.roots-trunk-ring", 0.0, 41);
        }
        if ancient {
            lay("greyhaven-old-growth.kit.roots-sprawl", 3.5, 42);
        }
        if hash(p, 43) < 0.125 {
            let wood = if conifer {
                CONIFER_WOOD
            } else {
                BROADLEAF_WOOD
            };
            lay(choose(wood, hash(p, 44)), 2.5 + 2.5 * hash(p, 45), 46);
        }
    }
    plants
}

/// The share of an understory piece's footprint the grass gives way in: its core, so the sward
/// closes round its edges.
pub const FLOOR_CLEARING: f32 = 0.6;

/// The ground the understory among `plants` keeps clear of grass, as the buildings' clearings
/// (`[x, z, half width, half depth, yaw]`, worldgen-core's `in_clearing`): the core of each
/// piece's footprint as `fit` has it ([`FLOOR_CLEARING`]), so ferns, flowers, litter, roots and
/// dead wood show as patches of forest floor instead of drowning in the sward. Trees and bushes
/// clear nothing, nor do pieces too small to.
pub fn floor_clearings(plants: &[Plant], fit: &PlantFit) -> Vec<[f32; 5]> {
    plants
        .iter()
        .filter_map(|p| {
            let [width, depth] = fit.floor_footprint(p.model)?;
            let half = 0.5 * FLOOR_CLEARING * p.scale;
            let x_axis = p.world_from_local.x_axis;
            Some([
                p.origin.x,
                p.origin.z,
                width * half,
                depth * half,
                (-x_axis.z).atan2(x_axis.x),
            ])
        })
        .collect()
}

/// How far beyond its grass clearing an understory piece's litter reaches, as a multiple of the
/// clearing's half extents: full in the clearing, gone at this.
const FLOOR_LITTER_REACH: f32 = 1.7;

/// Per vertex of `positions`, the litter of the crowns of `trees` ([`canopy`]) and of the
/// forest floor's pieces among `understory`: full under each piece's grass clearing
/// ([`floor_clearings`]), fading out over [`FLOOR_LITTER_REACH`] times its extents, so the
/// ground where the grass gives way is leaf litter, not bare soil. 0..=255, as [`canopy`].
pub fn floor_canopy(
    positions: &[f32],
    trees: &[WorldInstance],
    understory: &[Plant],
    fit: &PlantFit,
) -> Vec<u8> {
    let mut litter = canopy(positions, trees, fit);
    let clearings = floor_clearings(understory, fit);
    if clearings.is_empty() {
        return litter;
    }
    // The lattice's border is shared with the neighbouring chunks, which lay their own
    // understory: it keeps the crowns' litter alone (none), so both chunks agree on it.
    let side = ((positions.len() / 3) as f64).sqrt().round() as usize;
    for (vertex, (p, value)) in positions.chunks_exact(3).zip(&mut litter).enumerate() {
        let (row, column) = (vertex / side.max(1), vertex % side.max(1));
        if row == 0 || column == 0 || row + 1 >= side || column + 1 >= side {
            continue;
        }
        let floor = clearings
            .iter()
            .map(|&[cx, cz, hx, hz, yaw]| {
                let (sin, cos) = yaw.sin_cos();
                let (dx, dz) = (p[0] - cx, p[2] - cz);
                let (lx, lz) = (dx * cos - dz * sin, dx * sin + dz * cos);
                let q = (lx.abs() / hx.max(1e-3)).max(lz.abs() / hz.max(1e-3));
                let t = ((FLOOR_LITTER_REACH - q) / (FLOOR_LITTER_REACH - 1.0)).clamp(0.0, 1.0);
                t * t * (3.0 - 2.0 * t)
            })
            .fold(0.0f32, f32::max);
        *value = (*value).max((floor * 255.0).round() as u8);
    }
    litter
}

/// What a packed plant stands for: a chunk's tree or shrub, by index, or a piece of its
/// [`understory`] or its [`overgrowth`], which have no primitive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Tree(usize),
    Shrub(usize),
    Cover(usize),
    Overgrowth(usize),
}

/// Floats per packed plant ([`pack`]): its source (0 a tree, 1 a shrub, 2 understory, 3 ivy
/// and moss) and index, its model's entry and individual, its scale, its tint (RGB) and its
/// `world_from_local` (column-major).
pub const PLANT_FLOATS: usize = 24;

/// A chunk's plants packed for the browser ([`PLANT_FLOATS`] floats each), as the page's
/// generation worker hands them to both lanes: its trees (those with a species), its shrubs, its
/// [`understory`] and its ivy and moss ([`overgrowth`]), all set on `ground` ([`rooted`] by
/// `fit`).
pub fn pack(
    trees: &[WorldInstance],
    shrubs: &[WorldInstance],
    ground: &Ground,
    fit: &PlantFit,
) -> Vec<f32> {
    let (tree_plants, shrub_plants) = rooted(trees, shrubs, ground, fit);
    let planted_trees = tree_plants
        .into_iter()
        .enumerate()
        .filter_map(|(i, plant)| Some((0.0, i, plant?)));
    let shrubs = shrub_plants
        .into_iter()
        .enumerate()
        .map(|(i, plant)| (1.0, i, plant));
    let cover = understory(trees, ground)
        .into_iter()
        .enumerate()
        .map(|(i, plant)| (2.0, i, plant));
    let overgrown = overgrowth(trees, ground, fit)
        .into_iter()
        .enumerate()
        .map(|(i, plant)| (3.0, i, plant));
    let mut packed = Vec::new();
    for (source, index, plant) in planted_trees.chain(shrubs).chain(cover).chain(overgrown) {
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
            let source = match row[0] as u8 {
                0 => Source::Tree(index),
                1 => Source::Shrub(index),
                2 => Source::Cover(index),
                _ => Source::Overgrowth(index),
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
    pub const STRENGTH: f32 = 0.88;
    /// The litter's reach at most (m): trees stand at least 6 m inside their chunk, so a chunk's
    /// litter never reaches its border and neighbouring chunks meet without a seam.
    pub const MAX_REACH: f32 = 5.5;
    /// Where under its reach the litter is full, as a share of the reach.
    pub const FULL: f32 = 0.3;
}

/// Per vertex of `positions` (x, y, z each), how much litter the crowns of `trees` lay there,
/// 0..=255 ([`litter`]), each out to its [`PlantFit::crown_reach`].
pub fn canopy(positions: &[f32], trees: &[WorldInstance], fit: &PlantFit) -> Vec<u8> {
    let crowns: Vec<(f32, f32, f32)> = trees
        .iter()
        .filter_map(plant_tree)
        .map(|plant| {
            let reach = (fit.crown_reach(plant.model) * plant.scale).min(litter::MAX_REACH);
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
        Some("greyhaven-old-growth.kit.ancient-yew") => 0.95,
        Some("greyhaven-old-growth.kit.ancient-beech") => 0.92,
        Some("greyhaven-old-growth.kit.ancient-oak") => 0.75,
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
pub fn shade(
    positions: &[f32],
    size: f32,
    resolution: u32,
    plants: &[Plant],
    fit: &PlantFit,
) -> Vec<f32> {
    let crowns = shading_crowns(plants, fit);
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
fn shading_crowns(plants: &[Plant], fit: &PlantFit) -> Vec<ShadingCrown> {
    plants
        .iter()
        .filter(|plant| plant.model.is_tree())
        .map(|plant| {
            let reach = (fit.crown_reach(plant.model) * plant.scale).min(litter::MAX_REACH);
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

    /// The fit these tests plant with, as the apps would hand it over from the kits: explicit
    /// footprints (m) and fitted lengths, about the kits' sizes, so the tests run without kits.
    /// The apps' table is the kits' own (`worldgen_scene::forest::plant_fit`, checked against
    /// fetched kits there).
    pub(crate) fn fit() -> PlantFit {
        PlantFit::from_fn(|model| {
            let piece = model.entry().key.rsplit('.').next().unwrap_or_default();
            let fitted = |footprint, fitted| PieceFit {
                footprint,
                fitted,
                trunk: None,
            };
            // The ivy and moss pieces: their heights and `fit` matter to placement.
            match piece {
                "wall-patch" => return fitted([2.316, 0.364, 2.007], 0.0),
                "runner" => return fitted([0.654, 0.237, 1.066], 0.0),
                "corner-wrap" => return fitted([1.633, 2.436, 2.938], 1.32),
                "column-wrap" => return fitted([1.222, 0.904, 2.702], 0.42),
                "ground-creeper" => return fitted([3.458, 2.366, 0.109], 0.0),
                "top-cap" => return fitted([0.82, 1.632, 0.038], 0.0),
                "foot-ring" => return fitted([1.36, 0.86, 0.04], 0.34),
                "step-strip" => return fitted([1.15, 0.225, 0.038], 0.0),
                "corner-strip" => return fitted([0.8, 0.15, 0.034], 0.0),
                "ground-mat" => return fitted([2.3, 1.4, 0.036], 0.0),
                "scatter" => return fitted([1.7, 1.25, 0.02], 0.0),
                _ => {}
            }
            let kind = piece.rsplit_once('-').map_or(piece, |(kind, _)| kind);
            let square = |side: f32| [side, side];
            let [width, depth] = match (model.role(), piece) {
                (Role::Tree, "oak") => square(12.0),
                (Role::Tree, "beech") => square(11.0),
                (Role::Tree, "oak-young" | "beech-young") => square(6.0),
                (Role::Tree, "scots-pine" | "scots-pine-windswept") => square(8.0),
                (Role::Tree, "spruce-young") => square(4.0),
                (Role::Tree, "ancient-oak" | "ancient-beech") => square(18.0),
                (Role::Tree, "ancient-yew") => square(12.0),
                (Role::Tree, _) => square(7.0),
                (Role::Bush, _) => match kind {
                    "hazel" => [2.9, 2.7],
                    "holly" => [1.9, 1.9],
                    "bramble" => [2.2, 2.2],
                    "hawthorn" => [3.2, 3.0],
                    "juniper" => [1.4, 1.4],
                    "elder" => [2.6, 2.6],
                    _ => square(2.0),
                },
                (_, "fern") => [2.3, 1.1],
                (_, "fern-large") => [2.9, 1.7],
                (_, "bracken") => [4.6, 2.2],
                (_, "bluebells") => [2.1, 1.0],
                (_, "wood-anemone") => [1.7, 1.1],
                (_, "leaf-litter") => [2.6, 1.7],
                (_, "roots-trunk-ring") => [5.0, 5.0],
                (_, "roots-sprawl") => [3.7, 4.4],
                (_, "branches-mossy") => [2.8, 2.4],
                (_, "fern-polypody") => [1.2, 1.0],
                (_, "log-oak") => [4.8, 0.9],
                (_, "log-pine") => [6.1, 0.8],
                (_, "log-hollow") => [3.6, 1.4],
                (_, "stump-oak") => [2.1, 2.0],
                (_, "stump-pine") => [1.4, 1.3],
                (_, "root-plate") => [1.7, 3.1],
                (_, "branch-pile") => [3.1, 2.6],
                (_, "branches-scatter") => [3.0, 2.1],
                // Hart's-tongue and mushrooms: too small to clear grass.
                _ => [0.8, 0.8],
            };
            fitted([width, depth, 1.0], 0.0)
        })
    }

    #[test]
    fn a_plant_fit_goes_over_as_floats_and_reads_its_footprints() {
        let fit = fit();
        let floats = fit.to_floats();
        assert_eq!(floats.len(), Model::all().count() * PlantFit::FLOATS);
        assert_eq!(PlantFit::from_floats(&floats), Ok(fit.clone()));
        assert!(PlantFit::from_floats(&floats[1..]).is_err());
        let mut offset = floats.clone();
        offset[4..8].copy_from_slice(&[0.4, 0.3, -0.07, 0.02]);
        assert_eq!(PlantFit::from_floats(&offset).unwrap().to_floats(), offset);
        offset[5] = 0.0;
        assert!(PlantFit::from_floats(&offset).is_err());
        let mut negative = floats.clone();
        negative[3] = -1.0;
        assert!(PlantFit::from_floats(&negative).is_err());
        for (index, model) in Model::all().enumerate() {
            assert_eq!(model.index(), index);
            let piece = fit.piece(model);
            let [width, depth, height] = piece.footprint;
            assert_eq!(fit.footprint(model), [width, depth]);
            assert_eq!(
                floats[PlantFit::FLOATS * index..PlantFit::FLOATS * index + 4],
                [width, depth, height, piece.fitted]
            );
            let half = 0.5 * width.max(depth);
            match model.role() {
                // A bush's foot is half the wider side of its footprint, a tree's its trunk.
                Role::Bush => assert_eq!(fit.reach(model), half),
                Role::Tree => {
                    assert!(fit.reach(model) <= 1.0);
                    assert_eq!(fit.crown_reach(model), half);
                }
                Role::Climber | Role::Mat => assert_eq!(fit.reach(model), 0.0),
                Role::Cover | Role::Wood => {
                    assert_eq!(fit.reach(model), 0.0);
                    assert_eq!(
                        fit.floor_footprint(model).is_some(),
                        width.max(depth) >= FLOOR_PIECE
                    );
                }
            }
            if matches!(
                model.role(),
                Role::Tree | Role::Bush | Role::Climber | Role::Mat
            ) {
                assert_eq!(fit.floor_footprint(model), None);
            }
        }
    }

    fn instance(position: [f32; 3], scale: f32, species: Option<TreeSpecies>) -> WorldInstance {
        WorldInstance {
            position,
            rotation: 0.5,
            scale,
            species,
            rock: None,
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
        // Ten tree entries of three individuals, then one each: the nature kit's three bushes,
        // twelve woodland bushes, three ancient trees, six old-growth, seven forest-floor and
        // eight deadwood pieces, five ivy and six moss pieces.
        assert_eq!(
            Model::all().count(),
            10 * 3 + 3 + 12 + 3 + 6 + 7 + 8 + 5 + 6
        );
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
            plant_shrub(&instance([1.0, 2.0, 3.0], 0.5, None), &[])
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
        serde_json::json!({
            "entries": ENTRIES.iter().map(|e| serde_json::json!({
                "kit": e.kit.release(),
                "key": e.key,
                "individuals": e.individuals,
                "role": format!("{:?}", e.role).to_lowercase(),
            })).collect::<Vec<_>>(),
            "plantFloats": PLANT_FLOATS,
            "fade": { "band": round(FADE_BAND), "steps": FADE_STEPS },
            "switch": { "tree": TREE_SWITCH, "bush": BUSH_SWITCH },
            "lodScale": lod_scales,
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
    fn the_forest_fixture_holds_the_entries_and_levels() {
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
        let ground = Ground::of(&chunk);
        let packed = pack(&chunk.trees, &chunk.shrubs, &ground, &fit());
        let cover = understory(&chunk.trees, &ground);
        assert!(!cover.is_empty());
        assert_eq!(
            packed.len(),
            (chunk.trees.len()
                + chunk.shrubs.len()
                + cover.len()
                + overgrowth(&chunk.trees, &ground, &fit()).len())
                * PLANT_FLOATS
        );
        let unpacked: Vec<_> = unpack(&packed).into_iter().map(Option::unwrap).collect();
        let (trees, shrubs) = rooted(&chunk.trees, &chunk.shrubs, &ground, &fit());
        let mut expected: Vec<Plant> = trees.into_iter().flatten().chain(shrubs).collect();
        let first_cover = expected.len();
        expected.extend(cover);
        assert_eq!(unpacked[first_cover].0, Source::Cover(0));
        let first_overgrowth = expected.len();
        expected.extend(overgrowth(&chunk.trees, &ground, &fit()));
        if first_overgrowth < unpacked.len() {
            assert_eq!(unpacked[first_overgrowth].0, Source::Overgrowth(0));
        }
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
            let canopy = canopy(&chunk.positions, &chunk.trees, &fit());
            assert_eq!(
                canopy,
                super::canopy(&chunk.positions, &chunk.trees, &fit())
            );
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
        let shaded = shade(&positions, 64.0, 32, &planted, &fit());
        let at =
            |x: f32, z: f32| shaded[((z + 32.0) / 2.0) as usize * 33 + ((x + 32.0) / 2.0) as usize];
        // Deep under the beech, light under the birch, open beside and under the bush.
        assert!(at(-12.0, 0.0) > 0.85, "{}", at(-12.0, 0.0));
        assert!((0.3..0.4).contains(&at(12.0, 0.0)), "{}", at(12.0, 0.0));
        assert_eq!(at(0.0, 0.0), 0.0);
        assert_eq!(at(0.0, 12.0), 0.0);
        // A coarse lattice sees each cell's mean shade: less than at the trunk, more than none.
        let coarse = shade(&lattice(8), 64.0, 8, &planted, &fit());
        let beech = coarse[4 * 9 + 2];
        assert!(beech > 0.1 && beech < at(-12.0, 0.0), "{beech}");
        // No crown reaches a chunk's border, so the border's vertices, open by rule, are open
        // in fact, from both chunks.
        let world = WorldConfig::from_seed_text("green hills");
        let config = ChunkConfig::new(64.0, 32).unwrap();
        for x in -2..=0 {
            let chunk = generate_chunk(world, ChunkCoord::new(x, -1), config).unwrap();
            let crowns = shading_crowns(&plants(&chunk.trees, &[]), &fit());
            assert!(!crowns.is_empty());
            for (vertex, p) in chunk.positions.chunks_exact(3).enumerate() {
                let (row, column) = (vertex / 33, vertex % 33);
                if row == 0 || column == 0 || row == 32 || column == 32 {
                    assert_eq!(light_under(&crowns, p[0], p[2]), 1.0);
                }
            }
        }
    }

    #[test]
    fn the_understory_clears_the_grass_along_its_pieces() {
        let world = WorldConfig::from_seed_text("green hills");
        let chunk = generate_chunk(
            world,
            ChunkCoord::new(1, 0),
            ChunkConfig::new(64.0, 32).unwrap(),
        )
        .unwrap();
        let cover = understory(&chunk.trees, &Ground::of(&chunk));
        let clearings = floor_clearings(&cover, &fit());
        assert!(!clearings.is_empty());
        // Litter lies where the grass gives way, over the crowns' own, never on the border.
        let crowns = canopy(&chunk.positions, &chunk.trees, &fit());
        let floor = floor_canopy(&chunk.positions, &chunk.trees, &cover, &fit());
        assert_eq!(
            floor,
            floor_canopy(&chunk.positions, &chunk.trees, &cover, &fit())
        );
        assert!(floor.iter().zip(&crowns).all(|(f, c)| f >= c));
        assert!(floor.iter().zip(&crowns).any(|(f, c)| f > c));
        for (vertex, p) in chunk.positions.chunks_exact(3).enumerate() {
            let (row, column) = (vertex / 33, vertex % 33);
            if row == 0 || column == 0 || row == 32 || column == 32 {
                assert_eq!(floor[vertex], 0);
            } else if clearings
                .iter()
                .any(|c| worldgen_core::in_clearing(c, p[0], p[2]))
            {
                assert_eq!(floor[vertex], 255);
            }
        }
        // Trees and bushes clear nothing.
        assert!(floor_clearings(&plants(&chunk.trees, &chunk.shrubs), &fit()).is_empty());
        let sized: Vec<_> = cover
            .iter()
            .filter(|p| fit().floor_footprint(p.model).is_some())
            .collect();
        assert_eq!(sized.len(), clearings.len());
        for (plant, clearing) in sized.iter().zip(&clearings) {
            let [width, _] = fit().floor_footprint(plant.model).unwrap();
            assert!(worldgen_core::in_clearing(
                clearing,
                plant.origin.x,
                plant.origin.z
            ));
            // Along the piece's own x, inside its core and beyond it.
            let along = |d: f32| {
                plant
                    .world_from_local
                    .transform_point3(Vec3::new(d, 0.0, 0.0))
            };
            let inside = along(0.45 * FLOOR_CLEARING * width);
            let outside = along(0.55 * width);
            assert!(worldgen_core::in_clearing(clearing, inside.x, inside.z));
            assert!(!worldgen_core::in_clearing(clearing, outside.x, outside.z));
        }
    }

    #[test]
    fn every_table_names_an_entry_of_its_role() {
        let tables = [
            (BROADLEAF_COVER, &[Role::Cover, Role::Wood][..]),
            (ALDER_COVER, &[Role::Cover]),
            (BIRCH_COVER, &[Role::Cover]),
            (CONIFER_COVER, &[Role::Cover, Role::Wood]),
            (BROADLEAF_WOOD, &[Role::Cover, Role::Wood]),
            (CONIFER_WOOD, &[Role::Wood]),
        ];
        for (table, roles) in tables {
            for &(key, weight) in table {
                assert!(weight > 0.0);
                assert!(roles.contains(&ENTRIES[entry_of(key)].role), "{key}");
            }
            assert_eq!(choose(table, 0.0), table[0].0);
            assert_eq!(choose(table, 0.999_999), table[table.len() - 1].0);
        }
        for kind in ["hazel", "holly", "bramble", "hawthorn", "juniper", "elder"] {
            for variant in [1, 2] {
                let e = ENTRIES[entry_of(&format!("woodland-bushes.kit.{kind}-{variant}"))];
                assert_eq!((e.kit, e.role), (KitName::WoodlandBushes, Role::Bush));
            }
        }
        // Every key is its kit's release's.
        for e in ENTRIES {
            let release = e.kit.release();
            let prefix = match e.kit {
                KitName::Nature => "greyhaven.nature".to_owned(),
                _ => format!("{release}.kit"),
            };
            assert!(e.key.starts_with(&prefix), "{}", e.key);
        }
    }

    #[test]
    fn shrubs_take_the_bush_of_the_trees_they_grow_by() {
        let shrub = |x: f32| instance([x, 0.0, 0.0], 0.5, None);
        let kind = |plant: Plant| {
            let key = plant.model.entry().key;
            let piece = key.strip_prefix("woodland-bushes.kit.").expect(key);
            piece.rsplit_once('-').expect(piece).0.to_owned()
        };
        let kinds = |species: Option<TreeSpecies>| {
            (0..64)
                .map(|i| {
                    let s = shrub(i as f32 * 40.0);
                    let trees: Vec<_> = species
                        .map(|sp| instance([i as f32 * 40.0 + 3.0, 0.0, 0.0], 1.2, Some(sp)))
                        .into_iter()
                        .collect();
                    kind(plant_shrub(&s, &trees))
                })
                .collect::<std::collections::BTreeSet<_>>()
        };
        let set = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect();
        assert_eq!(kinds(Some(TreeSpecies::Spruce)), set(&["holly", "juniper"]));
        assert_eq!(kinds(Some(TreeSpecies::Alder)), set(&["elder", "hazel"]));
        assert_eq!(kinds(Some(TreeSpecies::Beech)), set(&["hazel", "holly"]));
        assert_eq!(kinds(None), set(&["bramble", "elder", "hawthorn"]));
        // A tree beyond the neighbourhood leaves the shrub in the open.
        let far = instance([20.0, 0.0, 0.0], 1.2, Some(TreeSpecies::Spruce));
        let open = kind(plant_shrub(&shrub(0.0), &[far]));
        assert!(kinds(None).contains(&open), "{open}");
    }

    #[test]
    fn a_few_of_the_largest_oaks_and_beeches_are_ancient() {
        let mut ancient = std::collections::BTreeMap::new();
        let mut large = 0;
        for i in 0..2000 {
            let species = if i % 2 == 0 {
                TreeSpecies::Oak
            } else {
                TreeSpecies::Beech
            };
            let tree = instance([i as f32 * 7.3, 0.0, (i % 13) as f32], 1.7, Some(species));
            let plant = plant_tree(&tree).unwrap();
            large += 1;
            if plant.model.entry().kit == KitName::OldGrowth {
                assert_eq!(plant.model.role(), Role::Tree);
                assert!((0.6..0.85).contains(&plant.scale));
                *ancient.entry(plant.model.entry().key).or_insert(0) += 1;
            }
        }
        let total: i32 = ancient.values().sum();
        let share = total as f32 / large as f32;
        assert!((0.1..0.22).contains(&share), "{share}");
        assert_eq!(ancient.len(), 3, "{ancient:?}");
        // Small trees and conifers never are.
        for species in [TreeSpecies::Spruce, TreeSpecies::Birch, TreeSpecies::Alder] {
            for i in 0..200 {
                let tree = instance([i as f32 * 3.1, 0.0, 0.0], 1.7, Some(species));
                assert_ne!(
                    plant_tree(&tree).unwrap().model.entry().kit,
                    KitName::OldGrowth
                );
            }
        }
        for i in 0..200 {
            let tree = instance([i as f32 * 3.1, 0.0, 0.0], 1.0, Some(TreeSpecies::Oak));
            assert_ne!(
                plant_tree(&tree).unwrap().model.entry().kit,
                KitName::OldGrowth
            );
        }
    }

    #[test]
    fn the_ground_is_the_drawn_triangulation() {
        // A lattice tilted along x (h = x) and bent along the b–c diagonal at one cell.
        let mut positions = lattice(4);
        for p in positions.chunks_exact_mut(3) {
            p[1] = p[0] * 0.5;
        }
        let ground = Ground {
            positions: &positions,
            resolution: 4,
            buildings: &[],
            rocks: &[],
            wetness: &[],
            biomes: &[],
        };
        let (h, n) = ground.sample(3.0, 5.0).unwrap();
        assert!((h - 1.5).abs() < 1e-5);
        assert!((n - Vec3::new(-0.5, 1.0, 0.0).normalize()).length() < 1e-5);
        assert_eq!(ground.sample(40.0, 0.0), None);
        // Raise one vertex: only its two triangles move, split along b–c.
        positions[(2 * 5 + 2) * 3 + 1] += 4.0;
        let ground = Ground {
            positions: &positions,
            resolution: 4,
            buildings: &[],
            rocks: &[],
            wetness: &[],
            biomes: &[],
        };
        // Cell (row 1, column 1) spans x, z -16..0; its d corner is the raised vertex.
        let (below, _) = ground.sample(-12.0, -12.0).unwrap(); // a-b-c triangle
        assert!((below - -6.0).abs() < 1e-5, "{below}");
        let (above, _) = ground.sample(-2.0, -2.0).unwrap(); // b-c-d triangle
        assert!((above - 2.0).abs() < 1e-5, "{above}");
    }

    #[test]
    fn the_understory_lies_on_the_drawn_ground_under_the_trees() {
        let world = WorldConfig::from_seed_text("green hills");
        let mut by_kit = std::collections::BTreeMap::new();
        let mut pieces = 0;
        for resolution in [32, 16] {
            let config = ChunkConfig::new(64.0, resolution).unwrap();
            for (x, z) in [(0, 0), (1, 0), (2, 1), (-3, 2), (-1, -1), (0, -1)] {
                let chunk = generate_chunk(world, ChunkCoord::new(x, z), config).unwrap();
                let ground = Ground::of(&chunk);
                let cover = understory(&chunk.trees, &ground);
                assert_eq!(cover, understory(&chunk.trees, &ground));
                for plant in &cover {
                    let role = plant.model.role();
                    assert!(matches!(role, Role::Cover | Role::Wood), "{role:?}");
                    let (height, normal) = ground.sample(plant.origin.x, plant.origin.z).unwrap();
                    assert!((plant.origin.y - height).abs() < 1e-4);
                    assert!(normal.y >= UNDERSTORY_SLOPE);
                    assert!(!ground.built(plant.origin.x, plant.origin.z, 0.5));
                    assert!((0.85..=1.2).contains(&plant.scale));
                    // Under a tree: within 6 m of a trunk.
                    assert!(chunk.trees.iter().any(|t| {
                        let d = Vec3::from_array(t.position) - plant.origin;
                        (d.x * d.x + d.z * d.z).sqrt() < 6.0
                    }));
                    *by_kit.entry(plant.model.entry().kit).or_insert(0) += 1;
                }
                pieces += cover.len();
            }
        }
        assert!(pieces > 100, "{pieces}");
        for kit in [KitName::OldGrowth, KitName::ForestFloor, KitName::Deadwood] {
            assert!(by_kit.get(&kit).copied().unwrap_or(0) > 0, "{by_kit:?}");
        }
        // The coarsest ring carries none.
        let coarse = generate_chunk(
            world,
            ChunkCoord::new(0, 0),
            ChunkConfig::new(64.0, 8).unwrap(),
        )
        .unwrap();
        assert!(understory(&coarse.trees, &Ground::of(&coarse)).is_empty());
    }

    /// Every packed plant's base against the drawn triangulation under it, at every ring's
    /// lattice step, on the river route's folded ground (`examples/plant_grounding.rs` measures
    /// the whole route): none floats; a tree or bush sinks no deeper than its foot's slope asks
    /// ([`FOOT_SINK`] of its reach); and a bush's downhill rim (0.6 of its half-width) hangs at
    /// most half a metre over the drawn ground. worldgen-core's exact surface left bushes up to
    /// 0.8 m above the 2 m lattice, 2 m above the 4 m one and their rims up to 3 m.
    #[test]
    fn plants_stand_on_the_drawn_ground() {
        let world = WorldConfig::from_seed_text("green hills");
        let (mut bushes, mut sunk, mut steep) = (0, 0, 0);
        for resolution in [32, 16, 8] {
            let config = ChunkConfig::new(64.0, resolution).unwrap();
            // Along the river (route chunks), the bank-edge holly at (102.8, 77.4) among them.
            for (x, z) in [
                (1, 1),
                (2, 1),
                (-2, -3),
                (-2, -6),
                (-4, -6),
                (0, 10),
                (-3, 11),
            ] {
                let chunk = generate_chunk(world, ChunkCoord::new(x, z), config).unwrap();
                let ground = Ground::of(&chunk);
                let (trees, shrubs) = rooted(&chunk.trees, &chunk.shrubs, &ground, &fit());
                for (source, plant) in unpack(&pack(&chunk.trees, &chunk.shrubs, &ground, &fit()))
                    .into_iter()
                    .flatten()
                {
                    // `pack` packs the rooted plants.
                    match source {
                        Source::Tree(i) => assert_eq!(Some(plant), trees[i]),
                        Source::Shrub(i) => assert_eq!(plant, shrubs[i]),
                        Source::Cover(_) => {}
                        // On trunks, walls and rocks: `overgrowth`'s tests.
                        Source::Overgrowth(_) => continue,
                    }
                    let o = plant.origin;
                    assert_eq!(o, plant.world_from_local.w_axis.truncate());
                    let (height, normal) = ground.sample(o.x, o.z).unwrap();
                    let reach = fit().reach(plant.model) * plant.scale;
                    assert!(o.y <= height + 1e-3, "{o} floats over {height}");
                    assert!(
                        o.y >= height - FOOT_SINK * reach - 1e-3,
                        "{o} under {height}"
                    );
                    sunk += usize::from(o.y < height - 0.05);
                    if plant.model.is_bush() {
                        bushes += 1;
                        // On drawn ground steeper than about 45 degrees, or on a bank's lip where
                        // the foot sank its most, the rim may still hang: counted, not bounded.
                        let capped = o.y <= height - FOOT_SINK * reach + 1e-3;
                        if normal.y < 0.7 || capped {
                            steep += 1;
                            continue;
                        }
                        let rim = 0.6 * reach;
                        for i in 0..8 {
                            let a = i as f32 * std::f32::consts::FRAC_PI_4;
                            if let Some((h, _)) =
                                ground.sample(o.x + rim * a.cos(), o.z + rim * a.sin())
                            {
                                assert!(o.y - h < 0.55, "{o}: rim {} over the ground", o.y - h);
                            }
                        }
                    }
                }
            }
        }
        assert!(bushes > 100 && sunk > 0, "{bushes} bushes, {sunk} sunk");
        assert!(
            steep * 10 < bushes,
            "{steep} of {bushes} bushes on steep ground or a lip"
        );
    }

    /// The same seed, configuration and table plant the same; another table roots the same
    /// plants at other heights, never elsewhere.
    #[test]
    fn planting_is_a_function_of_the_table() {
        let world = WorldConfig::from_seed_text("green hills");
        let chunk = generate_chunk(
            world,
            ChunkCoord::new(-2, -3),
            ChunkConfig::new(64.0, 16).unwrap(),
        )
        .unwrap();
        let ground = Ground::of(&chunk);
        let packed = pack(&chunk.trees, &chunk.shrubs, &ground, &fit());
        assert_eq!(packed, pack(&chunk.trees, &chunk.shrubs, &ground, &fit()));
        let wide = PlantFit::from_fn(|model| {
            let mut piece = fit().piece(model);
            piece.footprint = piece.footprint.map(|side| 2.0 * side);
            piece
        });
        let other = pack(&chunk.trees, &chunk.shrubs, &ground, &wide);
        assert_ne!(packed, other);
        for (a, b) in unpack(&packed).iter().zip(&unpack(&other)) {
            let ((_, a), (_, b)) = (a.unwrap(), b.unwrap());
            assert_eq!(
                (a.model, a.origin.x, a.origin.z),
                (b.model, b.origin.x, b.origin.z)
            );
        }
    }

    #[test]
    fn rooting_keeps_a_plants_choices() {
        let world = WorldConfig::from_seed_text("green hills");
        let coord = ChunkCoord::new(1, 1);
        let fine = generate_chunk(world, coord, ChunkConfig::new(64.0, 32).unwrap()).unwrap();
        let coarse = generate_chunk(world, coord, ChunkConfig::new(64.0, 8).unwrap()).unwrap();
        let (_, fine_bushes) = rooted(&fine.trees, &fine.shrubs, &Ground::of(&fine), &fit());
        let (_, coarse_bushes) =
            rooted(&coarse.trees, &coarse.shrubs, &Ground::of(&coarse), &fit());
        assert_eq!(fine_bushes.len(), coarse_bushes.len());
        for (a, b) in fine_bushes.iter().zip(&coarse_bushes) {
            assert_eq!((a.model, a.scale, a.tint), (b.model, b.scale, b.tint));
            assert_eq!((a.origin.x, a.origin.z), (b.origin.x, b.origin.z));
        }
    }
}
