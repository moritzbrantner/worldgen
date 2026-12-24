//! Hierarchical terrain seeds with independent layer streams (#87).
//!
//! A [`SeedSpec`] is the saved, versioned description of a world's seeds: a
//! tree of stable world/continent/region/subregion identifiers, each with an
//! optional explicit seed, optional per-layer seed pins and (below the world)
//! a world-space area. [`SeedTree::resolve`] validates it and derives every
//! unpinned seed; [`SeededWorld`] generates terrain from the result.
//!
//! See `docs/seeds.md` for the contract: derivation, the shared/local split
//! that keeps borders and rivers continuous, artifact fingerprints and the
//! review flow that keeps accepted output unchanged until it is reviewed.

use std::{collections::BTreeMap, error::Error, fmt, sync::Arc};

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::BiomeRules;

/// Format version of [`SeedSpec`]. Unknown versions are rejected.
pub const SEED_SPEC_VERSION: u32 = 1;

/// Revision of the generation algorithm that artifact fingerprints cover.
/// A change to what any layer generates from the same seeds bumps it, so every
/// accepted artifact is reported stale instead of silently replaced.
pub const ARTIFACT_REVISION: u32 = 3;

/// Width, in world units, of the band inside a child area's border across
/// which its local terrain detail blends into its parent's. On the border
/// itself both sides use the parent's detail, so neighbours with different
/// seeds meet without a crack.
pub const SEED_BLEND_BAND: f32 = 48.0;

/// Side of the hydrology cell that owns at most one lake.
pub(crate) const LAKE_CELL: f32 = 512.0;

/// Half-width of the strip round `x = 0` holding the river's centre line,
/// whose natural height sets the water level of every row.
pub(crate) const RIVER_STRIP: f32 = 123.0;

/// How far an ecology or scatter artifact reads outside its area: instance
/// jitter (0.36 of the 7-unit spacing) plus the gradient's sampling distance.
const ECOLOGY_REACH: i32 = 4;

/// How far a surface sample reads around its point: the gradient's central
/// differences ([`crate::GRADIENT_EPSILON`]), which set normals and slopes.
const SURFACE_REACH: i32 = 1;

/// How far round a house the final surface decides it and what it clears
/// (#259): a lone farm's house looks 8 m round its spot and its plot, the
/// hedges and the scenery's clearance reach some 20 m beyond the house;
/// rounded up. The settlements' coarse plan (sites, roads, streets, plots)
/// reads the world's own seeds only, so no area edit moves it.
pub(crate) const SETTLEMENT_REACH: i32 = 48;

const DERIVATION_TAG: &str = "worldgen.seed.v2";
const FINGERPRINT_TAG: &str = "worldgen.artifact.v1";

/// Geographical scale of a seed node. Children are strictly finer than their
/// parent; levels may be skipped (a region directly under the world).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Scale {
    World,
    Continent,
    Region,
    Subregion,
}

/// An independent, domain-separated generation stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Layer {
    /// Relief noise, climate and rock overhangs.
    Terrain,
    /// Water: the shared river network and locally owned lakes, carved into the terrain.
    Erosion,
    /// Which tree, shrub or rock grows where.
    Ecology,
    /// Cosmetic rotation and scale of the instances ecology placed (a rock's
    /// size is ecology's: it decides its cluster and collision, `docs/rocks.md`).
    Scatter,
    /// The opt-in geological valley surface source (`docs/geological-valley.md`):
    /// its axis, strata, gullies, scree and visual detail. World-scale
    /// geography, so only the world's seed of this layer is read.
    Valley,
    /// The opt-in regional landscape profile (#180, `docs/regional-context.md`):
    /// its coarse context (ridges, basins, uplift, strata, fractures) and the
    /// surface built on it. World-scale geography, so only the world's seed of
    /// this layer is read; local relief reads [`Layer::Terrain`].
    Region,
}

impl Layer {
    pub const COUNT: usize = 6;

    pub const ALL: [Self; Self::COUNT] = [
        Self::Terrain,
        Self::Erosion,
        Self::Ecology,
        Self::Scatter,
        Self::Valley,
        Self::Region,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Terrain => "terrain",
            Self::Erosion => "erosion",
            Self::Ecology => "ecology",
            Self::Scatter => "scatter",
            Self::Valley => "valley",
            Self::Region => "region",
        }
    }

    const fn index(self) -> usize {
        self as usize
    }

    /// The layers whose output this layer reads (itself excluded): a change
    /// to any of them can change this layer's output.
    pub const fn upstream(self) -> &'static [Self] {
        match self {
            Self::Terrain => &[],
            Self::Erosion => &[Self::Terrain],
            Self::Ecology => &[Self::Terrain, Self::Erosion],
            Self::Scatter => &[Self::Terrain, Self::Erosion, Self::Ecology],
            Self::Valley | Self::Region => &[Self::Terrain],
        }
    }
}

impl fmt::Display for Layer {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}

/// An explicit 64-bit seed key. Serialized as a `"0x…"` string of 16
/// hexadecimal digits, so it survives JavaScript numbers; read from a JSON
/// number or from a `"0x…"` hexadecimal or decimal string, the form the MMORPG
/// generation fixture uses for its per-scale seeds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SeedValue(pub u64);

impl Serialize for SeedValue {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(&format_args!("{:#018x}", self.0))
    }
}

impl<'de> Deserialize<'de> for SeedValue {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            Number(u64),
            Text(String),
        }
        let value = match Raw::deserialize(deserializer)? {
            Raw::Number(number) => number,
            Raw::Text(text) => {
                let parsed = match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
                    Some(hex) => u64::from_str_radix(hex, 16),
                    None => text.parse(),
                };
                parsed.map_err(|_| {
                    serde::de::Error::custom(format!("seed {text:?} is not a number or 0x-hex"))
                })?
            }
        };
        Ok(Self(value))
    }
}

/// A world-space area in whole world units: `min <= (x, z) < max`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bounds {
    pub min: [i32; 2],
    pub max: [i32; 2],
}

impl Bounds {
    pub const fn new(min: [i32; 2], max: [i32; 2]) -> Self {
        Self { min, max }
    }

    fn is_valid(self) -> bool {
        self.min[0] < self.max[0] && self.min[1] < self.max[1]
    }

    /// Whether `(x, z)` lies in the half-open area.
    pub fn contains(self, x: f32, z: f32) -> bool {
        x >= self.min[0] as f32
            && x < self.max[0] as f32
            && z >= self.min[1] as f32
            && z < self.max[1] as f32
    }

    fn encloses(self, inner: Self) -> bool {
        self.min[0] <= inner.min[0]
            && self.min[1] <= inner.min[1]
            && inner.max[0] <= self.max[0]
            && inner.max[1] <= self.max[1]
    }

    /// Whether the interiors overlap (touching edges do not).
    fn overlaps(self, other: Self) -> bool {
        self.min[0] < other.max[0]
            && other.min[0] < self.max[0]
            && self.min[1] < other.max[1]
            && other.min[1] < self.max[1]
    }

    /// Distance from `(x, z)` to the nearest edge, for a contained point.
    fn inside_distance(self, x: f32, z: f32) -> f32 {
        (x - self.min[0] as f32)
            .min(self.max[0] as f32 - x)
            .min(z - self.min[1] as f32)
            .min(self.max[1] as f32 - z)
    }

    fn expanded(self, by: i32) -> Self {
        Self {
            min: [
                self.min[0].saturating_sub(by),
                self.min[1].saturating_sub(by),
            ],
            max: [
                self.max[0].saturating_add(by),
                self.max[1].saturating_add(by),
            ],
        }
    }

    /// The area snapped outwards to whole hydrology cells.
    fn lake_cells(self) -> Self {
        let cell = LAKE_CELL as i32;
        Self {
            min: [
                self.min[0].div_euclid(cell) * cell,
                self.min[1].div_euclid(cell) * cell,
            ],
            max: [
                (self.max[0] - 1).div_euclid(cell).saturating_add(1) * cell,
                (self.max[1] - 1).div_euclid(cell).saturating_add(1) * cell,
            ],
        }
    }

    /// The hydrology cells whose centre lies in the area, whose lakes the
    /// area's erosion seeds choose; `None` when it holds no cell centre.
    fn owned_lake_cells(self) -> Option<Self> {
        let cell = LAKE_CELL as i32;
        let half = cell / 2;
        // Cells k with min <= k * cell + half < max.
        let first = |min: i32| {
            (min - half).div_euclid(cell) + i32::from((min - half).rem_euclid(cell) != 0)
        };
        let end = |max: i32| first(max);
        let (x0, x1) = (first(self.min[0]), end(self.max[0]));
        let (z0, z1) = (first(self.min[1]), end(self.max[1]));
        (x0 < x1 && z0 < z1).then(|| Self {
            min: [x0 * cell, z0 * cell],
            max: [x1 * cell, z1 * cell],
        })
    }

    /// The area's rows across the whole world: every point of a row reads the
    /// river's level on that row.
    fn full_rows(self) -> Self {
        Self {
            min: [i32::MIN, self.min[1]],
            max: [i32::MAX, self.max[1]],
        }
    }

    /// The river's centre-line strip over the area's rows.
    fn river_rows(self) -> Self {
        let strip = RIVER_STRIP.ceil() as i32;
        Self {
            min: [-strip, self.min[1]],
            max: [strip, self.max[1]],
        }
    }

    /// The valley axis's strip over the area's rows: the valley floor on a
    /// row is the natural height at the axis on that row.
    fn valley_rows(self) -> Self {
        let [west, east] = crate::valley::AXIS_RANGE;
        Self {
            min: [west.floor() as i32, self.min[1]],
            max: [east.ceil() as i32, self.max[1]],
        }
    }
}

/// One node of a [`SeedSpec`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SeedNode {
    /// Stable identifier, unique in the whole tree: lowercase ASCII letters,
    /// digits, `-`, `_` and `.`, starting with a letter or digit, at most 64 bytes.
    pub id: String,
    pub scale: Scale,
    /// Explicit seed override. Without it the node's seeds derive from its parent's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<SeedValue>,
    /// Explicit per-layer seed pins, which win over the node seed.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub layers: BTreeMap<Layer, SeedValue>,
    /// The node's world-space area; required below the world, absent on it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bounds: Option<Bounds>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<SeedNode>,
}

impl SeedNode {
    /// An unpinned node with an area.
    pub fn area(id: impl Into<String>, scale: Scale, bounds: Bounds) -> Self {
        Self {
            id: id.into(),
            scale,
            seed: None,
            layers: BTreeMap::new(),
            bounds: Some(bounds),
            children: Vec::new(),
        }
    }

    pub fn with_seed(mut self, seed: u64) -> Self {
        self.seed = Some(SeedValue(seed));
        self
    }

    pub fn with_layer_seed(mut self, layer: Layer, seed: u64) -> Self {
        self.layers.insert(layer, SeedValue(seed));
        self
    }

    pub fn with_child(mut self, child: SeedNode) -> Self {
        self.children.push(child);
        self
    }
}

/// The saved seed specification of one world.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SeedSpec {
    pub version: u32,
    pub world: SeedNode,
}

impl SeedSpec {
    /// A world with one explicit seed; its layer seeds derive from it.
    pub fn world(id: impl Into<String>, seed: u64) -> Self {
        Self {
            version: SEED_SPEC_VERSION,
            world: SeedNode {
                id: id.into(),
                scale: Scale::World,
                seed: Some(SeedValue(seed)),
                layers: BTreeMap::new(),
                bounds: None,
                children: Vec::new(),
            },
        }
    }

    /// The spec of a single-seed [`crate::WorldConfig`]: every layer pinned to
    /// its seed, which generates exactly the single-seed world.
    pub fn from_world_config(world: crate::WorldConfig) -> Self {
        let mut spec = Self::world("world", world.seed);
        for layer in Layer::ALL {
            spec.world.layers.insert(layer, SeedValue(world.seed));
        }
        spec
    }

    pub fn with_child(mut self, child: SeedNode) -> Self {
        self.world.children.push(child);
        self
    }
}

/// Why a seed spec, scope or ledger was rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SeedSpecError {
    UnsupportedVersion(u32),
    /// The root is not at world scale.
    RootNotWorld,
    /// The world has no explicit seed to derive from.
    MissingWorldSeed,
    /// The world is unbounded; it must not declare an area.
    WorldBounds,
    InvalidId(String),
    DuplicateId(String),
    /// A child is not strictly finer than its parent.
    ScaleOrder {
        node: String,
        parent: String,
    },
    MissingBounds(String),
    InvalidBounds(String),
    OutsideParent {
        node: String,
        parent: String,
    },
    Overlap {
        first: String,
        second: String,
    },
    UnknownNode(String),
}

impl fmt::Display for SeedSpecError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedVersion(version) => {
                write!(formatter, "unsupported seed spec version {version}")
            }
            Self::RootNotWorld => formatter.write_str("the root seed node must be at world scale"),
            Self::MissingWorldSeed => formatter.write_str("the world needs an explicit seed"),
            Self::WorldBounds => formatter.write_str("the world must not declare bounds"),
            Self::InvalidId(id) => write!(formatter, "invalid seed node id {id:?}"),
            Self::DuplicateId(id) => write!(formatter, "duplicate seed node id {id:?}"),
            Self::ScaleOrder { node, parent } => {
                write!(
                    formatter,
                    "{node:?} must be finer than its parent {parent:?}"
                )
            }
            Self::MissingBounds(id) => write!(formatter, "{id:?} needs bounds"),
            Self::InvalidBounds(id) => write!(formatter, "{id:?} has empty or inverted bounds"),
            Self::OutsideParent { node, parent } => {
                write!(formatter, "{node:?} lies outside its parent {parent:?}")
            }
            Self::Overlap { first, second } => {
                write!(formatter, "siblings {first:?} and {second:?} overlap")
            }
            Self::UnknownNode(id) => write!(formatter, "unknown seed node {id:?}"),
        }
    }
}

impl Error for SeedSpecError {}

/// Whether a resolved seed was set explicitly or derived.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SeedOrigin {
    /// Explicit on this node (a node seed or a layer pin).
    Pinned,
    /// Derived from the parent's seed, or from this node's pinned seed.
    Derived,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedSeed {
    #[serde(serialize_with = "serialize_key")]
    pub value: u64,
    pub origin: SeedOrigin,
}

/// One node with every seed resolved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedNode {
    pub id: String,
    pub scale: Scale,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bounds: Option<Bounds>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    pub seed: ResolvedSeed,
    /// Indexed like [`Layer::ALL`].
    pub layers: [ResolvedSeed; Layer::COUNT],
    #[serde(skip)]
    parent_index: Option<usize>,
    #[serde(skip)]
    children: Vec<usize>,
}

impl ResolvedNode {
    pub fn layer(&self, layer: Layer) -> ResolvedSeed {
        self.layers[layer.index()]
    }
}

/// A validated spec with every seed resolved, in canonical order: depth
/// first, siblings sorted by id. Nothing in it depends on the spec's
/// authoring order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SeedTree {
    nodes: Vec<ResolvedNode>,
    #[serde(skip)]
    index: BTreeMap<String, usize>,
}

impl SeedTree {
    pub fn resolve(spec: &SeedSpec) -> Result<Self, SeedSpecError> {
        if spec.version != SEED_SPEC_VERSION {
            return Err(SeedSpecError::UnsupportedVersion(spec.version));
        }
        let world = &spec.world;
        if world.scale != Scale::World {
            return Err(SeedSpecError::RootNotWorld);
        }
        if world.bounds.is_some() {
            return Err(SeedSpecError::WorldBounds);
        }
        let Some(SeedValue(world_seed)) = world.seed else {
            return Err(SeedSpecError::MissingWorldSeed);
        };
        let mut ids = BTreeMap::new();
        collect_ids(world, &mut ids)?;

        let seed = ResolvedSeed {
            value: world_seed,
            origin: SeedOrigin::Pinned,
        };
        let layers = Layer::ALL.map(|layer| match world.layers.get(&layer) {
            Some(SeedValue(value)) => ResolvedSeed {
                value: *value,
                origin: SeedOrigin::Pinned,
            },
            None => ResolvedSeed {
                value: derive_seed(world_seed, "layer", layer.name()),
                origin: SeedOrigin::Derived,
            },
        });
        let mut tree = Self {
            nodes: vec![ResolvedNode {
                id: world.id.clone(),
                scale: Scale::World,
                bounds: None,
                parent: None,
                seed,
                layers,
                parent_index: None,
                children: Vec::new(),
            }],
            index: BTreeMap::new(),
        };
        tree.resolve_children(0, world)?;
        tree.index = tree
            .nodes
            .iter()
            .enumerate()
            .map(|(index, node)| (node.id.clone(), index))
            .collect();
        Ok(tree)
    }

    fn resolve_children(&mut self, parent: usize, spec: &SeedNode) -> Result<(), SeedSpecError> {
        let mut children: Vec<&SeedNode> = spec.children.iter().collect();
        children.sort_by(|a, b| a.id.cmp(&b.id));
        let parent_node = self.nodes[parent].clone();
        for (position, child) in children.iter().enumerate() {
            if child.scale <= parent_node.scale {
                return Err(SeedSpecError::ScaleOrder {
                    node: child.id.clone(),
                    parent: parent_node.id.clone(),
                });
            }
            let bounds = child
                .bounds
                .ok_or_else(|| SeedSpecError::MissingBounds(child.id.clone()))?;
            if !bounds.is_valid() {
                return Err(SeedSpecError::InvalidBounds(child.id.clone()));
            }
            if parent_node
                .bounds
                .is_some_and(|outer| !outer.encloses(bounds))
            {
                return Err(SeedSpecError::OutsideParent {
                    node: child.id.clone(),
                    parent: parent_node.id.clone(),
                });
            }
            for earlier in &children[..position] {
                if earlier.bounds.is_some_and(|other| other.overlaps(bounds)) {
                    return Err(SeedSpecError::Overlap {
                        first: earlier.id.clone(),
                        second: child.id.clone(),
                    });
                }
            }

            let seed = match child.seed {
                Some(SeedValue(value)) => ResolvedSeed {
                    value,
                    origin: SeedOrigin::Pinned,
                },
                None => ResolvedSeed {
                    value: derive_seed(parent_node.seed.value, "node", &child.id),
                    origin: SeedOrigin::Derived,
                },
            };
            let layers = Layer::ALL.map(|layer| {
                let value = match (child.layers.get(&layer), child.seed) {
                    (Some(SeedValue(pin)), _) => {
                        return ResolvedSeed {
                            value: *pin,
                            origin: SeedOrigin::Pinned,
                        };
                    }
                    // A node seed override re-roots every unpinned layer.
                    (None, Some(SeedValue(own))) => derive_seed(own, "layer", layer.name()),
                    // Otherwise each layer descends from the parent's same
                    // layer, so a layer pin upstream reaches only that layer.
                    (None, None) => derive_seed(parent_node.layer(layer).value, "node", &child.id),
                };
                ResolvedSeed {
                    value,
                    origin: SeedOrigin::Derived,
                }
            });
            let index = self.nodes.len();
            self.nodes.push(ResolvedNode {
                id: child.id.clone(),
                scale: child.scale,
                bounds: Some(bounds),
                parent: Some(parent_node.id.clone()),
                seed,
                layers,
                parent_index: Some(parent),
                children: Vec::new(),
            });
            self.nodes[parent].children.push(index);
            self.resolve_children(index, child)?;
        }
        Ok(())
    }

    /// Every node in canonical order; the world is first.
    pub fn nodes(&self) -> &[ResolvedNode] {
        &self.nodes
    }

    pub fn node(&self, id: &str) -> Option<&ResolvedNode> {
        self.index.get(id).map(|index| &self.nodes[*index])
    }

    pub(crate) fn node_index(&self, id: &str) -> Result<usize, SeedSpecError> {
        self.index
            .get(id)
            .copied()
            .ok_or_else(|| SeedSpecError::UnknownNode(id.to_owned()))
    }

    /// Whether `node` is `ancestor` or lies below it.
    pub(crate) fn is_within(&self, mut node: usize, ancestor: usize) -> bool {
        loop {
            if node == ancestor {
                return true;
            }
            match self.nodes[node].parent_index {
                Some(parent) => node = parent,
                None => return false,
            }
        }
    }

    /// The deepest node whose area contains `(x, z)`.
    pub fn owner(&self, x: f32, z: f32) -> &ResolvedNode {
        &self.nodes[self.owner_index(x, z)]
    }

    fn owner_index(&self, x: f32, z: f32) -> usize {
        let mut node = 0;
        while let Some(child) = self.child_containing(node, x, z) {
            node = child;
        }
        node
    }

    fn child_containing(&self, node: usize, x: f32, z: f32) -> Option<usize> {
        self.nodes[node].children.iter().copied().find(|child| {
            self.nodes[*child]
                .bounds
                .is_some_and(|bounds| bounds.contains(x, z))
        })
    }

    /// `relief` of the local terrain seeds at `(x, z)`, blended from each
    /// containing node into its parent across [`SEED_BLEND_BAND`].
    fn blend_terrain(
        &self,
        node: usize,
        x: f32,
        z: f32,
        relief: &impl Fn(u64) -> [f32; 4],
    ) -> [f32; 4] {
        let own = || relief(self.nodes[node].layer(Layer::Terrain).value);
        let Some(child) = self.child_containing(node, x, z) else {
            return own();
        };
        let bounds = self.nodes[child].bounds.expect("children have bounds");
        let t = (bounds.inside_distance(x, z) / SEED_BLEND_BAND).clamp(0.0, 1.0);
        let weight = t * t * (3.0 - 2.0 * t);
        let inner = self.blend_terrain(child, x, z, relief);
        if weight >= 1.0 {
            return inner;
        }
        let outer = own();
        std::array::from_fn(|i| outer[i] + (inner[i] - outer[i]) * weight)
    }

    /// The input fingerprint of one node's layer artifact: a hash of the
    /// algorithm revision, the artifact's identity and area, and every seed
    /// and area its output can read (see `docs/seeds.md`).
    pub fn fingerprint(&self, node: &str, layer: Layer) -> Result<Fingerprint, SeedSpecError> {
        Ok(self.fingerprint_of(self.node_index(node)?, layer))
    }

    pub(crate) fn fingerprint_of(&self, node: usize, layer: Layer) -> Fingerprint {
        let area = self.nodes[node].bounds;
        // (region read, layers read in it) for this artifact.
        let mut reads: Vec<(Option<Bounds>, Layer)> = Vec::new();
        let reach = match layer {
            Layer::Terrain | Layer::Erosion | Layer::Valley | Layer::Region => area,
            Layer::Ecology | Layer::Scatter => area.map(|area| area.expanded(ECOLOGY_REACH)),
        };
        // Instances keep clear of the houses, fitted to the final surface up to
        // `SETTLEMENT_REACH` round them (#259).
        let surface_reach = match layer {
            Layer::Ecology | Layer::Scatter => area.map(|area| area.expanded(SETTLEMENT_REACH)),
            _ => reach,
        };
        reads.push((surface_reach, Layer::Terrain));
        if layer == Layer::Valley {
            // The valley floor on a row is the natural height at its axis.
            reads.push((reach.map(Bounds::valley_rows), Layer::Terrain));
        } else if layer == Layer::Region {
            // The regional surface is its context plus local terrain relief;
            // it has no lakes or river yet (#181).
        } else if layer >= Layer::Erosion {
            // Lakes belong to their cell; levels are read at lake centres and
            // on the river's centre line.
            let cells = surface_reach.map(Bounds::lake_cells);
            reads.push((cells, Layer::Erosion));
            reads.push((cells, Layer::Terrain));
            reads.push((surface_reach.map(Bounds::river_rows), Layer::Terrain));
        }
        if matches!(layer, Layer::Ecology | Layer::Scatter) {
            reads.push((reach, Layer::Ecology));
        }
        if layer == Layer::Scatter {
            reads.push((reach, Layer::Scatter));
        }

        let mut dependencies = BTreeMap::new();
        if matches!(layer, Layer::Valley | Layer::Region) {
            // The valley and the regional context are world-scale geography:
            // only the world's seed of their layer is read.
            let world = &self.nodes[0];
            dependencies.insert(
                (world.id.as_str(), layer),
                (world.bounds, world.layer(layer).value),
            );
        }
        for (region, read) in reads {
            for candidate in &self.nodes {
                let intersects = match (region, candidate.bounds) {
                    (Some(region), Some(bounds)) => region.overlaps(bounds),
                    _ => true,
                };
                if intersects {
                    dependencies.insert(
                        (candidate.id.as_str(), read),
                        (candidate.bounds, candidate.layer(read).value),
                    );
                }
            }
        }

        let mut hash = StableHash::new(FINGERPRINT_TAG);
        hash.u32(ARTIFACT_REVISION);
        hash.str(&self.nodes[node].id);
        hash.str(layer.name());
        if layer == Layer::Region {
            hash.u32(crate::REGION_REVISION);
        }
        hash.bounds(area);
        hash.u32(dependencies.len() as u32);
        for ((id, read), (bounds, value)) in dependencies {
            hash.str(id);
            hash.str(read.name());
            hash.bounds(bounds);
            hash.u64(value);
        }
        Fingerprint(hash.finish())
    }

    /// The fingerprint of every node's every layer.
    pub fn fingerprints(&self) -> BTreeMap<ArtifactKey, Fingerprint> {
        let mut fingerprints = BTreeMap::new();
        for (index, node) in self.nodes.iter().enumerate() {
            for layer in Layer::ALL {
                fingerprints.insert(
                    ArtifactKey::new(node.id.clone(), layer),
                    self.fingerprint_of(index, layer),
                );
            }
        }
        fingerprints
    }
}

fn collect_ids<'a>(
    node: &'a SeedNode,
    ids: &mut BTreeMap<&'a str, ()>,
) -> Result<(), SeedSpecError> {
    if !is_valid_id(&node.id) {
        return Err(SeedSpecError::InvalidId(node.id.clone()));
    }
    if ids.insert(&node.id, ()).is_some() {
        return Err(SeedSpecError::DuplicateId(node.id.clone()));
    }
    node.children
        .iter()
        .try_for_each(|child| collect_ids(child, ids))
}

fn is_valid_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 64
        && bytes[0].is_ascii_alphanumeric()
        && bytes.iter().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'-' | b'_' | b'.')
        })
}

/// A world-space area where one layer's generated output can differ between
/// two seed trees. `None` is the whole world.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangedRegion {
    pub layer: Layer,
    pub area: Option<Bounds>,
}

/// Where generated output can differ between `before` and `after`: the areas
/// whose seeds changed, grown by what reads them (see `docs/seeds.md`).
/// Outside every returned area, chunks generate bit-identically from either
/// tree, so a consumer regenerates only what overlaps them. Sorted and free of
/// duplicates; a layer changed everywhere is listed once, with no area.
pub fn changed_regions(before: &SeedTree, after: &SeedTree) -> Vec<ChangedRegion> {
    // (layer whose seed changed, where that seed is read locally).
    let mut sources: Vec<(Layer, Option<Bounds>)> = Vec::new();
    let all_layers = |sources: &mut Vec<_>, area: Option<Bounds>| {
        sources.extend(Layer::ALL.map(|layer| (layer, area)));
    };
    // The world's seeds are shared context, read everywhere.
    for layer in Layer::ALL {
        if before.nodes[0].layer(layer) != after.nodes[0].layer(layer) {
            sources.push((layer, None));
        }
    }
    for node in &after.nodes[1..] {
        match before.node(&node.id) {
            Some(old) if old.bounds == node.bounds && old.parent == node.parent => {
                for layer in Layer::ALL {
                    if old.layer(layer).value != node.layer(layer).value {
                        sources.push((layer, node.bounds));
                    }
                }
            }
            // Moved or re-parented: the owner of both areas may change.
            Some(old) => {
                all_layers(&mut sources, old.bounds);
                all_layers(&mut sources, node.bounds);
            }
            None => all_layers(&mut sources, node.bounds),
        }
    }
    for old in &before.nodes[1..] {
        if after.node(&old.id).is_none() {
            all_layers(&mut sources, old.bounds);
        }
    }

    let grow = |area: Option<Bounds>, by: i32| area.map(|area| area.expanded(by));
    let mut regions = Vec::new();
    for (layer, area) in sources {
        // Where the final surface (heights and water) changes.
        let mut surface: Vec<Option<Bounds>> = Vec::new();
        match layer {
            Layer::Terrain => {
                regions.push(ChangedRegion {
                    layer: Layer::Terrain,
                    area: grow(area, SURFACE_REACH),
                });
                surface.push(area);
                // Lake levels are the natural height at the lake's centre,
                // inside its cell; the river's level on a row is the natural
                // height on its centre line, and every point of the row reads it.
                surface.push(area.map(Bounds::lake_cells));
                if let Some(area) = area
                    && area.overlaps(area.river_rows())
                {
                    surface.push(Some(area.full_rows()));
                }
                // The valley surface reads the natural height too; its floor
                // on a row is the natural height at its axis.
                regions.push(ChangedRegion {
                    layer: Layer::Valley,
                    area: grow(area, SURFACE_REACH),
                });
                if let Some(area) = area
                    && area.overlaps(area.valley_rows())
                {
                    regions.push(ChangedRegion {
                        layer: Layer::Valley,
                        area: grow(Some(area.full_rows()), SURFACE_REACH),
                    });
                }
                // The regional surface adds the local terrain seeds' relief.
                regions.push(ChangedRegion {
                    layer: Layer::Region,
                    area: grow(area, SURFACE_REACH),
                });
            }
            // Only the world's valley or region seed is read, everywhere; a
            // child area's seed of either changes nothing.
            Layer::Valley | Layer::Region => {
                if area.is_none() {
                    regions.push(ChangedRegion { layer, area: None });
                }
                continue;
            }
            // A lake belongs to the area holding its cell's centre.
            Layer::Erosion => match area {
                None => surface.push(None),
                Some(area) => surface.extend(area.owned_lake_cells().map(Some)),
            },
            Layer::Ecology | Layer::Scatter => {}
        }
        for area in &surface {
            regions.push(ChangedRegion {
                layer: Layer::Erosion,
                area: grow(*area, SURFACE_REACH),
            });
        }
        // Instances stand on the final surface, and the area owning an
        // instance's cell chooses it; they read up to `ECOLOGY_REACH` round
        // themselves. A house is fitted to the final surface and the
        // instances keep clear of it: a surface change reaches them up to
        // `SETTLEMENT_REACH` away.
        let (instances, by) = match layer {
            Layer::Terrain | Layer::Erosion | Layer::Valley | Layer::Region => {
                (surface, SETTLEMENT_REACH)
            }
            Layer::Ecology | Layer::Scatter => (vec![area], ECOLOGY_REACH),
        };
        for area in instances {
            let reach = grow(area, by);
            if layer != Layer::Scatter {
                regions.push(ChangedRegion {
                    layer: Layer::Ecology,
                    area: reach,
                });
            }
            regions.push(ChangedRegion {
                layer: Layer::Scatter,
                area: reach,
            });
        }
    }

    let everywhere: Vec<Layer> = regions
        .iter()
        .filter(|region| region.area.is_none())
        .map(|region| region.layer)
        .collect();
    regions.retain(|region| region.area.is_none() || !everywhere.contains(&region.layer));
    regions.sort();
    regions.dedup();
    regions
}

/// The 64-bit key of `label` in `domain` below `parent`: rust-kernels'
/// [`hash_kernels::derive_key`] with worldgen's versioned tag in front of the
/// domain, so it is independent of build, enumeration order and of every other
/// derivation. A change to what it returns bumps that tag (`worldgen.seed.v2`).
pub fn derive_seed(parent: u64, domain: &str, label: &str) -> u64 {
    let domain = [DERIVATION_TAG.as_bytes(), b"/", domain.as_bytes()].concat();
    hash_kernels::derive_key(parent, &domain, label.as_bytes())
}

/// A seed as JSON: a `"0x…"` string of 16 hexadecimal digits, so a 64-bit
/// key survives JavaScript numbers.
pub(crate) fn serialize_key<S: Serializer>(key: &u64, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.collect_str(&format_args!("{key:#018x}"))
}

/// FNV-1a over length-prefixed fields, finished with a 64-bit avalanche mix.
pub(crate) struct StableHash(u64);

impl StableHash {
    pub(crate) fn new(tag: &str) -> Self {
        let mut hash = Self(0xcbf2_9ce4_8422_2325);
        hash.str(tag);
        hash
    }

    pub(crate) fn bytes(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.0 ^= u64::from(*byte);
            self.0 = self.0.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }

    pub(crate) fn u32(&mut self, value: u32) {
        self.bytes(&value.to_le_bytes());
    }

    pub(crate) fn u64(&mut self, value: u64) {
        self.bytes(&value.to_le_bytes());
    }

    pub(crate) fn str(&mut self, value: &str) {
        self.u32(value.len() as u32);
        self.bytes(value.as_bytes());
    }

    fn bounds(&mut self, bounds: Option<Bounds>) {
        match bounds {
            None => self.bytes(&[0]),
            Some(bounds) => {
                self.bytes(&[1]);
                for value in [bounds.min[0], bounds.min[1], bounds.max[0], bounds.max[1]] {
                    self.bytes(&value.to_le_bytes());
                }
            }
        }
    }

    pub(crate) fn finish(self) -> u64 {
        hash_kernels::fmix64(self.0)
    }
}

/// The identity of one generated artifact: one layer of one node's area.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ArtifactKey {
    pub node: String,
    pub layer: Layer,
}

impl ArtifactKey {
    pub fn new(node: impl Into<String>, layer: Layer) -> Self {
        Self {
            node: node.into(),
            layer,
        }
    }
}

impl fmt::Display for ArtifactKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}/{}", self.node, self.layer)
    }
}

/// A hash of everything an artifact's output depends on. Serialized as a
/// `"0x"`-prefixed 16-digit hexadecimal string.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Fingerprint(pub u64);

impl fmt::Display for Fingerprint {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{:#018x}", self.0)
    }
}

impl Serialize for Fingerprint {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Fingerprint {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.strip_prefix("0x")
            .filter(|hex| hex.len() == 16)
            .and_then(|hex| u64::from_str_radix(hex, 16).ok())
            .map(Self)
            .ok_or_else(|| serde::de::Error::custom(format!("invalid fingerprint {text:?}")))
    }
}

/// What the natural field is generated from: the seeds, and the biome rules
/// that turn its climate into biomes and relief.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SeedField {
    seeds: Seeds,
    pub(crate) biomes: BiomeRules,
}

/// How a surface reads its seeds: one seed for every layer (a plain
/// [`crate::WorldConfig`]) or a resolved tree.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Seeds {
    Uniform(u64),
    Tree(Arc<SeedTree>),
}

impl SeedField {
    /// One seed for every layer, under the default biome rules.
    pub(crate) const fn uniform(seed: u64) -> Self {
        Self {
            seeds: Seeds::Uniform(seed),
            biomes: BiomeRules::DEFAULT,
        }
    }

    /// The world's own seeds with no area's override: the field a coarse,
    /// world-scale plan reads (the settlements' region, #259), so an edit to
    /// an area's seeds reaches it only where it places something locally.
    /// Equal to the field itself when it has no areas.
    pub(crate) fn world_level(&self) -> Self {
        let seeds = match &self.seeds {
            Seeds::Tree(tree) if tree.nodes.len() > 1 => {
                let mut root = tree.nodes[0].clone();
                root.children.clear();
                let index = BTreeMap::from([(root.id.clone(), 0)]);
                Seeds::Tree(Arc::new(SeedTree {
                    nodes: vec![root],
                    index,
                }))
            }
            seeds => seeds.clone(),
        };
        Self {
            seeds,
            biomes: self.biomes,
        }
    }

    /// The world's seed of `layer`: shared context no area can override.
    pub(crate) fn shared(&self, layer: Layer) -> u64 {
        match &self.seeds {
            Seeds::Uniform(seed) => *seed,
            Seeds::Tree(tree) => tree.nodes[0].layer(layer).value,
        }
    }

    /// The seeds of the node owning `(x, z)`, indexed like [`Layer::ALL`].
    pub(crate) fn local(&self, x: f32, z: f32) -> [u64; Layer::COUNT] {
        match &self.seeds {
            Seeds::Uniform(seed) => [*seed; Layer::COUNT],
            Seeds::Tree(tree) => tree.nodes[tree.owner_index(x, z)]
                .layers
                .map(|seed| seed.value),
        }
    }

    pub(crate) fn local_layer(&self, x: f32, z: f32, layer: Layer) -> u64 {
        self.local(x, z)[layer.index()]
    }

    /// Local terrain relief at `(x, z)`, blended across area borders.
    pub(crate) fn terrain_relief(
        &self,
        x: f32,
        z: f32,
        relief: impl Fn(u64) -> [f32; 4],
    ) -> [f32; 4] {
        match &self.seeds {
            Seeds::Uniform(seed) => relief(*seed),
            Seeds::Tree(tree) => tree.blend_terrain(0, x, z, &relief),
        }
    }
}

/// A world generated from a resolved [`SeedTree`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeededWorld {
    tree: Arc<SeedTree>,
}

impl SeededWorld {
    pub fn new(spec: &SeedSpec) -> Result<Self, SeedSpecError> {
        Ok(Self {
            tree: Arc::new(SeedTree::resolve(spec)?),
        })
    }

    pub fn tree(&self) -> &SeedTree {
        &self.tree
    }

    pub(crate) fn field(&self) -> SeedField {
        SeedField {
            seeds: Seeds::Tree(Arc::clone(&self.tree)),
            biomes: BiomeRules::DEFAULT,
        }
    }

    /// A digest of one artifact's generated output over its node's area:
    /// quantized natural heights (terrain) or final heights, water levels and
    /// depths (erosion, and of the geological valley surface for valley) on a
    /// lattice of `step` world units, or the instances standing in the area on the demo chunk grid, by kind and position
    /// (ecology) or rotation and scale (scatter). Equal inputs give an equal
    /// digest on one build target (see the surface's quantization boundary).
    pub fn artifact_digest(&self, key: &ArtifactKey, step: u32) -> Result<u64, SeedSpecError> {
        let node = &self.tree.nodes[self.tree.node_index(&key.node)?];
        let bounds = node
            .bounds
            .ok_or_else(|| SeedSpecError::MissingBounds(node.id.clone()))?;
        let step = step.max(1) as usize;
        let surface = match key.layer {
            Layer::Valley => crate::TerrainSurface::seeded(self).geological_valley(),
            Layer::Region => crate::TerrainSurface::seeded(self)
                .regional(crate::RegionSettings::default())
                .expect("the default region settings are valid"),
            _ => crate::TerrainSurface::seeded(self),
        };
        let mut hash = StableHash::new("worldgen.output.v1");
        hash.str(&key.to_string());
        match key.layer {
            Layer::Terrain | Layer::Erosion | Layer::Valley | Layer::Region => {
                for z in (bounds.min[1]..bounds.max[1]).step_by(step) {
                    for x in (bounds.min[0]..bounds.max[0]).step_by(step) {
                        let (x, z) = (x as f32, z as f32);
                        if key.layer == Layer::Terrain {
                            hash.bytes(
                                &crate::quantize_height(surface.natural_height(x, z)).to_le_bytes(),
                            );
                        } else {
                            let sample = surface.sample(x, z);
                            for value in [sample.height, sample.water.surface, sample.water_depth()]
                            {
                                hash.bytes(&crate::quantize_height(value).to_le_bytes());
                            }
                        }
                    }
                }
            }
            Layer::Ecology | Layer::Scatter => {
                let config = crate::ChunkConfig::new(crate::ChunkConfig::DEMO.size, 1)
                    .expect("the demo chunk size is valid");
                let size = config.size;
                let chunk = |value: i32| crate::ChunkCoord::axis_index(value as f32, size);
                for cz in chunk(bounds.min[1])..=chunk(bounds.max[1]) {
                    for cx in chunk(bounds.min[0])..=chunk(bounds.max[0]) {
                        let snapshot = self
                            .generate_chunk(crate::ChunkCoord::new(cx, cz), config)
                            .expect("the digest chunk config is valid");
                        for (kind, instances) in [
                            (0u8, &snapshot.trees),
                            (1, &snapshot.shrubs),
                            (2, &snapshot.rocks),
                        ] {
                            for instance in instances {
                                let [x, _, z] = instance.position;
                                if !bounds.contains(x, z) {
                                    continue;
                                }
                                hash.bytes(&[kind]);
                                let values = if key.layer == Layer::Ecology {
                                    instance.position
                                } else {
                                    [instance.rotation, instance.scale, 0.0]
                                };
                                for value in values {
                                    hash.bytes(&crate::quantize_height(value).to_le_bytes());
                                }
                            }
                        }
                    }
                }
            }
        }
        Ok(hash.finish())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_strings_and_numbers_read_as_seeds() {
        for (text, value) in [
            ("7", 7),
            ("\"0x8f2a1c03\"", 0x8f2a_1c03),
            ("\"12\"", 12),
            ("4294967296", 1 << 32),
            ("\"0xffffffffffffffff\"", u64::MAX),
        ] {
            assert_eq!(
                serde_json::from_str::<SeedValue>(text).unwrap(),
                SeedValue(value)
            );
        }
        for bad in [
            "18446744073709551616",
            "\"0x10000000000000000\"",
            "\"0xzz\"",
            "\"green\"",
            "-1",
        ] {
            assert!(serde_json::from_str::<SeedValue>(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn lake_cells_snap_outwards() {
        let cells = Bounds::new([-10, 0], [513, 512]).lake_cells();
        assert_eq!(cells, Bounds::new([-512, 0], [1024, 512]));
    }
}
