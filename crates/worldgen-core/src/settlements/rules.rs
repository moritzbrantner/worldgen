//! The settlement rules as data (#259): every number and choice the levels of
//! [`super`] read, in one value per rule set. The code walks the levels; what
//! it makes at each comes from here, so a new kind of settlement, a new plot
//! use or a new placement is a new entry, not a new module. The rules are
//! plain Rust data for now, shaped so they could be read from a file later
//! (an open owner question, `docs/settlements.md`).

use serde::Serialize;

/// A settlement's era (#258): which rules its buildings and streets follow.
/// Every settlement is medieval in the first look; later milestones vary it
/// per settlement.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Era {
    Medieval,
}

/// The sizes of settlement: one system at different sizes, a lone farm being
/// the smallest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SettlementKind {
    Farm,
    Hamlet,
    Village,
}

/// What a plot is used for (level 4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PlotUse {
    /// A house at the front, its garden round and behind it.
    House,
    /// A garden without a house.
    Garden,
    /// The village green at the centre, the first park.
    Green,
    /// Open ground in the village (#266): a plot too steep for a house, or
    /// too far out for a tended garden, left as meadow, without hedges or
    /// mowing. Orchards and pastures take it later (milestone 4).
    Meadow,
}

/// A way's level in the settlements' hierarchy (#266): its kind follows
/// from its level, the settlement's size and the era
/// ([`SettlementRules::way_style`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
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
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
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
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Profile {
    /// Its whole width.
    Full,
    /// Two wheel ruts, each `width` metres wide, their middles `apart`
    /// metres apart: a grass track, grass between and beside them.
    Ruts { width: f32, apart: f32 },
}

/// One kind of way (#266): its width, surface, profile and edge, as rule
/// data.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WayStyle {
    /// Its width, metres: what it keeps clear of plots and scenery, and
    /// levels.
    pub width: f32,
    /// Its surface by how far out it lies: up to each share of the
    /// settlement's outline radius from its centre, the first entry that
    /// reaches; the last beyond it, and along roads.
    pub surfaces: &'static [(f32, WaySurface)],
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
#[derive(Clone, Copy, Debug, PartialEq)]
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
#[derive(Clone, Copy, Debug, PartialEq)]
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
#[derive(Clone, Copy, Debug, PartialEq)]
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
#[derive(Clone, Copy, Debug, PartialEq)]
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
#[derive(Clone, Copy, Debug, PartialEq)]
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
#[derive(Clone, Copy, Debug, PartialEq)]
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
#[derive(Clone, Copy, Debug, PartialEq)]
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
#[derive(Clone, Copy, Debug, PartialEq)]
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
#[derive(Clone, Copy, Debug, PartialEq)]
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
    pub plots: &'static [PlotSize],
    /// The shallowest a plot is kept, metres: where a deeper one would
    /// cross a street or a plot kept before it, it is made shallower, down
    /// to this.
    pub min_depth: f32,
    /// The share of plots with a house, at the centre and at the outline.
    pub house_share: [f32; 2],
    /// The share of plots without a house that are tended, hedged gardens,
    /// at the centre and at the outline (#266); the rest, and every plot
    /// too steep for a house, are meadow.
    pub garden_share: [f32; 2],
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
#[derive(Clone, Copy, Debug, PartialEq)]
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
#[derive(Clone, Copy, Debug, PartialEq)]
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
}

/// How a plot opens (#266): its front on a street, or a gate in a hedge (a
/// lone farm).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Opening {
    Any,
    Street,
    Gate,
}

impl Opening {
    /// Whether a plot whose gate is `gate` (none on a street) opens so.
    pub fn admits(self, gate: Option<f32>) -> bool {
        match self {
            Self::Any => true,
            Self::Street => gate.is_none(),
            Self::Gate => gate.is_some(),
        }
    }
}

/// Where a placement rule places: the context it looks for in the plan.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Context {
    /// On plots of these uses.
    OnPlot(&'static [PlotUse]),
    /// In a line along these edges of plots of these uses, `inset` metres
    /// inside the plot, a place every `spacing` metres. A front on a street
    /// stays open; a front without one is open at its gate.
    AlongPlotEdges {
        uses: &'static [PlotUse],
        /// Whether the plot opens on a street, at a gate, or either (#266).
        opening: Opening,
        edges: &'static [Edge],
        /// How far inside the plot's edge the line runs, metres.
        inset: f32,
        /// How far apart the places along it are, metres.
        spacing: f32,
    },
    /// Along the borders between the open country's fields: the cells of a
    /// jittered grid `field` metres wide (a Voronoi pattern), `hedged` of the
    /// borders, within `band` metres of them, outside settlements.
    AlongFieldBorders { field: f32, hedged: f32, band: f32 },
    /// Where the plains meet the forest within `reach` metres.
    AlongForestEdge { reach: f32 },
}

/// One rule of level 5: what to place, where, and the share of the candidate
/// spots that get it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlacementRule {
    pub placement: Placement,
    pub context: Context,
    pub share: f32,
}

/// A complete rule set.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SettlementRules {
    pub era: Era,
    pub region: RegionRules,
    pub suitability: SuitabilityRules,
    pub roads: RoadRules,
    /// From the largest size down: a site takes the first whose
    /// [`KindRules::min_score`] it reaches.
    pub kinds: &'static [KindRules],
    /// The way kinds (#266), by level, era and settlement size.
    pub ways: &'static [WayKindRule],
    pub farm: FarmRules,
    pub placements: &'static [PlacementRule],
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

/// A village street cobbled through its core, within 42 % of the outline's
/// radius, and gravel beyond (#266; the terrain set's `cobble` layer,
/// asset-tooling#1184).
pub const COBBLED_CORE: &[(f32, WaySurface)] =
    &[(0.42, WaySurface::Cobble), (1.0, WaySurface::Gravel)];

const GRAVEL_ROAD: WayStyle = WayStyle {
    width: 4.0,
    surfaces: GRAVEL,
    profile: Profile::Full,
    edge: 0.45,
};
const DIRT_ROAD: WayStyle = WayStyle {
    width: 3.4,
    surfaces: EARTH,
    profile: Profile::Full,
    edge: 0.55,
};
const VILLAGE_STREET: WayStyle = WayStyle {
    width: 5.0,
    surfaces: COBBLED_CORE,
    profile: Profile::Full,
    edge: 0.4,
};
const HAMLET_STREET: WayStyle = WayStyle {
    width: 4.0,
    surfaces: EARTH,
    ..VILLAGE_STREET
};
const GRASS_TRACK: WayStyle = WayStyle {
    width: 3.0,
    surfaces: EARTH,
    profile: Profile::Ruts {
        width: 0.55,
        apart: 1.5,
    },
    edge: 0.22,
};
const FOOTPATH: WayStyle = WayStyle {
    width: 1.8,
    surfaces: EARTH,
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
        kinds: &[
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
                plots: VILLAGE_PLOTS,
                min_depth: 16.0,
                house_share: [0.97, 0.75],
                garden_share: [0.5, 0.1],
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
                plots: VILLAGE_PLOTS,
                min_depth: 16.0,
                house_share: [0.9, 0.6],
                garden_share: [0.45, 0.1],
                plot_rise: 3.5,
            },
        ],
        ways: MEDIEVAL_WAYS,
        farm: FarmRules {
            cell: 112.0,
            share: 0.55,
            min_suitability: 0.12,
            keep: 18.0,
            search: 4.0,
            garden: 3.8,
            gate: 2.5,
        },
        placements: &[
            PlacementRule {
                placement: Placement::House {
                    setback: [0.4, 1.5],
                    path: 1.4,
                },
                context: Context::OnPlot(&[PlotUse::House]),
                share: 1.0,
            },
            PlacementRule {
                placement: Placement::Lawn { fade: 2.5 },
                context: Context::OnPlot(&[PlotUse::House, PlotUse::Garden, PlotUse::Green]),
                share: 1.0,
            },
            PlacementRule {
                placement: Placement::Hedge { grown: [0.45, 1.0] },
                // Gardens and lone farms hedged all round, a farm open at its
                // gate (#259).
                context: Context::AlongPlotEdges {
                    uses: &[PlotUse::Garden],
                    opening: Opening::Any,
                    edges: &[Edge::Front, Edge::Back, Edge::Left, Edge::Right],
                    inset: 0.8,
                    spacing: 1.7,
                },
                share: 0.85,
            },
            PlacementRule {
                placement: Placement::Hedge { grown: [0.45, 1.0] },
                context: Context::AlongPlotEdges {
                    uses: &[PlotUse::House],
                    opening: Opening::Gate,
                    edges: &[Edge::Front, Edge::Back, Edge::Left, Edge::Right],
                    inset: 0.8,
                    spacing: 1.7,
                },
                share: 0.85,
            },
            // A village house's plot at its back only (#266): the houses along
            // a street read as a row, not as hedged allotments.
            PlacementRule {
                placement: Placement::Hedge { grown: [0.45, 1.0] },
                context: Context::AlongPlotEdges {
                    uses: &[PlotUse::House],
                    opening: Opening::Street,
                    edges: &[Edge::Back],
                    inset: 0.8,
                    spacing: 1.7,
                },
                share: 0.85,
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
        ],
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

    /// The first placement rule placing a lawn: its fade and context.
    pub(crate) fn lawn(&self) -> Option<(f32, &'static [PlotUse])> {
        self.placements
            .iter()
            .find_map(|rule| match (rule.placement, rule.context) {
                (Placement::Lawn { fade }, Context::OnPlot(uses)) => Some((fade, uses)),
                _ => None,
            })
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
            .map_or(FOOTPATH, |rule| rule.style)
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
    pub(crate) fn house(&self) -> Option<([f32; 2], f32, &'static [PlotUse])> {
        self.placements
            .iter()
            .find_map(|rule| match (rule.placement, rule.context) {
                (Placement::House { setback, path }, Context::OnPlot(uses)) => {
                    Some((setback, path, uses))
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
