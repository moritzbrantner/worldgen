//! The settlement rules as data (#259): every number and choice the levels of
//! [`super`] read, in one value per rule set. The code walks the levels; what
//! it makes at each comes from here, so a new kind of settlement, a new plot
//! use or a new placement is a new entry, not a new module. The rules are
//! plain Rust data that JSON can fill as well (`rules/json.rs`): the Studio producer
//! reads overrides of [`SettlementRules::MEDIEVAL`] (`docs/studio-producer.md`).

use std::borrow::Cow::{self, Borrowed};

use serde::{Deserialize, Serialize};

mod json;
pub use json::RulesError;
use json::limits;

/// A list of rules: the constants' own, or one read from JSON.
pub type List<T> = Cow<'static, [T]>;

/// A settlement's era (#258): which rules its buildings and streets follow.
/// Every settlement is medieval in the first look; later milestones vary it
/// per settlement.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Era {
    Medieval,
}

/// The sizes of settlement: one system at different sizes, a lone farm being
/// the smallest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SettlementKind {
    Farm,
    Hamlet,
    Village,
}

/// What a plot is used for (level 4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PlotUse {
    /// A house at the front, its front garden by the street and its kitchen
    /// garden, orchard, yard or pasture behind it, by the rules' division
    /// ([`DivisionRule`], #268).
    House,
    /// A kitchen garden without a house (#268): beds and paths.
    Garden,
    /// The village green at the centre, the first park.
    Green,
    /// Fruit trees in rows (#268): a plot without a house, or too steep for
    /// one.
    Orchard,
    /// Fenced meadow (#268): on the village's edge and on plots too steep
    /// for a house.
    Pasture,
}

impl PlotUse {
    pub const ALL: [Self; 5] = [
        Self::House,
        Self::Garden,
        Self::Green,
        Self::Orchard,
        Self::Pasture,
    ];
}

/// What a part of a plot holds (level 4, #268). A plot is divided along its
/// depth into parts, front to back, by the rules' [`DivisionRule`]s, as a
/// shape grammar's split divides a lot (Müller et al. 2006, CGA's
/// `Subdiv`), and each part is filled by the placement rules naming it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PartUse {
    /// By the street, round the house: a lawn with flowers.
    FrontGarden,
    /// Beds laid across it with paths between them.
    KitchenGarden,
    /// Fruit trees in rows aligned with the plot, mown under them.
    Orchard,
    /// Packed earth behind a farmstead with its woodpile, cart and trough.
    Yard,
    /// Meadow for grazing, with a trough and a tree for shade.
    Pasture,
    /// The village green's lawn.
    Green,
}

impl PartUse {
    pub const ALL: [Self; 6] = [
        Self::FrontGarden,
        Self::KitchenGarden,
        Self::Orchard,
        Self::Yard,
        Self::Pasture,
        Self::Green,
    ];
}

/// How deep one band of a plot's division reaches (#268), front to back.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub enum Depth {
    /// From the plot's front to this far behind its house's back wall; on a
    /// plot without a house, nothing.
    House(f32),
    /// This many metres.
    Metres(f32),
    /// This share of what the bands before it leave.
    Share(f32),
    /// All that is left.
    Rest,
}

/// One band of a plot's division (#268).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Band {
    pub part: PartUse,
    pub depth: Depth,
}

/// How plots of one use and frontage are divided (level 4, #268): its bands
/// front to back, `share` of the plots it matches. A band shallower than
/// [`PlotRules::least_part`] joins the one before it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DivisionRule {
    pub plot: PlotUse,
    /// The plot's frontage (m) this division suits, from and below.
    #[serde(with = "limits")]
    pub width: [f32; 2],
    pub share: f32,
    pub bands: List<Band>,
}

/// What a plot without a house is used for (#268), by how far out it lies:
/// `share` of them by the green and at the outline. The `steep` uses also
/// take the plots too steep for a house, so no plot is left empty.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VacantUse {
    #[serde(rename = "use")]
    pub use_: PlotUse,
    pub share: [f32; 2],
    pub steep: bool,
}

/// What a plot's boundary is (#268). Each is built from asset-tooling's
/// village garden kit (asset-tooling#1187) but the hedge, which is the
/// shrubs' (`woodland-bushes`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Boundary {
    Hedge,
    Wattle,
    PostAndRail,
    Picket,
    DryStoneWall,
}

impl Boundary {
    pub const ALL: [Self; 5] = [
        Self::Hedge,
        Self::Wattle,
        Self::PostAndRail,
        Self::Picket,
        Self::DryStoneWall,
    ];

    /// Its family in asset-tooling's `village-garden` kit (asset-tooling#1187's contract: the
    /// pieces `village-garden.kit.<family>.<role>`, `segment`, `post`, `gate`, a wall's `end`
    /// and `corner`); none for a hedge, which is the shrubs'.
    pub fn kit_family(self) -> Option<&'static str> {
        match self {
            Self::Hedge => None,
            Self::Wattle => Some("fence-wattle"),
            Self::PostAndRail => Some("fence-rail"),
            Self::Picket => Some("fence-picket"),
            Self::DryStoneWall => Some("wall-dry"),
        }
    }
}

/// A fruit tree's kind (#268), of asset-tooling's `village-garden` kit
/// (`village-garden.kit.apple`, `-young`, and so on).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Fruit {
    Apple,
    Pear,
    Plum,
}

impl Fruit {
    /// Its key in the kit, young or grown.
    pub fn kit_key(self, young: bool) -> &'static str {
        match (self, young) {
            (Self::Apple, false) => "village-garden.kit.apple",
            (Self::Apple, true) => "village-garden.kit.apple-young",
            (Self::Pear, false) => "village-garden.kit.pear",
            (Self::Pear, true) => "village-garden.kit.pear-young",
            (Self::Plum, false) => "village-garden.kit.plum",
            (Self::Plum, true) => "village-garden.kit.plum-young",
        }
    }
}

/// What lies beyond one edge of a plot (#268), which decides its boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EdgeKind {
    /// A street, lane or road: the plot's front, or a side along a way.
    Street,
    /// The side of a neighbouring plot.
    Neighbour,
    /// The back of the plot behind it.
    Back,
    /// Open land: nothing of the settlement beyond.
    Field,
}

/// One rule of the boundaries (#268): along edges of kind `edge` of plots
/// of `uses`, in `era`, with a wealth within `wealth`, the boundary is drawn
/// from `kinds` by their shares; what their shares leave of 1 stays open.
/// The first rule matching an edge decides it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BoundaryRule {
    pub edge: EdgeKind,
    pub era: Era,
    pub uses: List<PlotUse>,
    pub wealth: [f32; 2],
    pub kinds: List<(Boundary, f32)>,
}

/// What kind of tree a [`Placement::Trees`] rule plants.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TreeKind {
    /// Apple, pear and plum from the garden kit (asset-tooling#1187).
    Fruit,
    /// A broadleaf garden tree: a young oak, beech or birch of the forests'
    /// kits, not a fruit tree.
    Broadleaf,
}

/// A yard's or pasture's piece from the garden kit (asset-tooling#1187).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Prop {
    Woodpile,
    ChoppingBlock,
    Barrel,
    Trough,
    Handcart,
    Haystack,
}

/// Where in its part a [`Placement::Props`] rule stands a piece.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Spot {
    /// Against the house's back wall, else the part's front.
    ByHouse,
    /// By the plot's gate, else the part's front.
    ByGate,
    /// In a back corner.
    Corner,
}

/// A way's level in the settlements' hierarchy (#266): its kind follows
/// from its level, the settlement's size and the era
/// ([`SettlementRules::way_style`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WayLevel {
    /// A road between two settlements, of the lesser one's size.
    Road,
    /// A main street, or the lane round the green.
    Street,
    /// A back lane, into land too deep to reach from the streets.
    Lane,
}

/// What a way's ground is made of (#266). Each surface draws with one ground
/// layer of asset-tooling's `greyhaven-terrain` set ([`Self::layer`]).
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
#[serde(rename_all = "camelCase")]
pub enum WaySurface {
    /// A gravel road or street.
    #[default]
    Gravel,
    /// Trodden earth: a dirt road, a footpath, a grass track's ruts.
    Earth,
    /// Wet, churned earth.
    Mud,
    /// Cobbles (asset-tooling#1184).
    Cobble,
}

impl WaySurface {
    pub const ALL: [Self; 4] = [Self::Gravel, Self::Earth, Self::Mud, Self::Cobble];

    /// The terrain set's layer it draws with.
    pub fn layer(self) -> &'static str {
        match self {
            Self::Gravel => "gravel",
            Self::Earth => "path",
            Self::Mud => "mud",
            Self::Cobble => "cobble",
        }
    }

    /// The colour it reads at on average (#268), on the ground's vertex
    /// colour scale: the ground under it and round its edge takes it, the far
    /// terrain draws it, and the scene tints its layer to it on average as
    /// the textured ground's layers are tinted to the vertex colours
    /// (`worldgen-scene`'s `GroundLayers::tint`, #127), so a ribbon's fading
    /// edge meets ground of its own colour. The set's mean colours
    /// (`greyhaven-terrain`'s `meanColor`) brightened as the ground's are;
    /// the cobbles a grey stone, apart from the brown of gravel and earth.
    pub fn color(self) -> [f32; 3] {
        match self {
            Self::Gravel => [0.23, 0.18, 0.12],
            Self::Earth => [0.34, 0.26, 0.18],
            Self::Mud => [0.12, 0.09, 0.06],
            Self::Cobble => [0.31, 0.30, 0.28],
        }
    }

    /// Its index in [`Self::ALL`].
    pub fn index(self) -> u8 {
        self as u8
    }

    /// The surface of index `index` ([`Self::index`]).
    pub fn of_index(index: u8) -> Option<Self> {
        Self::ALL.get(usize::from(index)).copied()
    }
}

/// How a way's surface lies across it (#266).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub enum Profile {
    /// Its whole width.
    Full,
    /// Two wheel ruts, each `width` metres wide, their middles `apart`
    /// metres apart: a grass track, grass between and beside them.
    Ruts { width: f32, apart: f32 },
}

/// One kind of way (#266): its width, surface, profile and edge, as rule
/// data.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WayStyle {
    /// Its width, metres: what it keeps clear of plots and scenery, and
    /// levels.
    pub width: f32,
    /// Its surface by how far out it lies: up to each share of the
    /// settlement's outline radius from its centre, the first entry that
    /// reaches; the last beyond it, and along roads.
    pub surfaces: List<(f32, WaySurface)>,
    pub profile: Profile,
    /// How far (m) its surface blends into the ground on each side of its
    /// edge.
    pub edge: f32,
}

impl WayStyle {
    /// The surface `out` (a share of the outline's radius) from the centre.
    pub fn surface_at(&self, out: f32) -> WaySurface {
        self.surfaces
            .iter()
            .find(|(reach, _)| out <= *reach)
            .or(self.surfaces.last())
            .map_or(WaySurface::Earth, |(_, surface)| *surface)
    }

    /// The strips of surface across it: each one's offset from its middle
    /// and half width, metres.
    pub fn strips(&self) -> Vec<[f32; 2]> {
        match self.profile {
            Profile::Full => vec![[0.0, self.width * 0.5]],
            Profile::Ruts { width, apart } => {
                vec![[-apart * 0.5, width * 0.5], [apart * 0.5, width * 0.5]]
            }
        }
    }

    /// How far outside its surface a point `across` metres from its middle
    /// (signed, to its left) lies, metres; negative on it.
    pub fn off_surface(&self, across: f32) -> f32 {
        match self.profile {
            Profile::Full => across.abs() - self.width * 0.5,
            Profile::Ruts { width, apart } => (across.abs() - apart * 0.5).abs() - width * 0.5,
        }
    }
}

/// One rule of the way kinds (#266): ways of `level` in settlements of
/// `settlement`'s size and of `era` are of `style`, `share` of them; a way
/// draws between the rules that match it by their shares.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WayKindRule {
    pub level: WayLevel,
    pub era: Era,
    /// The settlement's size; for a road, the lesser of its two ends'.
    pub settlement: SettlementKind,
    pub share: f32,
    pub style: WayStyle,
}

/// One edge of a plot, in its own frame: the front (+z) faces its street, or
/// its gate where it has no street.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Edge {
    Front,
    Back,
    Left,
    Right,
}

/// Level 1: where settlements stand.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RegionRules {
    /// Side of the region's cells, metres: each cell holds at most one
    /// hamlet or village, so they keep about this far apart.
    pub cell: f32,
    /// Candidate spots along each side of a cell, inside its inner part: the
    /// site is the most suitable of them (the land's suitability sampled as
    /// Emilien et al. sample their interest map).
    pub candidates: u32,
    /// The world's density setting, `0` none to `1` the default and beyond:
    /// scales the chance a suitable cell holds a settlement and a farm.
    pub density: f32,
    /// The chance a cell of suitability 1 holds a settlement at density 1.
    pub share: f32,
}

/// How well the land suits building, `0` to `1`, from the fields worldgen
/// already has (#258): a product of factors in the manner of Horizon Zero
/// Dawn's density layers.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SuitabilityRules {
    /// Per biome (`Biome` order: plains, forest, drylands, alpine, tundra):
    /// open plains suit best, deep forest, drylands and mountains little.
    pub biome: [f32; 5],
    /// The ground's slope (rise per metre over [`Self::probe`]) at which the
    /// suitability starts to fall and at which it is gone.
    pub flat: [f32; 2],
    /// How far apart (m) the height probes measuring that slope stand.
    pub probe: f32,
    /// Heights (m) at which the suitability starts to fall and is gone: the
    /// valleys suit, the rock above them not.
    pub low: [f32; 2],
    /// How near (m) water a spot must be to count as by a river or lake, the
    /// crossings and shores people settle by, fading out to this far.
    pub water_reach: [f32; 2],
    /// How much more suitable a spot by the water is (a factor `1 +` this).
    pub water_bonus: f32,
    /// How far (m) from the water's edge a site keeps, fading in: no village
    /// stands in the flood.
    pub water_keep: [f32; 2],
}

/// A way's route over the terrain: the weighted anisotropic shortest path of
/// Galin et al. (*Procedural Generation of Roads*, 2010), the road model
/// Emilien et al. (2012) lay their villages' streets with. The roads between
/// settlements and a village's main streets and back lanes read the same
/// cost, each on its own lattice and corridor.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PathRules {
    /// The lattice step (m) of the least-cost route.
    pub step: f32,
    /// Half width of the route's search corridor: this share of its length,
    /// at least and at most these metres.
    pub corridor: [f32; 3],
    /// The grade (rise per metre) a way climbs at the cost of
    /// `1 + grade_cost` times its length; steeper costs as the square.
    pub max_grade: f32,
    pub grade_cost: f32,
    /// How far round each lattice node (m) the route reads the ground's
    /// height, averaging five samples; 0 reads the node's own.
    pub relief: f32,
    /// The cost (m) of turning a radian between two steps, as its square:
    /// a few gentle turns cost less than one sharp one, so the route
    /// sweeps round a rise instead of following every ripple of the ground.
    pub curvature: f32,
    /// Extra cost of a lattice node under water, metres: a ford.
    pub water_cost: f32,
    /// The deepest water (m) a way fords; a node deeper costs
    /// [`Self::deep_cost`] more, so a way crosses where the water is
    /// shallow. A crossing deeper than this would need a bridge.
    pub ford_depth: f32,
    pub deep_cost: f32,
    /// How far (m) the route may stray from its lattice steps when they are
    /// simplified (Ramer–Douglas–Peucker) before it is rounded.
    pub simplify: f32,
    /// Passes of Chaikin's corner cutting that round the route.
    pub smoothing: u32,
}

/// Level 1: the roads between neighbouring settlements.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RoadRules {
    /// The longest road between two neighbours, metres; farther apart, they
    /// stay unlinked.
    pub max_link: f32,
    /// Its route over the terrain.
    pub path: PathRules,
}

/// Level 2: the village green, a lawn at the centre that follows the
/// ground: stretched along the slope's level line, where the ground is
/// flattest, its outline rounded by a few smooth lobes.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GreenRules {
    /// Its mean radius, metres; 0 for none.
    pub radius: f32,
    /// How much longer than wide it is (a share of the radius each way), on
    /// flat ground and from [`Self::slope`] up.
    pub stretch: [f32; 2],
    /// The slope (rise per metre) from which it is stretched the most.
    pub slope: f32,
    /// How far (a share of the radius) its outline's smaller lobes reach.
    pub wobble: f32,
}

/// Level 2: the back lanes (#266). Only where the land between two
/// neighbouring main streets is deeper than their frontage plots reach does
/// a lane run out into it, from the green's lane or forking off the nearer
/// street, and split it into blocks; so lanes never ring the green.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LaneRules {
    /// The least depth (m) of land the two streets' frontage plots leave
    /// unreached between them for a lane to run into it.
    pub room: f32,
    /// The chance a gap with room takes its lanes.
    pub share: f32,
    /// The most lanes in one gap.
    pub most: u32,
    /// How far (m) a lane's waypoints wander to either side.
    pub wander: f32,
}

/// One size of plot a block is cut into (level 3): a mix of narrow cottages
/// and wide farmsteads in every block.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlotSize {
    /// The share of plots this size by the green and at the outline (#266):
    /// narrow cottages crowd the core, farmsteads the edge.
    pub share: [f32; 2],
    /// Its frontage along the street, metres, drawn between these.
    pub width: [f32; 2],
    /// How deep it reaches back from the street, metres, drawn between
    /// these.
    pub depth: [f32; 2],
}

/// Levels 2 to 4 for one size of settlement.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct KindRules {
    pub kind: SettlementKind,
    /// The site's score from which a settlement is this size.
    pub min_score: f32,
    /// Radius of the outline, metres: the main streets run to it.
    pub radius: f32,
    /// The green at the centre.
    pub green: GreenRules,
    /// At least this many main streets leave the centre: the roads to the
    /// neighbours, and spurs where there are fewer.
    pub streets: u32,
    /// The main streets' and lanes' route over the terrain.
    pub path: PathRules,
    pub lanes: LaneRules,
    /// The sizes the blocks are cut into.
    pub plots: List<PlotSize>,
    /// The shallowest a plot is kept, metres: where a deeper one would
    /// cross a street or a plot kept before it, it is made shallower, down
    /// to this.
    pub min_depth: f32,
    /// The share of plots with a house, at the centre and at the outline.
    pub house_share: [f32; 2],
    /// What the plots without a house are used for (#268), by how far out
    /// they lie; the plots too steep for a house take the steep uses.
    pub vacant: List<VacantUse>,
    /// The steepest rise (m) of the ground across a plot it is kept on.
    pub plot_rise: f32,
}

impl KindRules {
    /// The deepest plot of any size, metres.
    pub fn deepest(&self) -> f32 {
        self.plots
            .iter()
            .map(|size| size.depth[1])
            .fold(0.0, f32::max)
    }
}

/// Lone farms: a settlement of one plot, on a finer grid of its own.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FarmRules {
    /// Side of the farms' cells, metres.
    pub cell: f32,
    /// The chance a cell of suitability 1 holds a farm at density 1.
    pub share: f32,
    /// The least suitability a farm stands on.
    pub min_suitability: f32,
    /// How far (m) beyond a hamlet's or village's outline and a road's edge a
    /// farm keeps.
    pub keep: f32,
    /// How far the farm's house looks round its spot for flatter ground:
    /// steps of this many metres, two each way.
    pub search: f32,
    /// How far beyond the house's clearing its garden plot reaches, metres.
    pub garden: f32,
    /// Half the width of its gate in front of the door, metres.
    pub gate: f32,
}

/// What a placement rule places.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub enum Placement {
    /// A house from the kit's plans, its door to the plot's front, and a
    /// trodden path `path` metres wide from its steps to the street. Its
    /// door steps keep `setback` metres back from the plot's front by the
    /// green and at the outline (#266): the core's houses stand at the
    /// street.
    House { setback: [f32; 2], path: f32 },
    /// Hedge bushes, scaled between these in the shrubs' scale range.
    Hedge { grown: [f32; 2] },
    /// A mown lawn: the ground tended in full, fading over this many metres
    /// beyond (#255).
    Lawn { fade: f32 },
    /// A kitchen garden's beds (#268), as cottage gardens are dug: a path
    /// `path` metres wide down the part's middle from front to back, and
    /// either side of it beds across the plot, each `bed` metres deep,
    /// `walk` apart, `margin` inside the part; dug soil drawn with
    /// `surface`'s layer, crops every `crop` metres along them from the
    /// garden kit (asset-tooling#1187).
    Beds {
        bed: f32,
        walk: f32,
        path: f32,
        margin: f32,
        surface: WaySurface,
        crop: f32,
    },
    /// Trees of `kind` (#268) in rows aligned with the plot, `spacing`
    /// metres apart across it and along it, `margin` inside the part, at
    /// most `most` of them; offset by half a step every other row, as
    /// orchards are planted in a quincunx.
    Trees {
        kind: TreeKind,
        #[serde(with = "limits")]
        spacing: [f32; 2],
        margin: f32,
        most: u32,
    },
    /// The part's ground as `surface` (#268), `margin` inside it: a yard's
    /// packed earth.
    Ground { surface: WaySurface, margin: f32 },
    /// A piece of the garden kit at `spot` in the part (#268).
    Props { prop: Prop, spot: Spot },
    /// The meadow's flowers grown in the part (#268): `ChunkSnapshot::flowers`, where the
    /// meadow blooms whether or not the part is mown (`worldgen-meadow`'s bloom).
    Flowers,
}

/// Where a placement rule places: the context it looks for in the plan.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub enum Context {
    /// On plots of these uses.
    OnPlot(List<PlotUse>),
    /// In parts of plots of these uses (#268).
    InPart(List<PartUse>),
    /// Along the borders between the open country's fields: the cells of a
    /// jittered grid `field` metres wide (a Voronoi pattern), `hedged` of the
    /// borders, within `band` metres of them, outside settlements.
    AlongFieldBorders { field: f32, hedged: f32, band: f32 },
    /// Where the plains meet the forest within `reach` metres.
    AlongForestEdge { reach: f32 },
}

/// One rule of level 5: what to place, where, and the share of the candidate
/// spots that get it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlacementRule {
    pub placement: Placement,
    pub context: Context,
    pub share: f32,
}

/// How the boundaries run (#268): `inset` metres inside the plot's edge; a
/// gate `gate` metres wide where a path meets one, `field_gate` wide into an
/// orchard or pasture; a hedge's bushes every `spacing` metres, `share` of
/// them kept, grown between `grown` of the shrubs' scale range.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BoundaryRules {
    pub inset: f32,
    pub hedge_inset: f32,
    pub gate: f32,
    pub field_gate: f32,
    pub spacing: f32,
    pub share: f32,
    pub grown: [f32; 2],
    /// A plot's wealth (`0` to `1`): this much by the green falling to none
    /// at the outline, and the rest of 1 drawn per plot.
    pub core_wealth: f32,
    pub rules: List<BoundaryRule>,
}

/// Level 4 within the plots (#268): how plots are divided into parts and
/// bounded.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlotRules {
    pub divisions: List<DivisionRule>,
    /// The shallowest part (m): a shallower band joins the one before it.
    pub least_part: f32,
    /// A plot whose ground rises more than this (m) across it is steep: it
    /// takes only the steep vacant uses, as a plot too steep for a house
    /// does (#268).
    pub steep_rise: f32,
    pub boundaries: BoundaryRules,
}

/// A complete rule set. As JSON, its fields and variants are in camelCase and
/// `null` ends an open range ([`Self::overridden`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SettlementRules {
    pub era: Era,
    pub region: RegionRules,
    pub suitability: SuitabilityRules,
    pub roads: RoadRules,
    /// From the largest size down: a site takes the first whose
    /// [`KindRules::min_score`] it reaches.
    pub kinds: List<KindRules>,
    /// The way kinds (#266), by level, era and settlement size.
    pub ways: List<WayKindRule>,
    pub farm: FarmRules,
    /// The plots' division and boundaries (#268).
    pub plots: PlotRules,
    pub placements: List<PlacementRule>,
}

/// The route of a village's main streets and lanes: Galin et al. 2010's
/// cost, as the roads', on a finer lattice in a narrower corridor.
const STREET_PATH: PathRules = PathRules {
    step: 5.0,
    corridor: [0.2, 10.0, 24.0],
    max_grade: 0.08,
    grade_cost: 6.0,
    relief: 2.5,
    curvature: 12.0,
    water_cost: 120.0,
    ford_depth: 0.6,
    deep_cost: 2000.0,
    simplify: 2.0,
    smoothing: 3,
};

/// A village's plots: narrow cottages, houses, and wide, deep farmsteads, in
/// every block; the cottages crowd the core and the farmsteads the edge
/// (#266).
const VILLAGE_PLOTS: &[PlotSize] = &[
    PlotSize {
        share: [0.65, 0.3],
        width: [9.5, 12.5],
        depth: [18.0, 26.0],
    },
    PlotSize {
        share: [0.3, 0.38],
        width: [12.5, 17.0],
        depth: [22.0, 30.0],
    },
    PlotSize {
        share: [0.05, 0.32],
        width: [19.0, 26.0],
        depth: [28.0, 38.0],
    },
];

/// The way kinds (#266). A road between villages is gravel, one to a hamlet
/// a dirt road; a village's main streets are cobbled through the core and
/// gravel beyond ([`COBBLED_CORE`]), a hamlet's earth; back lanes are grass
/// tracks, some footpaths.
const GRAVEL: &[(f32, WaySurface)] = &[(1.0, WaySurface::Gravel)];
const EARTH: &[(f32, WaySurface)] = &[(1.0, WaySurface::Earth)];

/// The surface of the trodden paths the house rule lays from the doors and
/// the kitchen gardens' middles (#268).
pub const PATH_SURFACE: WaySurface = WaySurface::Earth;

/// A village street cobbled through its core, within 42 % of the outline's
/// radius, and gravel beyond (#266; the terrain set's `cobble` layer,
/// asset-tooling#1184).
pub const COBBLED_CORE: &[(f32, WaySurface)] =
    &[(0.42, WaySurface::Cobble), (1.0, WaySurface::Gravel)];

const GRAVEL_ROAD: WayStyle = WayStyle {
    width: 4.0,
    surfaces: Borrowed(GRAVEL),
    profile: Profile::Full,
    edge: 0.45,
};
const DIRT_ROAD: WayStyle = WayStyle {
    width: 3.4,
    surfaces: Borrowed(EARTH),
    profile: Profile::Full,
    edge: 0.55,
};
const VILLAGE_STREET: WayStyle = WayStyle {
    width: 5.0,
    surfaces: Borrowed(COBBLED_CORE),
    profile: Profile::Full,
    edge: 0.4,
};
const HAMLET_STREET: WayStyle = WayStyle {
    width: 4.0,
    surfaces: Borrowed(EARTH),
    profile: Profile::Full,
    edge: 0.4,
};
const GRASS_TRACK: WayStyle = WayStyle {
    width: 3.0,
    surfaces: Borrowed(EARTH),
    profile: Profile::Ruts {
        width: 0.55,
        apart: 1.5,
    },
    edge: 0.22,
};
const FOOTPATH: WayStyle = WayStyle {
    width: 1.8,
    surfaces: Borrowed(EARTH),
    profile: Profile::Full,
    edge: 0.35,
};

/// The way kinds of [`SettlementRules::MEDIEVAL`].
const MEDIEVAL_WAYS: &[WayKindRule] = &[
    WayKindRule {
        level: WayLevel::Road,
        era: Era::Medieval,
        settlement: SettlementKind::Village,
        share: 1.0,
        style: GRAVEL_ROAD,
    },
    WayKindRule {
        level: WayLevel::Road,
        era: Era::Medieval,
        settlement: SettlementKind::Hamlet,
        share: 1.0,
        style: DIRT_ROAD,
    },
    WayKindRule {
        level: WayLevel::Street,
        era: Era::Medieval,
        settlement: SettlementKind::Village,
        share: 1.0,
        style: VILLAGE_STREET,
    },
    WayKindRule {
        level: WayLevel::Street,
        era: Era::Medieval,
        settlement: SettlementKind::Hamlet,
        share: 1.0,
        style: HAMLET_STREET,
    },
    WayKindRule {
        level: WayLevel::Lane,
        era: Era::Medieval,
        settlement: SettlementKind::Village,
        share: 0.65,
        style: GRASS_TRACK,
    },
    WayKindRule {
        level: WayLevel::Lane,
        era: Era::Medieval,
        settlement: SettlementKind::Village,
        share: 0.35,
        style: FOOTPATH,
    },
    WayKindRule {
        level: WayLevel::Lane,
        era: Era::Medieval,
        settlement: SettlementKind::Hamlet,
        share: 1.0,
        style: GRASS_TRACK,
    },
];

/// How a medieval village's plots are divided (#268), front to back: the
/// toft and croft of the excavated villages (Beresford and Hurst, *Deserted
/// Medieval Villages*, 1971): the house and its front garden on the street,
/// a kitchen garden behind it, and on the wider plots an orchard or a
/// farmstead's yard and its paddock.
const MEDIEVAL_DIVISIONS: &[DivisionRule] = {
    const FRONT: Band = Band {
        part: PartUse::FrontGarden,
        depth: Depth::House(1.0),
    };
    const fn band(part: PartUse, depth: Depth) -> Band {
        Band { part, depth }
    }
    use Depth::{Metres, Rest, Share};
    use PartUse::{KitchenGarden, Orchard, Pasture, Yard};
    &[
        // Cottages: a kitchen garden behind the house.
        DivisionRule {
            plot: PlotUse::House,
            width: [0.0, 12.5],
            share: 1.0,
            bands: Borrowed(&[FRONT, band(KitchenGarden, Rest)]),
        },
        // Houses: a kitchen garden, often an orchard behind it.
        DivisionRule {
            plot: PlotUse::House,
            width: [12.5, 19.0],
            share: 0.55,
            bands: Borrowed(&[FRONT, band(KitchenGarden, Share(0.55)), band(Orchard, Rest)]),
        },
        DivisionRule {
            plot: PlotUse::House,
            width: [12.5, 19.0],
            share: 0.45,
            bands: Borrowed(&[FRONT, band(KitchenGarden, Rest)]),
        },
        // Farmsteads: a yard behind the house, then a kitchen garden and an
        // orchard, or a paddock.
        DivisionRule {
            plot: PlotUse::House,
            width: [19.0, f32::INFINITY],
            share: 0.55,
            bands: Borrowed(&[
                FRONT,
                band(Yard, Metres(9.0)),
                band(KitchenGarden, Share(0.45)),
                band(Orchard, Rest),
            ]),
        },
        DivisionRule {
            plot: PlotUse::House,
            width: [19.0, f32::INFINITY],
            share: 0.45,
            bands: Borrowed(&[FRONT, band(Yard, Metres(10.0)), band(Pasture, Rest)]),
        },
        DivisionRule {
            plot: PlotUse::Garden,
            width: [0.0, f32::INFINITY],
            share: 1.0,
            bands: Borrowed(&[band(KitchenGarden, Rest)]),
        },
        DivisionRule {
            plot: PlotUse::Orchard,
            width: [0.0, f32::INFINITY],
            share: 1.0,
            bands: Borrowed(&[band(Orchard, Rest)]),
        },
        DivisionRule {
            plot: PlotUse::Pasture,
            width: [0.0, f32::INFINITY],
            share: 1.0,
            bands: Borrowed(&[band(Pasture, Rest)]),
        },
        DivisionRule {
            plot: PlotUse::Green,
            width: [0.0, f32::INFINITY],
            share: 1.0,
            bands: Borrowed(&[band(PartUse::Green, Rest)]),
        },
    ]
};

/// The medieval boundaries (#268), by what lies beyond a plot's edge and its
/// wealth: wattle hurdles between neighbours and along the street, a dry
/// stone wall before the better houses, hedges at the back and onto the
/// fields, post and rail round orchards and paddocks. The hedges are the
/// shrubs'; the rest wait for the garden kit (asset-tooling#1187). Picket
/// fences are a later era's.
const MEDIEVAL_BOUNDARIES: &[BoundaryRule] = {
    use Boundary::{DryStoneWall, Hedge, PostAndRail, Wattle};
    use EdgeKind::{Back, Field, Neighbour, Street};
    const DWELLING: &[PlotUse] = &[PlotUse::House, PlotUse::Garden];
    const GRAZING: &[PlotUse] = &[PlotUse::Orchard, PlotUse::Pasture];
    const fn rule(
        edge: EdgeKind,
        uses: &'static [PlotUse],
        wealth: [f32; 2],
        kinds: &'static [(Boundary, f32)],
    ) -> BoundaryRule {
        BoundaryRule {
            edge,
            era: Era::Medieval,
            uses: Borrowed(uses),
            wealth,
            kinds: Borrowed(kinds),
        }
    }
    &[
        rule(
            Street,
            DWELLING,
            [0.65, 1.0],
            &[(DryStoneWall, 0.6), (Wattle, 0.3)],
        ),
        rule(
            Street,
            DWELLING,
            [0.0, 0.65],
            &[(Wattle, 0.55), (Hedge, 0.15)],
        ),
        rule(
            Street,
            GRAZING,
            [0.0, 1.0],
            &[(PostAndRail, 0.6), (Hedge, 0.3)],
        ),
        // Houses along a street read as a row: their sides are low wattle
        // or open, never hedged (#266); so are the orchards and paddocks
        // between them, fenced, not boxed in hedges.
        rule(Neighbour, DWELLING, [0.0, 1.0], &[(Wattle, 0.6)]),
        rule(
            Neighbour,
            GRAZING,
            [0.0, 1.0],
            &[(PostAndRail, 0.65), (Hedge, 0.15)],
        ),
        rule(
            Back,
            &PlotUse::ALL,
            [0.7, 1.0],
            &[(DryStoneWall, 0.3), (Hedge, 0.5)],
        ),
        rule(
            Back,
            &PlotUse::ALL,
            [0.0, 0.7],
            &[(Hedge, 0.7), (Wattle, 0.15)],
        ),
        rule(
            Field,
            GRAZING,
            [0.0, 1.0],
            &[(PostAndRail, 0.55), (Hedge, 0.35)],
        ),
        rule(
            Field,
            &PlotUse::ALL,
            [0.0, 1.0],
            &[(Hedge, 0.5), (Wattle, 0.35)],
        ),
    ]
};

/// What a village's plots without a house hold (#268): kitchen gardens by
/// the green, orchards between, pastures at the edge; the plots too steep
/// for a house are orchards or pastures.
const VILLAGE_VACANT: &[VacantUse] = &[
    VacantUse {
        use_: PlotUse::Garden,
        share: [0.55, 0.15],
        steep: false,
    },
    VacantUse {
        use_: PlotUse::Orchard,
        share: [0.35, 0.35],
        steep: true,
    },
    VacantUse {
        use_: PlotUse::Pasture,
        share: [0.1, 0.5],
        steep: true,
    },
];

impl SettlementRules {
    /// The medieval villages of the first look (#259).
    pub const MEDIEVAL: Self = Self {
        era: Era::Medieval,
        region: RegionRules {
            cell: 640.0,
            candidates: 4,
            density: 1.0,
            share: 1.0,
        },
        suitability: SuitabilityRules {
            biome: [1.0, 0.3, 0.45, 0.05, 0.4],
            flat: [0.04, 0.16],
            probe: 18.0,
            low: [5.0, 9.0],
            water_reach: [40.0, 160.0],
            water_bonus: 0.5,
            water_keep: [12.0, 30.0],
        },
        roads: RoadRules {
            max_link: 1400.0,
            path: PathRules {
                step: 10.0,
                corridor: [0.25, 40.0, 160.0],
                simplify: 4.0,
                relief: 0.0,
                curvature: 0.0,
                deep_cost: 300.0,
                ..STREET_PATH
            },
        },
        kinds: Borrowed(&[
            KindRules {
                kind: SettlementKind::Village,
                min_score: 0.5,
                radius: 140.0,
                green: GreenRules {
                    radius: 15.0,
                    stretch: [0.12, 0.3],
                    slope: 0.08,
                    wobble: 0.08,
                },
                streets: 3,
                path: STREET_PATH,
                lanes: LaneRules {
                    room: 24.0,
                    share: 0.85,
                    most: 1,
                    wander: 4.0,
                },
                plots: Borrowed(VILLAGE_PLOTS),
                min_depth: 16.0,
                house_share: [0.97, 0.75],
                vacant: Borrowed(VILLAGE_VACANT),
                plot_rise: 3.5,
            },
            KindRules {
                kind: SettlementKind::Hamlet,
                min_score: 0.22,
                radius: 70.0,
                green: GreenRules {
                    radius: 9.0,
                    stretch: [0.12, 0.3],
                    slope: 0.08,
                    wobble: 0.08,
                },
                streets: 2,
                path: STREET_PATH,
                lanes: LaneRules {
                    room: 30.0,
                    share: 0.5,
                    most: 1,
                    wander: 3.0,
                },
                plots: Borrowed(VILLAGE_PLOTS),
                min_depth: 16.0,
                house_share: [0.9, 0.6],
                vacant: Borrowed(VILLAGE_VACANT),
                plot_rise: 3.5,
            },
        ]),
        ways: Borrowed(MEDIEVAL_WAYS),
        farm: FarmRules {
            cell: 112.0,
            share: 0.55,
            min_suitability: 0.12,
            keep: 18.0,
            search: 4.0,
            garden: 3.8,
            gate: 2.5,
        },
        plots: PlotRules {
            divisions: Borrowed(MEDIEVAL_DIVISIONS),
            least_part: 4.0,
            steep_rise: 2.2,
            boundaries: BoundaryRules {
                inset: 0.3,
                hedge_inset: 0.8,
                gate: 1.2,
                field_gate: 3.0,
                spacing: 1.7,
                share: 0.85,
                grown: [0.45, 1.0],
                core_wealth: 0.6,
                rules: Borrowed(MEDIEVAL_BOUNDARIES),
            },
        },
        placements: Borrowed(&[
            PlacementRule {
                placement: Placement::House {
                    setback: [0.4, 1.5],
                    path: 1.4,
                },
                context: Context::OnPlot(Borrowed(&[PlotUse::House])),
                share: 1.0,
            },
            // The plots' contents (#268), part by part. Mown where people
            // live, walk and pick: the front gardens, the kitchen gardens'
            // walks, the orchards and the green; the pastures are grazed
            // meadow. The front gardens' flowers grow on their lawn.
            PlacementRule {
                placement: Placement::Lawn { fade: 2.5 },
                context: Context::InPart(Borrowed(&[
                    PartUse::FrontGarden,
                    PartUse::KitchenGarden,
                    PartUse::Orchard,
                    PartUse::Green,
                ])),
                share: 1.0,
            },
            PlacementRule {
                placement: Placement::Flowers,
                context: Context::InPart(Borrowed(&[PartUse::FrontGarden])),
                share: 1.0,
            },
            PlacementRule {
                placement: Placement::Beds {
                    bed: 1.3,
                    walk: 0.6,
                    path: 0.9,
                    margin: 1.0,
                    surface: WaySurface::Mud,
                    crop: 0.45,
                },
                context: Context::InPart(Borrowed(&[PartUse::KitchenGarden])),
                share: 1.0,
            },
            PlacementRule {
                placement: Placement::Trees {
                    kind: TreeKind::Fruit,
                    spacing: [6.0, 6.5],
                    margin: 2.5,
                    most: 32,
                },
                context: Context::InPart(Borrowed(&[PartUse::Orchard])),
                share: 1.0,
            },
            // A broadleaf tree in a back corner of some kitchen gardens and
            // yards, one or two for shade in a pasture.
            PlacementRule {
                placement: Placement::Trees {
                    kind: TreeKind::Broadleaf,
                    spacing: [f32::INFINITY; 2],
                    margin: 2.2,
                    most: 1,
                },
                context: Context::InPart(Borrowed(&[PartUse::KitchenGarden, PartUse::Yard])),
                share: 0.35,
            },
            PlacementRule {
                placement: Placement::Trees {
                    kind: TreeKind::Broadleaf,
                    spacing: [16.0, 18.0],
                    margin: 3.5,
                    most: 2,
                },
                context: Context::InPart(Borrowed(&[PartUse::Pasture])),
                share: 0.7,
            },
            PlacementRule {
                placement: Placement::Ground {
                    surface: WaySurface::Earth,
                    margin: 0.8,
                },
                context: Context::InPart(Borrowed(&[PartUse::Yard])),
                share: 1.0,
            },
            PlacementRule {
                placement: Placement::Props {
                    prop: Prop::Woodpile,
                    spot: Spot::ByHouse,
                },
                context: Context::InPart(Borrowed(&[PartUse::Yard])),
                share: 1.0,
            },
            PlacementRule {
                placement: Placement::Props {
                    prop: Prop::ChoppingBlock,
                    spot: Spot::ByHouse,
                },
                context: Context::InPart(Borrowed(&[PartUse::Yard])),
                share: 0.7,
            },
            PlacementRule {
                placement: Placement::Props {
                    prop: Prop::Handcart,
                    spot: Spot::Corner,
                },
                context: Context::InPart(Borrowed(&[PartUse::Yard])),
                share: 0.6,
            },
            // A trough by every pasture's gate, by some yards'.
            PlacementRule {
                placement: Placement::Props {
                    prop: Prop::Trough,
                    spot: Spot::ByGate,
                },
                context: Context::InPart(Borrowed(&[PartUse::Pasture])),
                share: 1.0,
            },
            PlacementRule {
                placement: Placement::Props {
                    prop: Prop::Trough,
                    spot: Spot::ByGate,
                },
                context: Context::InPart(Borrowed(&[PartUse::Yard])),
                share: 0.5,
            },
            PlacementRule {
                placement: Placement::Props {
                    prop: Prop::Haystack,
                    spot: Spot::Corner,
                },
                context: Context::InPart(Borrowed(&[PartUse::Pasture])),
                share: 0.4,
            },
            PlacementRule {
                placement: Placement::Props {
                    prop: Prop::Barrel,
                    spot: Spot::ByHouse,
                },
                context: Context::InPart(Borrowed(&[PartUse::KitchenGarden])),
                share: 0.3,
            },
            // A forest's edge before a field's border, as `hedges.rs` had it.
            PlacementRule {
                placement: Placement::Hedge { grown: [0.3, 1.0] },
                context: Context::AlongForestEdge { reach: 7.0 },
                share: 0.5,
            },
            PlacementRule {
                placement: Placement::Hedge { grown: [0.45, 1.0] },
                context: Context::AlongFieldBorders {
                    field: 58.0,
                    hedged: 0.55,
                    band: 1.3,
                },
                share: 0.85,
            },
        ]),
    };

    /// These rules with the world's density setting at `density`.
    pub const fn with_density(mut self, density: f32) -> Self {
        self.region.density = density;
        self
    }

    /// The rules of a settlement of `kind`; none for a farm, whose rules are
    /// [`Self::farm`].
    pub fn kind(&self, kind: SettlementKind) -> Option<&KindRules> {
        self.kinds.iter().find(|rules| rules.kind == kind)
    }

    /// The largest outline of any size, metres.
    pub fn largest_radius(&self) -> f32 {
        self.kinds.iter().map(|k| k.radius).fold(0.0, f32::max)
    }

    /// The first placement rule placing a lawn: its fade and the parts it
    /// mows (#268).
    pub(crate) fn lawn(&self) -> Option<(f32, &[PartUse])> {
        self.placements
            .iter()
            .find_map(|rule| match (rule.placement, &rule.context) {
                (Placement::Lawn { fade }, Context::InPart(parts)) => Some((fade, &**parts)),
                _ => None,
            })
    }

    /// The division of a plot of `use_` and frontage `width` (#268), drawn by
    /// `draw` (`0..1`) between the rules that match it by their shares.
    pub fn division(&self, use_: PlotUse, width: f32, draw: f32) -> Option<&DivisionRule> {
        let matching = || {
            self.plots
                .divisions
                .iter()
                .filter(move |rule| rule.plot == use_)
                .filter(move |rule| (rule.width[0]..rule.width[1]).contains(&width))
        };
        let total: f32 = matching().map(|rule| rule.share).sum();
        let mut left = draw * total;
        matching()
            .find(|rule| {
                left -= rule.share;
                left < 0.0
            })
            .or_else(|| matching().last())
    }

    /// The use of a plot without a house `out` from the green (`0`) to the
    /// outline (`1`) under `kind`'s rules, drawn by `draw` (`0..1`) by the
    /// uses' shares there; of the steep uses only, for a plot too steep for
    /// a house (#268). A pasture where none matches.
    pub fn vacant_use(&self, kind: &KindRules, out: f32, steep: bool, draw: f32) -> PlotUse {
        let share = |v: &VacantUse| v.share[0] + (v.share[1] - v.share[0]) * out.clamp(0.0, 1.0);
        let matching = || kind.vacant.iter().filter(move |v| v.steep || !steep);
        let total: f32 = matching().map(share).sum();
        let mut left = draw * total;
        matching()
            .find(|v| {
                left -= share(v);
                left < 0.0
            })
            .or_else(|| matching().last())
            .map_or(PlotUse::Pasture, |v| v.use_)
    }

    /// The boundary along an edge of kind `edge` of a plot of `use_` with
    /// `wealth` (#268), drawn by `draw` (`0..1`) from the first rule that
    /// matches; `None` where it stays open.
    pub fn boundary(
        &self,
        edge: EdgeKind,
        use_: PlotUse,
        wealth: f32,
        draw: f32,
    ) -> Option<Boundary> {
        let rule = self.plots.boundaries.rules.iter().find(|rule| {
            rule.edge == edge
                && rule.era == self.era
                && rule.uses.contains(&use_)
                && (rule.wealth[0]..=rule.wealth[1]).contains(&wealth)
        })?;
        let mut left = draw;
        rule.kinds
            .iter()
            .find(|(_, share)| {
                left -= share;
                left < 0.0
            })
            .map(|(boundary, _)| *boundary)
    }

    /// Every surface the rules lay on the ground: the ways' and the plots'
    /// (beds, yards, paths; #268).
    pub fn ground_surfaces(&self) -> Vec<WaySurface> {
        let mut surfaces: Vec<WaySurface> = self
            .ways
            .iter()
            .flat_map(|rule| rule.style.surfaces.iter().map(|(_, surface)| *surface))
            .chain(
                self.placements
                    .iter()
                    .filter_map(|rule| match rule.placement {
                        Placement::Beds { surface, .. } | Placement::Ground { surface, .. } => {
                            Some(surface)
                        }
                        Placement::House { path, .. } if path > 0.0 => Some(PATH_SURFACE),
                        _ => None,
                    }),
            )
            .collect();
        surfaces.sort();
        surfaces.dedup();
        surfaces
    }

    /// The kind of a way of `level` in a settlement of `kind` (for a road,
    /// the lesser of its ends), drawn by `draw` (`0..1`) between the rules
    /// that match it by their shares; a footpath where none does.
    pub fn way_style(&self, level: WayLevel, kind: SettlementKind, draw: f32) -> WayStyle {
        let matching = || {
            self.ways
                .iter()
                .filter(move |rule| rule.level == level && rule.era == self.era)
                .filter(move |rule| rule.settlement == kind)
        };
        let total: f32 = matching().map(|rule| rule.share).sum();
        let mut left = draw * total;
        matching()
            .find(|rule| {
                left -= rule.share;
                left < 0.0
            })
            .or(matching().last())
            .map_or(FOOTPATH, |rule| rule.style.clone())
    }

    /// The widest way of any kind, metres.
    pub fn widest_way(&self) -> f32 {
        self.ways
            .iter()
            .map(|rule| rule.style.width + rule.style.edge * 2.0)
            .fold(0.0, f32::max)
    }

    /// The first placement rule placing houses: its setback by the green and
    /// at the outline, path width and plot uses.
    pub(crate) fn house(&self) -> Option<([f32; 2], f32, &[PlotUse])> {
        self.placements
            .iter()
            .find_map(|rule| match (rule.placement, &rule.context) {
                (Placement::House { setback, path }, Context::OnPlot(uses)) => {
                    Some((setback, path, &**uses))
                }
                _ => None,
            })
    }

    /// The deepest plot of any size of settlement, metres.
    pub fn deepest_plot(&self) -> f32 {
        self.kinds
            .iter()
            .map(KindRules::deepest)
            .fold(0.0, f32::max)
    }
}

impl Default for SettlementRules {
    fn default() -> Self {
        Self::MEDIEVAL
    }
}
