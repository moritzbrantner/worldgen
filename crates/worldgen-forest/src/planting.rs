//! Which model a tree or shrub takes, and its scale, turn and tint: pure functions of the placement.

use glam::{Mat4, Quat, Vec3};
use worldgen_core::{ROCK_LINE, TreeSpecies, WorldInstance};

use crate::{
    ENTRIES, Model,
    entries::{entry_of, species_entries},
};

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
pub(crate) fn hash(position: [f32; 3], stream: u32) -> f32 {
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
pub(crate) fn tint(position: [f32; 3]) -> Vec3 {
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

/// Below this size (0..1 of worldgen-core's tree scale range) a tree is a sapling, two to three
/// metres high; a spruce that small is its young entry.
pub const SAPLING: f32 = 0.07;

/// From this size (0..1 of worldgen-core's tree scale range) an oak, beech or conifer may stand
/// dead, and the share of those that do: about one in thirty.
pub const DEAD_SIZE: f32 = 0.35;
pub const DEAD_SHARE: f32 = 0.05;

/// worldgen-core's tree size, 0..1: its scale is 0.58 + size · 1.2 in the forests, · 0.72
/// elsewhere.
pub(crate) fn tree_size(tree: &WorldInstance) -> f32 {
    ((tree.scale - 0.58) / 1.2).clamp(0.0, 1.0)
}

/// The entry of an old tree of `species` and its smallest scale: the old-growth kit's ancient oak,
/// of beeches its ancient beech or, in their shade, an ancient yew, and the conifers' giants. The
/// kits' are 12 to 40 m high; drawn smaller, they stand over their neighbours, not out of them.
fn old_tree(species: TreeSpecies, position: [f32; 3]) -> Option<(&'static str, f32)> {
    Some(match species {
        TreeSpecies::Oak => ("greyhaven-old-growth.kit.ancient-oak", 0.62),
        TreeSpecies::Beech if hash(position, 8) < 0.3 => {
            ("greyhaven-old-growth.kit.ancient-yew", 0.62)
        }
        TreeSpecies::Beech => ("greyhaven-old-growth.kit.ancient-beech", 0.62),
        TreeSpecies::ScotsPine => ("greyhaven-pines.kit.scots-pine-giant", 0.72),
        TreeSpecies::Spruce => ("greyhaven-pines.kit.spruce-giant", 0.6),
        TreeSpecies::Alder | TreeSpecies::Birch => return None,
    })
}

/// A tree's plant, or `None` without a species (#155), by its age as a wood that is left alone
/// has them (Oliver and Larson, *Forest Stand Dynamics*): saplings ([`SAPLING`]), young trees
/// ([`YOUNG`]), grown ones, a few of the largest old ([`ANCIENT_SIZE`], [`ANCIENT_SHARE`],
/// [`old_tree`]), and a few standing dead ([`DEAD_SIZE`], [`DEAD_SHARE`]).
pub fn plant_tree(tree: &WorldInstance) -> Option<Plant> {
    let species = tree.species?;
    let size = tree_size(tree);
    let position = tree.position;
    if size >= ANCIENT_SIZE && hash(position, 7) < ANCIENT_SHARE {
        if let Some((key, least)) = old_tree(species, position) {
            let scale = least + 0.2 * (size - ANCIENT_SIZE) / (1.0 - ANCIENT_SIZE);
            return Some(place(tree, entry_of(key), scale));
        }
    }
    let grown_scale = 0.8 + size * 0.35;
    if size >= DEAD_SIZE && hash(position, 11) < DEAD_SHARE {
        let dead = match species {
            TreeSpecies::Oak | TreeSpecies::Beech => Some("greyhaven-trees.kit.dead-oak"),
            TreeSpecies::ScotsPine | TreeSpecies::Spruce => Some("greyhaven-pines.kit.pine-dead"),
            TreeSpecies::Alder | TreeSpecies::Birch => None,
        };
        if let Some(key) = dead {
            return Some(place(tree, entry_of(key), grown_scale));
        }
    }
    if size < SAPLING && species != TreeSpecies::Spruce {
        let key = if species == TreeSpecies::ScotsPine {
            "greyhaven-pines.kit.pine-sapling"
        } else {
            "greyhaven-trees.kit.sapling"
        };
        return Some(place(tree, entry_of(key), 0.8 + 0.5 * hash(position, 12)));
    }
    let [grown, young] = species_entries(species);
    let (entry, scale) = if size < YOUNG && young != grown {
        (young, 0.85 + size * 0.75)
    } else {
        (grown, grown_scale)
    };
    Some(place(tree, entry, scale))
}

/// How far (m) a shrub looks for the tree it grows by.
const SHRUB_NEIGHBOURHOOD: f32 = 9.0;

/// A shrub's plant: a woodland bush, chosen by the nearest tree within
/// [`SHRUB_NEIGHBOURHOOD`] of it: juniper or holly under conifers, elder or hazel by alders
/// (damp ground), hazel or bramble by birches, holly or hazel under oaks and beeches, and in the
/// open hawthorn, bramble or elder. On the rocky and snowy heights it is always one of the
/// evergreens, juniper or holly. Each kind's two variants alternate by a hash; the kit's bushes
/// are life-sized, so they are scaled 0.75 to 1.2.
pub fn plant_shrub(shrub: &WorldInstance, trees: &[WorldInstance]) -> Plant {
    // worldgen-core's shrub scale: 0.24 + size · 0.48.
    let size = ((shrub.scale - 0.24) / 0.48).clamp(0.0, 1.0);
    let [x, height, z] = shrub.position;
    let heights = (height > ROCK_LINE).then_some(TreeSpecies::Spruce);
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
    let kind = match heights.or(nearest) {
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

pub(crate) fn place(instance: &WorldInstance, entry: usize, scale: f32) -> Plant {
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
