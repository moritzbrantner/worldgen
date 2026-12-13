//! Ivy and moss (`docs/ivy-and-moss.md`): asset-tooling's `ivy` and `moss` kits laid over what
//! the world already draws, as a pure function of a chunk's trees, rocks, buildings and ground.
//!
//! - **Ivy on trunks.** About two in five of the grown oaks and alders, three in ten of the
//!   grown beeches and one in eight of the grown Scots pines carry the kit's `column-wrap`
//!   (`attach: column`), on the trunk's axis at its foot and scaled to the bark's radius at
//!   0.8–1.6 m for the kit's `fit.radius` ([`TRUNKS`], [`Sizes`]); most of them also a
//!   `ground-creeper` running out from the foot, its vines starting at the bark.
//! - **Ivy on houses.** Seven buildings in ten take a `corner-wrap` (`attach: corner`) on one or
//!   two corners and a `wall-patch` or `runner` (`attach: wall`) on one to three stretches of
//!   wall, only where the outpost kit's compositions put plain wall: never over a window, the
//!   door or the chimney ([`openings`]), and never above the eaves.
//! - **Ivy at forest edges.** A broadleaf on the forest's edge now and then sends a
//!   `ground-creeper` out into the shade on the open side.
//! - **Moss on rocks.** The solid limestone, crag and river rocks take a `top-cap`
//!   (`attach: top`) at the sites measured on their meshes ([`ROCK_TOPS`]), more often in the
//!   woods and where the site faces north; boulders, blocks and talus in the shade a `foot-ring`
//!   (`attach: foot`) round their foot.
//! - **Moss at tree feet and foundations.** A third of the grown trees without surface roots
//!   take a `foot-ring` sized to the bark's radius at the foot; houses a `step-strip` or
//!   `corner-strip` (`attach: block-foot`) along the foot of their north walls.
//! - **Moss in the damp.** `ground-mat` on the north side of alders, `scatter` under the deep
//!   shade of beeches and spruces, and both just above the waterline's bank stones.
//!
//! **The same at every level of detail.** Which pieces a chunk grows, where (x, z), how big and
//! turned, is decided by the hosts (trees, rocks, buildings: the same at every level of detail)
//! and by the [`crate::COARSE_STEP`] lattice every finer lattice of the chunk holds
//! ([`Ground::coarse`]); only a piece's height and tilt follow the ground drawn at its level, as
//! the plants' do ([`crate::root`]). The pieces that lie on the ground (creepers, mats, rings,
//! strips) are laid on the chunks that carry an understory ([`crate::UNDERSTORY_STEP`]); the
//! ivy on trunks and walls and the moss on rocks on every chunk.
//!
//! Nothing here reads a kit: what the ivy and moss kits declare of their pieces (their footprints
//! and `fit`) comes with the forests' [`PlantFit`] (#205, [`Sizes`]), and the geometry the pieces
//! are fitted to, a trunk's radius and a rock's top, is measured through render-engine's kit
//! reader into [`TRUNKS`] and [`ROCK_TOPS`] (`worldgen-scene`'s `overgrowth_sites` example)
//! until the tree and rock kits declare it (asset-tooling#1135), as are the few bounds no kit
//! declares ([`CORNER_SIDE`] and the rest; the scene's kit tests hold them to the meshes). Presentation only: walk-through, no collision.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use glam::{Mat4, Quat, Vec3};
use worldgen_core::{Biome, BuildingPlacement, BuildingPlan, RockKind, TreeSpecies, WorldInstance};

use crate::{
    Ground, KitName, Model, Plant, PlantFit, UNDERSTORY_STEP, entry_of, hash, plant_tree, root,
    tint, tree_size,
};

/// The bark of a grown tree model, measured on its finest level: its radius about the trunk's
/// axis at the foot (0.15–0.25 m up) and at 0.8–1.6 m, and the axis' offset (x, z) there, in the
/// model's frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Trunk {
    pub key: &'static str,
    pub foot: f32,
    pub middle: f32,
    pub centre: [f32; 2],
}

const fn trunk(key: &'static str, foot: f32, middle: f32, centre: [f32; 2]) -> Trunk {
    Trunk {
        key,
        foot,
        middle,
        centre,
    }
}

/// [`Trunk`]s of the models ivy climbs and moss rings (`worldgen-scene`'s `overgrowth_sites`
/// example; its kit test holds them to the fetched kits).
pub const TRUNKS: &[Trunk] = &[
    trunk("greyhaven-trees.kit.oak", 0.621, 0.627, [0.236, -0.210]),
    trunk("greyhaven-trees.kit.oak-2", 0.621, 0.525, [0.125, -0.048]),
    trunk("greyhaven-trees.kit.oak-3", 0.612, 0.600, [0.072, 0.194]),
    trunk("greyhaven-trees.kit.beech", 0.526, 0.392, [-0.150, 0.004]),
    trunk("greyhaven-trees.kit.beech-2", 0.537, 0.392, [0.005, -0.179]),
    trunk(
        "greyhaven-trees.kit.beech-3",
        0.531,
        0.406,
        [-0.151, -0.116],
    ),
    trunk("greyhaven-trees.kit.alder", 0.267, 0.209, [-0.018, 0.008]),
    trunk(
        "greyhaven-trees.kit.alder-2",
        0.277,
        0.219,
        [-0.021, -0.005],
    ),
    trunk("greyhaven-trees.kit.alder-3", 0.286, 0.228, [0.013, -0.044]),
    trunk(
        "greyhaven-pines.kit.scots-pine",
        0.384,
        0.310,
        [0.025, -0.002],
    ),
    trunk(
        "greyhaven-pines.kit.scots-pine-2",
        0.347,
        0.279,
        [-0.007, -0.103],
    ),
    trunk(
        "greyhaven-pines.kit.scots-pine-3",
        0.385,
        0.313,
        [-0.019, -0.041],
    ),
    trunk("greyhaven-pines.kit.spruce", 0.370, 0.483, [-0.027, 0.008]),
    trunk(
        "greyhaven-pines.kit.spruce-2",
        0.354,
        0.361,
        [-0.058, -0.001],
    ),
    trunk(
        "greyhaven-pines.kit.spruce-3",
        0.401,
        0.360,
        [-0.002, -0.053],
    ),
];

/// The trunk of `model`, `None` for a model no ivy climbs (young, ancient and birch trees).
pub fn trunk_of(model: Model) -> Option<&'static Trunk> {
    let key = model.key();
    TRUNKS.iter().find(|t| t.key == key)
}

/// A site on a rock piece where a moss `top-cap` lies: its centre and normal in the piece's frame
///, the cap's largest scale there and its turn: it lies 2 cm under the stone's highest point under
/// its footprint and hangs nowhere more than 3 cm over the stone (3.5 cm on the river boulders).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RockTop {
    pub key: &'static str,
    pub centre: [f32; 3],
    pub normal: [f32; 3],
    pub scale: f32,
    /// The cap's turn about the piece's +y (radians) before it is tipped onto the site.
    pub turn: f32,
}

const fn top(
    key: &'static str,
    centre: [f32; 3],
    normal: [f32; 3],
    scale: f32,
    turn: f32,
) -> RockTop {
    RockTop {
        key,
        centre,
        normal,
        scale,
        turn,
    }
}

/// The rock pieces' [`RockTop`]s (`worldgen-scene`'s `overgrowth_sites` example): up to three a
/// piece, 0.2 to 6 m above its origin.
pub const ROCK_TOPS: &[RockTop] = &[
    top(
        "limestone-rocks.kit.outcrop-1",
        [1.946, 4.393, 0.373],
        [-0.006, 0.999, -0.054],
        0.600,
        0.000,
    ),
    top(
        "limestone-rocks.kit.outcrop-1",
        [1.259, 4.231, -0.658],
        [-0.024, 0.992, -0.127],
        0.450,
        0.000,
    ),
    top(
        "limestone-rocks.kit.outcrop-1",
        [-1.491, 3.913, 0.717],
        [-0.055, 0.994, -0.098],
        0.450,
        0.000,
    ),
    top(
        "limestone-rocks.kit.outcrop-2",
        [-1.545, 2.959, -0.249],
        [-0.027, 0.995, -0.091],
        0.600,
        0.785,
    ),
    top(
        "limestone-rocks.kit.outcrop-2",
        [0.538, 3.112, 0.533],
        [0.086, 0.993, -0.080],
        0.350,
        1.571,
    ),
    top(
        "limestone-rocks.kit.outcrop-2",
        [0.798, 2.933, -0.509],
        [-0.118, 0.982, -0.148],
        0.600,
        0.000,
    ),
    top(
        "limestone-rocks.kit.ledge",
        [0.918, 1.601, -0.731],
        [0.047, 0.999, -0.012],
        0.350,
        0.785,
    ),
    top(
        "limestone-rocks.kit.ledge",
        [0.397, 1.810, 0.832],
        [0.017, 1.000, -0.022],
        0.600,
        1.571,
    ),
    top(
        "limestone-rocks.kit.ledge",
        [-0.645, 1.803, 0.832],
        [-0.078, 0.994, 0.078],
        0.350,
        0.000,
    ),
    top(
        "limestone-rocks.kit.block-1",
        [0.156, 1.936, -0.561],
        [-0.114, 0.991, -0.066],
        0.350,
        0.000,
    ),
    top(
        "limestone-rocks.kit.block-1",
        [-0.781, 2.045, -0.186],
        [0.009, 0.996, -0.089],
        0.350,
        1.571,
    ),
    top(
        "limestone-rocks.kit.block-1",
        [0.906, 2.091, 0.189],
        [0.077, 0.984, -0.158],
        0.350,
        -0.785,
    ),
    top(
        "limestone-rocks.kit.block-2",
        [0.376, 1.318, -0.242],
        [0.063, 0.996, 0.064],
        0.350,
        0.785,
    ),
    top(
        "limestone-rocks.kit.block-2",
        [-0.437, 1.288, 0.299],
        [0.081, 0.982, 0.169],
        0.450,
        0.785,
    ),
    top(
        "limestone-rocks.kit.block-2",
        [-0.030, 1.386, -0.649],
        [0.134, 0.991, -0.020],
        0.350,
        1.571,
    ),
    top(
        "limestone-rocks.kit.block-3",
        [0.225, 0.832, 0.170],
        [-0.011, 1.000, 0.002],
        0.350,
        -0.785,
    ),
    top(
        "limestone-rocks.kit.block-3",
        [-0.400, 0.894, -0.247],
        [-0.205, 0.975, 0.087],
        0.350,
        0.000,
    ),
    top(
        "crag.kit.outcrop-buttress-1",
        [-1.250, 3.400, -3.456],
        [-0.071, 0.957, -0.280],
        0.350,
        0.785,
    ),
    top(
        "crag.kit.outcrop-buttress-1",
        [3.000, 0.260, 1.856],
        [0.023, 0.936, 0.352],
        0.450,
        1.571,
    ),
    top(
        "crag.kit.outcrop-buttress-2",
        [0.345, 2.372, 2.528],
        [-0.016, 0.994, 0.111],
        0.350,
        -0.785,
    ),
    top(
        "crag.kit.outcrop-spire",
        [-1.778, 0.206, -1.878],
        [0.249, 0.966, 0.064],
        0.350,
        0.785,
    ),
    top(
        "crag.kit.outcrop-spire",
        [1.409, 0.405, 2.017],
        [0.370, 0.910, 0.185],
        0.350,
        -0.785,
    ),
    top(
        "crag.kit.outcrop-spire",
        [0.701, 0.188, -2.587],
        [-0.284, 0.882, -0.375],
        0.350,
        -0.785,
    ),
    top(
        "crag.kit.outcrop-talus-1",
        [-0.674, 5.233, -0.429],
        [0.027, 0.997, -0.066],
        0.350,
        0.000,
    ),
    top(
        "crag.kit.outcrop-talus-1",
        [-1.154, 5.194, -0.190],
        [-0.226, 0.963, 0.147],
        0.350,
        0.785,
    ),
    top(
        "crag.kit.outcrop-talus-1",
        [0.523, 0.420, -1.627],
        [0.408, 0.905, -0.122],
        0.450,
        0.785,
    ),
    top(
        "crag.kit.outcrop-talus-2",
        [-1.257, 0.427, 0.671],
        [0.402, 0.887, 0.226],
        0.350,
        0.785,
    ),
    top(
        "river-stones.kit.boulder-1",
        [-0.105, 0.800, 0.032],
        [0.023, 1.000, -0.007],
        0.350,
        1.571,
    ),
];

/// How far the ivy kit's `corner-wrap` runs back along its +x face (its bounds' -z; no kit
/// declares it: its footprint's depth also holds what it runs past the corner).
pub const CORNER_SIDE: f32 = 1.955;
/// Where the ivy kit's wall pieces start along the wall (local x, their bounds' -x; no kit
/// declares it): they run from there as far as their footprints are wide ([`Sizes`]).
pub const WALL_PATCH_LEFT: f32 = -1.044;
pub const RUNNER_LEFT: f32 = -0.158;
/// How far the ivy's `ground-creeper` reaches back from its centre to the -z edge its vines
/// start at (its bounds; no kit declares it).
pub const CREEPER_BACK: f32 = 1.168;

/// What the ivy and moss kits declare of the pieces placement fits to their hosts, from the
/// forests' [`PlantFit`] (#205): the generation reads no kit, and keeps no copy of them. What no
/// kit declares is measured on the meshes through render-engine's kit reader: the pieces' bounds
/// about their origins ([`CORNER_SIDE`], [`WALL_PATCH_LEFT`], [`RUNNER_LEFT`],
/// [`CREEPER_BACK`]), the trunks ([`TRUNKS`]) and the rocks' tops ([`ROCK_TOPS`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sizes {
    /// The `column-wrap`'s `fit.radius`: the column it is sized for.
    pub wrap_radius: f32,
    /// The `corner-wrap`'s `fit.front`: how far it runs across its +z face.
    pub corner_front: f32,
    /// The `corner-wrap`'s height (its footprint's).
    pub corner_height: f32,
    /// The `wall-patch`'s and `runner`'s extent along the wall (local x: from their left edge as
    /// far as their footprints are wide) and their heights (their footprints').
    pub wall_patch: ([f32; 2], f32),
    pub runner: ([f32; 2], f32),
    /// The `foot-ring`'s `fit.halfWidth`: half the width of the stone it rings.
    pub ring_half_width: f32,
    /// Half the width along the wall of the `step-strip` and `corner-strip` (their
    /// footprints').
    pub step_strip_half: f32,
    pub corner_strip_half: f32,
}

impl Sizes {
    /// The sizes `fit` declares.
    pub fn of(fit: &PlantFit) -> Self {
        let piece = |key: &str| {
            fit.piece(Model {
                entry: entry_of(key) as u8,
                individual: 1,
            })
        };
        let wall = |key: &str, left: f32| {
            let [width, _, height] = piece(key).footprint;
            ([left, left + width], height)
        };
        let half_width = |key: &str| 0.5 * piece(key).footprint[0];
        let corner = piece("ivy.kit.corner-wrap");
        Self {
            wrap_radius: piece("ivy.kit.column-wrap").fitted,
            corner_front: corner.fitted,
            corner_height: corner.footprint[2],
            wall_patch: wall("ivy.kit.wall-patch", WALL_PATCH_LEFT),
            runner: wall("ivy.kit.runner", RUNNER_LEFT),
            ring_half_width: piece("moss.kit.foot-ring").fitted,
            step_strip_half: half_width("moss.kit.step-strip"),
            corner_strip_half: half_width("moss.kit.corner-strip"),
        }
    }
}

/// How many of the grown trees of a species carry ivy.
fn ivy_share(species: TreeSpecies) -> f32 {
    match species {
        TreeSpecies::Oak | TreeSpecies::Alder => 0.4,
        TreeSpecies::Beech => 0.3,
        TreeSpecies::ScotsPine => 0.12,
        TreeSpecies::Spruce | TreeSpecies::Birch => 0.0,
    }
}

/// From this size (0..1 of worldgen-core's tree scale range) a tree is grown enough for ivy and
/// a moss ring.
pub const OLD_SIZE: f32 = 0.5;

/// A wall of a building plan, by the way it faces in the plan's frame: the front (+z, the
/// door's), the back (-z), east (+x) and west (-x).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Front,
    Back,
    East,
    West,
}

impl Side {
    pub const ALL: [Self; 4] = [Self::Front, Self::Back, Self::East, Self::West];

    /// The turn about +y that faces a piece's +z out of the wall.
    pub fn yaw(self) -> f32 {
        match self {
            Self::Front => 0.0,
            Self::Back => PI,
            Self::East => FRAC_PI_2,
            Self::West => -FRAC_PI_2,
        }
    }

    /// The sign of a turned piece's local +x along the wall (plan x for the front and back,
    /// plan z for the sides).
    pub fn along(self) -> f32 {
        match self {
            Self::Front | Self::West => 1.0,
            Self::Back | Self::East => -1.0,
        }
    }

    /// The wall's half length and the distance of its face from the plan's centre.
    pub fn extent(self, plan: BuildingPlan) -> (f32, f32) {
        let [width, depth] = plan.footprint();
        match self {
            Self::Front | Self::Back => (width * 0.5, depth * 0.5),
            Self::East | Self::West => (depth * 0.5, width * 0.5),
        }
    }

    /// The point `out` beyond the wall's face at `s` along it, in the plan's frame (x, z).
    pub fn at(self, plan: BuildingPlan, s: f32, out: f32) -> [f32; 2] {
        let (_, face) = self.extent(plan);
        let off = face + out;
        match self {
            Self::Front => [s, off],
            Self::Back => [s, -off],
            Self::East => [off, s],
            Self::West => [-off, s],
        }
    }
}

/// What the outpost kit's compositions put in a plan's walls that ivy and moss keep clear of:
/// each window's frame, the door and its steps, and the chimney with its socle, as the wall,
/// the centre along it and the half width (m). The scene's kit test holds them to the
/// compositions.
pub fn openings(plan: BuildingPlan) -> &'static [(Side, f32, f32)] {
    const WINDOW: f32 = 0.55;
    const DOOR: f32 = 0.85;
    const CHIMNEY: f32 = 0.75;
    use Side::*;
    match plan {
        BuildingPlan::House => &[
            (Front, -3.0, WINDOW),
            (Front, 0.0, DOOR),
            (Front, 3.0, WINDOW),
            (Back, 1.0, WINDOW),
            (Back, -1.0, WINDOW),
            (East, 0.0, CHIMNEY),
            (West, 0.0, WINDOW),
        ],
        BuildingPlan::Farmhouse => &[
            (Front, -3.0, WINDOW),
            (Front, 0.0, DOOR),
            (Front, 2.0, WINDOW),
            (Back, 2.0, WINDOW),
            (Back, -2.0, WINDOW),
            (East, -0.5, WINDOW),
            (West, 0.0, CHIMNEY),
        ],
        BuildingPlan::Smithy => &[
            (West, -1.5, WINDOW),
            (West, 2.5, WINDOW),
            (East, 2.5, WINDOW),
            (East, -1.5, WINDOW),
            (Front, 0.0, DOOR),
            (Back, 0.0, CHIMNEY),
        ],
    }
}

/// Whether the stretch `from..to` along `side` of `plan` is plain wall: within the wall and
/// clear of its [`openings`].
pub fn plain(plan: BuildingPlan, side: Side, from: f32, to: f32) -> bool {
    let (half, _) = side.extent(plan);
    from >= -half - 1e-3
        && to <= half + 1e-3
        && openings(plan)
            .iter()
            .filter(|(s, _, _)| *s == side)
            .all(|&(_, c, h)| to <= c - h || from >= c + h)
}

/// One of a plan's corners for the ivy's `corner-wrap`: its signs along plan x and z, the turn
/// that fits the piece to it, and the walls its front and its side run along, each with the end
/// of the stretch at the corner.
struct Corner {
    sign: [f32; 2],
    yaw: f32,
    front: (Side, f32),
    side: (Side, f32),
}

/// The four corners ([`Corner`]): the piece's +z face across the first wall, its +x face back
/// along the second, as the kit's `corner` modules turn (0, -90, 180 and 90°).
fn corners() -> [Corner; 4] {
    use Side::*;
    [
        Corner {
            sign: [1.0, 1.0],
            yaw: 0.0,
            front: (Front, 1.0),
            side: (East, 1.0),
        },
        Corner {
            sign: [-1.0, 1.0],
            yaw: -FRAC_PI_2,
            front: (West, 1.0),
            side: (Front, -1.0),
        },
        Corner {
            sign: [-1.0, -1.0],
            yaw: PI,
            front: (Back, -1.0),
            side: (West, -1.0),
        },
        Corner {
            sign: [1.0, -1.0],
            yaw: FRAC_PI_2,
            front: (East, -1.0),
            side: (Back, 1.0),
        },
    ]
}

/// The stretch along `side` a corner's run of `length` covers from the corner at `end` (+1 the
/// wall's positive end, -1 its negative one).
fn corner_run(plan: BuildingPlan, side: Side, end: f32, length: f32) -> (f32, f32) {
    let (half, _) = side.extent(plan);
    if end > 0.0 {
        (half - length, half)
    } else {
        (-half, -half + length)
    }
}

/// How far out of the wall's face the ivy's and moss's origin stands: the kit's window frames
/// and plinth stand 6 cm out of it.
pub const WALL_OUT: f32 = 0.07;

/// The height of the eaves over a building's base, which its ivy stays under: the kit's walls
/// are 3.6 m.
pub const EAVES: f32 = 3.45;

/// The share of buildings that carry ivy, and moss along their foundations.
const HOUSE_IVY_SHARE: f32 = 0.75;
const HOUSE_MOSS_SHARE: f32 = 0.6;

/// The steepest ground (its normal's height) a piece lies on.
const SLOPE: f32 = 0.72;

/// How far (m) below its host's foot a piece on the ground may lie: no further down a bank.
const DROP: f32 = 1.2;

/// The wetness (`ChunkSnapshot::wetness`) of ground under water or about to be, where no ivy or
/// moss lies.
const UNDER_WATER: f32 = 0.98;

/// The smallest moss cap laid, as its world scale (0.25: 0.2 × 0.4 m).
const MIN_CAP: f32 = 0.25;

/// How far (m) a rock looks for the trees that shade it.
const SHADE_REACH: f32 = 10.0;

/// Builds one piece.
fn piece(key: &str, origin: Vec3, rotation: Quat, scale: Vec3) -> Plant {
    Plant {
        model: Model {
            entry: entry_of(key) as u8,
            individual: 1,
        },
        world_from_local: Mat4::from_scale_rotation_translation(scale, rotation, origin),
        origin,
        scale: scale.x,
        tint: tint(origin.to_array()),
    }
}

/// Where a flat piece may lie at `(x, z)`, decided on the coarse lattice ([`Ground::coarse`])
/// so it is the same at every level of detail: on the chunk, gentle ground, no lower than
/// `floor`, out of the buildings' clearings and the water.
fn may_lie(ground: &Ground, x: f32, z: f32, floor: f32) -> bool {
    !ground.built(x, z, 0.5) && may_lie_by_a_wall(ground, x, z, floor)
}

/// [`may_lie`] inside a building's clearing too: at the foot of its walls.
fn may_lie_by_a_wall(ground: &Ground, x: f32, z: f32, floor: f32) -> bool {
    ground.coarse(x, z).is_some_and(|(height, normal)| {
        normal.y >= SLOPE && height >= floor && ground.coarse_wetness(x, z) < UNDER_WATER
    })
}

/// A flat piece on the drawn ground at `(x, z)` where it [`may_lie`], tilted with the ground,
/// turned by `yaw` and sunk `sink`.
#[allow(clippy::too_many_arguments)]
fn on_ground(
    ground: &Ground,
    key: &str,
    x: f32,
    z: f32,
    yaw: f32,
    scale: f32,
    sink: f32,
    floor: f32,
) -> Option<Plant> {
    if !may_lie(ground, x, z, floor) {
        return None;
    }
    let (height, normal) = ground.sample(x, z)?;
    let rotation = Quat::from_rotation_arc(Vec3::Y, normal) * Quat::from_rotation_y(yaw);
    Some(piece(
        key,
        Vec3::new(x, height - sink, z),
        rotation,
        Vec3::splat(scale),
    ))
}

/// The ivy and moss of a chunk's `trees` and its `ground`'s rocks and buildings ([module
/// docs](self)). Deterministic: a pure function of its inputs.
pub fn overgrowth(trees: &[WorldInstance], ground: &Ground, fit: &PlantFit) -> Vec<Plant> {
    let Some((_, _, step)) = ground.frame() else {
        return Vec::new();
    };
    let near = step <= UNDERSTORY_STEP + 1e-3;
    let sizes = Sizes::of(fit);
    let mut plants = Vec::new();
    for tree in trees {
        on_tree(tree, ground, fit, &sizes, near, &mut plants);
    }
    for rock in ground.rocks {
        on_rock(rock, trees, ground, &sizes, near, &mut plants);
    }
    for building in ground.buildings {
        on_building(building, ground, &sizes, near, &mut plants);
    }
    plants
}

/// Whether the understory lays surface roots round `tree`'s foot (`crate::understory`'s rule),
/// which a moss ring would lie in.
fn rooted(tree: &WorldInstance, ancient: bool) -> bool {
    let conifer = tree.species.is_some_and(TreeSpecies::is_conifer);
    !conifer && !ancient && tree_size(tree) > 0.45 && hash(tree.position, 40) < 0.4
}

fn on_tree(
    tree: &WorldInstance,
    ground: &Ground,
    fit: &PlantFit,
    sizes: &Sizes,
    near: bool,
    plants: &mut Vec<Plant>,
) {
    let (Some(planted), Some(species)) = (plant_tree(tree), tree.species) else {
        return;
    };
    let p = tree.position;
    let size = tree_size(tree);
    let ancient = planted.model.entry().kit == KitName::OldGrowth;
    let floor = p[1] - DROP;
    // The tree as it stands on the drawn ground.
    let standing = root(planted, ground, fit);
    if let Some(trunk) = trunk_of(planted.model).filter(|_| size >= OLD_SIZE) {
        let axis = standing.world_from_local.transform_point3(Vec3::new(
            trunk.centre[0],
            0.0,
            trunk.centre[1],
        ));
        let bark = trunk.middle * planted.scale;
        if hash(p, 60) < ivy_share(species) {
            let k = (bark / sizes.wrap_radius).clamp(0.4, 2.2);
            let climb = 1.0 + 0.2 * hash(p, 61);
            let yaw = TAU * hash(p, 62);
            plants.push(piece(
                "ivy.kit.column-wrap",
                axis,
                Quat::from_rotation_y(yaw),
                Vec3::new(k, k * climb, k),
            ));
            // A creeper running out from the foot on the side the wrap faces, its vines
            // starting at the bark.
            if near && hash(p, 63) < 0.7 {
                let kc = 0.75 + 0.35 * hash(p, 64);
                let reach = trunk.foot * planted.scale + CREEPER_BACK * kc * 0.92;
                let (x, z) = (axis.x + reach * yaw.sin(), axis.z + reach * yaw.cos());
                plants.extend(on_ground(
                    ground,
                    "ivy.kit.ground-creeper",
                    x,
                    z,
                    yaw,
                    kc,
                    0.02,
                    floor,
                ));
            }
        }
        if near
            && !rooted(tree, ancient)
            && hash(p, 66) < 0.35
            && may_lie(ground, axis.x, axis.z, floor)
        {
            if let Some((height, normal)) = ground.sample(axis.x, axis.z) {
                let k = (trunk.foot * planted.scale / sizes.ring_half_width).clamp(0.5, 2.5);
                // Its wide ends (local ±x) north and south.
                let yaw = FRAC_PI_2 + 0.4 * (hash(p, 67) - 0.5);
                plants.push(piece(
                    "moss.kit.foot-ring",
                    Vec3::new(axis.x, height - 0.01, axis.z),
                    Quat::from_rotation_arc(Vec3::Y, normal) * Quat::from_rotation_y(yaw),
                    Vec3::splat(k),
                ));
            }
        }
    }
    if !near {
        return;
    }
    // Ivy creeping out of a broadleaf wood's edge into the shade on the open side.
    let broadleaf = !species.is_conifer();
    if broadleaf && size >= 0.3 && hash(p, 73) < 0.35 {
        let open = (0..8).find_map(|i| {
            let angle = TAU * (i as f32 + hash(p, 74)) / 8.0;
            let (x, z) = (p[0] + 9.0 * angle.cos(), p[2] + 9.0 * angle.sin());
            (!ground.coarse_biome(x, z, Biome::Forest as u8)).then_some(angle)
        });
        if let Some(angle) = open.filter(|_| ground.coarse_biome(p[0], p[2], Biome::Forest as u8)) {
            let distance = 2.0 + 2.5 * hash(p, 75);
            let (x, z) = (p[0] + distance * angle.cos(), p[2] + distance * angle.sin());
            let scale = 0.8 + 0.4 * hash(p, 76);
            // The vines start at the wood: the creeper's -z towards the tree.
            let yaw = (angle.cos()).atan2(angle.sin());
            plants.extend(on_ground(
                ground,
                "ivy.kit.ground-creeper",
                x,
                z,
                yaw,
                scale,
                0.02,
                floor,
            ));
        }
    }
    // Moss in the damp and the deep shade, on the north side.
    let (key, share) = match species {
        TreeSpecies::Alder => ("moss.kit.ground-mat", 0.5),
        TreeSpecies::Beech | TreeSpecies::Spruce => ("moss.kit.scatter", 0.25),
        _ => return,
    };
    if hash(p, 68) < share {
        let angle = -FRAC_PI_2 + 1.2 * (hash(p, 69) - 0.5);
        let distance = 1.2 + 1.8 * hash(p, 70);
        let (x, z) = (p[0] + distance * angle.cos(), p[2] + distance * angle.sin());
        let scale = 0.8 + 0.4 * hash(p, 71);
        plants.extend(on_ground(
            ground,
            key,
            x,
            z,
            TAU * hash(p, 72),
            scale,
            0.01,
            floor,
        ));
    }
}

/// How often a rock's moss site carries a cap, by kind; the old-growth kit's stones have theirs
/// painted, and debris none.
fn moss_share(kind: RockKind) -> f32 {
    match kind {
        RockKind::Outcrop | RockKind::Ledge => 0.5,
        RockKind::Block | RockKind::Talus | RockKind::Crag => 0.4,
        RockKind::Boulder => 0.45,
        _ => 0.0,
    }
}

fn on_rock(
    instance: &WorldInstance,
    trees: &[WorldInstance],
    ground: &Ground,
    sizes: &Sizes,
    near: bool,
    plants: &mut Vec<Plant>,
) {
    let Some(form) = instance.rock else {
        return;
    };
    let Some(rock) = worldgen_rocks::place(instance) else {
        return;
    };
    let p = instance.position;
    if form.kind == RockKind::Bank {
        if near {
            on_bank(&rock, ground, plants);
        }
        return;
    }
    // A rock standing in the water: its tops lie just over it, where moss would not grow.
    if ground.coarse_wetness(p[0], p[2]) >= UNDER_WATER {
        return;
    }
    let share = moss_share(form.kind);
    if share == 0.0 {
        return;
    }
    let shaded = trees.iter().any(|t| {
        (t.position[0] - p[0]).hypot(t.position[2] - p[2]) < SHADE_REACH && t.species.is_some()
    });
    let key = worldgen_rocks::PIECES[rock.piece].key;
    for (i, site) in ROCK_TOPS.iter().filter(|t| t.key == key).enumerate() {
        let i = i as u32;
        let normal = rock
            .world_from_local
            .transform_vector3(Vec3::from_array(site.normal))
            .normalize();
        if normal.y < 0.8 {
            continue;
        }
        let north = (-normal.z).max(0.0) * 1.5;
        let chance = share + if shaded { 0.25 } else { 0.0 } + north;
        if hash(p, 80 + 3 * i) >= chance {
            continue;
        }
        let centre = rock
            .world_from_local
            .transform_point3(Vec3::from_array(site.centre));
        // Not where the stone's foot is buried, well above the ground it stands on, and not over
        // the water.
        if centre.y < p[1] + 0.15 * rock.scale.max(1.0)
            || ground.coarse_wetness(centre.x, centre.z) >= UNDER_WATER
        {
            continue;
        }
        let k = site.scale * (0.85 + 0.15 * hash(p, 81 + 3 * i));
        // Too small to see on a small stone.
        if k * rock.scale < MIN_CAP {
            continue;
        }
        // The cap was fitted unturned; half a turn keeps it on the measured footprint.
        let flip = if hash(p, 82 + 3 * i) < 0.5 { 0.0 } else { PI };
        let local = Mat4::from_scale_rotation_translation(
            Vec3::splat(k),
            Quat::from_rotation_arc(Vec3::Y, Vec3::from_array(site.normal).normalize())
                * Quat::from_rotation_y(site.turn + flip),
            Vec3::from_array(site.centre),
        );
        plants.push(Plant {
            model: Model {
                entry: entry_of("moss.kit.top-cap") as u8,
                individual: 1,
            },
            world_from_local: rock.world_from_local * local,
            origin: centre,
            scale: k * rock.scale,
            tint: tint(centre.to_array()),
        });
    }
    // A ring of moss round the foot of a stone in the shade.
    let ringed = matches!(
        form.kind,
        RockKind::Boulder | RockKind::Block | RockKind::Talus
    );
    if near && ringed && shaded && hash(p, 95) < 0.5 {
        let shape = form.kind.shape(form.variant);
        let k = (shape.half[0] * rock.scale / sizes.ring_half_width).clamp(0.4, 3.0);
        if let Some(plant) = on_ground(
            ground,
            "moss.kit.foot-ring",
            p[0],
            p[2],
            instance.rotation,
            k,
            0.01,
            p[1] - DROP,
        ) {
            plants.push(plant);
        }
    }
}

/// Moss just above the waterline: a mat or scatter 1.2 to 2.5 m uphill of a bank stone, 0.2 to
/// 1.5 m above it.
fn on_bank(rock: &worldgen_rocks::Rock, ground: &Ground, plants: &mut Vec<Plant>) {
    let p = rock.origin.to_array();
    if hash(p, 90) >= 0.35 {
        return;
    }
    let Some((_, normal)) = ground.coarse(p[0], p[2]) else {
        return;
    };
    let uphill = -Vec3::new(normal.x, 0.0, normal.z);
    if uphill.length() < 0.05 {
        return;
    }
    let uphill = uphill.normalize();
    let distance = 1.2 + 1.3 * hash(p, 91);
    let (x, z) = (p[0] + uphill.x * distance, p[2] + uphill.z * distance);
    let key = if hash(p, 92) < 0.5 {
        "moss.kit.ground-mat"
    } else {
        "moss.kit.scatter"
    };
    let scale = 0.7 + 0.4 * hash(p, 93);
    let below = ground
        .coarse(x, z)
        .is_some_and(|(height, _)| height <= p[1] + 1.5);
    if below
        && let Some(plant) = on_ground(
            ground,
            key,
            x,
            z,
            TAU * hash(p, 94),
            scale,
            0.01,
            p[1] + 0.2,
        )
    {
        plants.push(plant);
    }
}

/// The ivy on a building's plain walls and corners, and the moss along the foot of its north
/// walls.
fn on_building(
    building: &BuildingPlacement,
    ground: &Ground,
    sizes: &Sizes,
    near: bool,
    plants: &mut Vec<Plant>,
) {
    let p = building.position;
    let plan = building.plan;
    let base = p[1];
    // The drawn ground at a wall's foot, down the foundation or up the buried plinth.
    let ground_at = |x: f32, z: f32| {
        let height = ground.sample(x, z).map_or(base, |(h, _)| h);
        height.clamp(base - building.foundation - 0.05, base + 0.45)
    };
    // How tall the ivy at a wall's foot may grow and stay under the eaves, the same at every
    // level of detail: from the coarse lattice's ground there ([`Ground::coarse`]), which the
    // drawn one lies within a few decimetres of, down the foundation or up the buried plinth.
    let climb_at = |x: f32, z: f32| {
        let height = ground.coarse(x, z).map_or(base + 0.4, |(h, _)| h + 0.3);
        base + EAVES - height.clamp(base - building.foundation - 0.05, base + 0.4)
    };
    let world = |[x, z]: [f32; 2]| {
        let [wx, _, wz] = building.to_world([x, 0.0, z]);
        (wx, wz)
    };
    let mut taken: Vec<(Side, f32, f32)> = Vec::new();
    let free = |taken: &[(Side, f32, f32)], side: Side, from: f32, to: f32| {
        plain(plan, side, from, to)
            && taken
                .iter()
                .filter(|(s, _, _)| *s == side)
                .all(|&(_, a, b)| to <= a - 0.2 || from >= b + 0.2)
    };
    if hash(p, 100) < HOUSE_IVY_SHARE {
        // One or two corners.
        let wanted = 1 + usize::from(hash(p, 101) < 0.6);
        let first = (hash(p, 102) * 4.0) as usize;
        let mut placed = 0;
        for c in 0..4 {
            if placed == wanted {
                break;
            }
            let corner = &corners()[(first + c) % 4];
            let mut k = 0.85 + 0.3 * hash(p, 103 + c as u32);
            let (front, front_end) = corner.front;
            let (side, side_end) = corner.side;
            let span_front = corner_run(plan, front, front_end, sizes.corner_front * k);
            let span_side = corner_run(plan, side, side_end, CORNER_SIDE * k);
            if !free(&taken, front, span_front.0, span_front.1)
                || !free(&taken, side, span_side.0, span_side.1)
            {
                continue;
            }
            let [width, depth] = plan.footprint();
            let at = [
                corner.sign[0] * (width * 0.5 + WALL_OUT),
                corner.sign[1] * (depth * 0.5 + WALL_OUT),
            ];
            let (x, z) = world(at);
            let y = ground_at(x, z) - 0.05;
            k = k.min(climb_at(x, z) / sizes.corner_height);
            plants.push(piece(
                "ivy.kit.corner-wrap",
                Vec3::new(x, y, z),
                Quat::from_rotation_y(building.yaw() + corner.yaw),
                Vec3::splat(k),
            ));
            taken.push((front, span_front.0, span_front.1));
            taken.push((side, span_side.0, span_side.1));
            placed += 1;
        }
        // A wall patch or a runner on two to four stretches of plain wall.
        let wanted = 2 + (hash(p, 110) * 3.0) as usize;
        let mut placed = 0;
        let first = (hash(p, 111) * 4.0) as usize;
        for w in 0..12u32 {
            if placed == wanted {
                break;
            }
            let side = Side::ALL[(first + w as usize) % 4];
            let (half, _) = side.extent(plan);
            let s = -half + 0.3 + (2.0 * half - 0.6) * hash(p, 112 + w);
            let along = side.along();
            let (x, z) = world(side.at(plan, s, WALL_OUT));
            let climb = climb_at(x, z);
            let fits = |([lo, hi], height): ([f32; 2], f32), k: f32| {
                let k = k.min(climb / height);
                let (a, b) = (s + along * lo * k, s + along * hi * k);
                let (from, to) = (a.min(b), a.max(b));
                free(&taken, side, from, to).then_some((from, to, k))
            };
            // A patch at 0.85 to 1.2 of the kit's size; a runner, a single stem, climbs 1.7 to
            // 2.6 m.
            let patch = 0.85 + 0.35 * hash(p, 220 + w);
            let runner = 1.6 + 0.8 * hash(p, 240 + w);
            let Some((key, (from, to, k))) = fits(sizes.wall_patch, patch)
                .map(|span| ("ivy.kit.wall-patch", span))
                .or_else(|| fits(sizes.runner, runner).map(|span| ("ivy.kit.runner", span)))
            else {
                continue;
            };
            let y = ground_at(x, z) - 0.05;
            plants.push(piece(
                key,
                Vec3::new(x, y, z),
                Quat::from_rotation_y(building.yaw() + side.yaw()),
                Vec3::splat(k),
            ));
            taken.push((side, from, to));
            placed += 1;
        }
    }
    if near && hash(p, 130) < HOUSE_MOSS_SHARE {
        on_foundation(building, ground, sizes, plants);
    }
}

/// Moss along the foot of a building's walls that face north (out of the sun): a `step-strip`,
/// or a `corner-strip` where the plain wall is short, on each stretch of plain wall (none at
/// the door, its steps or the chimney), lying on the drawn ground at the plinth's or socle's
/// foot.
fn on_foundation(
    building: &BuildingPlacement,
    ground: &Ground,
    sizes: &Sizes,
    plants: &mut Vec<Plant>,
) {
    let p = building.position;
    let plan = building.plan;
    let base = p[1];
    for (w, side) in Side::ALL.into_iter().enumerate() {
        let w = w as u32;
        let yaw = building.yaw() + side.yaw();
        // Facing north: the wall's outward +z towards world -z.
        if yaw.cos() > -0.3 {
            continue;
        }
        let (half, _) = side.extent(plan);
        // Strips 1.5 m apart along the wall, a little off their marks.
        let slots = ((2.0 * half - 0.6) / 1.5).floor().max(1.0) as u32;
        let pitch = (2.0 * half - 0.6) / slots as f32;
        for k in 0..slots {
            if hash(p, 131 + 4 * w + k) < 0.4 {
                continue;
            }
            let jitter = 0.15 * (hash(p, 160 + 4 * w + k) - 0.5);
            let s = -half + 0.3 + pitch * (k as f32 + 0.5) + jitter;
            let scale = 0.85 + 0.3 * hash(p, 180 + 4 * w + k);
            let fits = |half: f32| plain(plan, side, s - half * scale, s + half * scale);
            // The narrower strip at the wall's ends now and then.
            let end = (k == 0 || k + 1 == slots) && hash(p, 200 + 4 * w + k) < 0.5;
            let key = if !end && fits(sizes.step_strip_half) {
                "moss.kit.step-strip"
            } else if fits(sizes.corner_strip_half) {
                "moss.kit.corner-strip"
            } else {
                continue;
            };
            let [x, _, z] = building.to_world({
                let [x, z] = side.at(plan, s, WALL_OUT);
                [x, 0.0, z]
            });
            if !may_lie_by_a_wall(ground, x, z, base - building.foundation - 0.5) {
                continue;
            }
            let Some((height, normal)) = ground.sample(x, z) else {
                continue;
            };
            let y = height.clamp(base - building.socle_depth() - 0.05, base + 0.45) - 0.005;
            plants.push(piece(
                key,
                Vec3::new(x, y, z),
                Quat::from_rotation_arc(Vec3::Y, normal) * Quat::from_rotation_y(yaw),
                Vec3::splat(scale),
            ));
        }
    }
}

#[cfg(test)]
#[path = "overgrowth_tests.rs"]
mod tests;
