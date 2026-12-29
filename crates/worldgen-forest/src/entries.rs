//! The kit entries the forests draw: the kits, what each entry is, its individuals, and the model
//! that names one of them.

use worldgen_core::TreeSpecies;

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
    /// `greyhaven-old-growth`: ancient trees, mossy branches and ferns.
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
pub const ENTRIES: [Entry; 64] = [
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
    tree("greyhaven-trees.kit.sapling"),
    tree("greyhaven-trees.kit.dead-oak"),
    pine("greyhaven-pines.kit.pine-sapling"),
    pine("greyhaven-pines.kit.pine-dead"),
    pine("greyhaven-pines.kit.scots-pine-giant"),
    pine("greyhaven-pines.kit.spruce-giant"),
];

/// The index in [`ENTRIES`] of the entry keyed `key` (`<kit>.kit.<piece>`).
///
/// # Panics
/// If no entry has that key: the tables below name only [`ENTRIES`]' keys, which a test checks.
pub(crate) fn entry_of(key: &str) -> usize {
    ENTRIES
        .iter()
        .position(|e| e.key == key)
        .unwrap_or_else(|| panic!("no forest entry {key}"))
}

/// The entries of a species: its grown tree and the one its smallest trees take.
pub(crate) fn species_entries(species: TreeSpecies) -> [usize; 2] {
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
