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
    /// The road's width, metres.
    pub width: f32,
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

/// Level 2: the back lanes. Where the land between two neighbouring main
/// streets is deeper than their frontage plots, a lane runs across it from
/// one street to the other, about the green, and splits it into blocks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LaneRules {
    /// The lane's width, metres.
    pub width: f32,
    /// How far out (m) a lane runs beyond the green's lane or the lane
    /// before it, drawn between these.
    pub spacing: [f32; 2],
    /// The least deep land (m) left between the two streets' frontage
    /// plots, at the lane's distance, for a lane to run there.
    pub room: f32,
    /// The chance a gap with room takes its lane.
    pub share: f32,
    /// The most lanes out from the green in one gap.
    pub most: u32,
    /// How far (m) a lane's waypoints wander out or in.
    pub wander: f32,
    /// The widest turn about the green (radians) between two waypoints.
    pub turn: f32,
}

/// One size of plot a block is cut into (level 3): a mix of narrow cottages
/// and wide farmsteads in every block.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlotSize {
    /// The share of plots this size.
    pub share: f32,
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
    /// The streets' width, metres.
    pub street_width: f32,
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
    /// trodden path `path` metres wide from its steps to the street.
    House { setback: f32, path: f32 },
    /// Hedge bushes, scaled between these in the shrubs' scale range.
    Hedge { grown: [f32; 2] },
    /// A mown lawn: the ground tended in full, fading over this many metres
    /// beyond (#255).
    Lawn { fade: f32 },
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
    pub farm: FarmRules,
    pub placements: &'static [PlacementRule],
}

const GARDENS: &[PlotUse] = &[PlotUse::House, PlotUse::Garden];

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
/// every block.
const VILLAGE_PLOTS: &[PlotSize] = &[
    PlotSize {
        share: 0.4,
        width: [10.0, 13.0],
        depth: [18.0, 26.0],
    },
    PlotSize {
        share: 0.35,
        width: [13.0, 18.0],
        depth: [22.0, 30.0],
    },
    PlotSize {
        share: 0.25,
        width: [19.0, 26.0],
        depth: [28.0, 38.0],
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
            width: 4.0,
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
                street_width: 5.0,
                path: STREET_PATH,
                lanes: LaneRules {
                    width: 3.5,
                    spacing: [50.0, 60.0],
                    room: 16.0,
                    share: 0.85,
                    most: 2,
                    wander: 5.0,
                    turn: 0.6,
                },
                plots: VILLAGE_PLOTS,
                min_depth: 16.0,
                house_share: [0.85, 0.5],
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
                street_width: 4.5,
                path: STREET_PATH,
                lanes: LaneRules {
                    width: 3.5,
                    spacing: [46.0, 54.0],
                    room: 24.0,
                    share: 0.5,
                    most: 1,
                    wander: 4.0,
                    turn: 0.6,
                },
                plots: VILLAGE_PLOTS,
                min_depth: 16.0,
                house_share: [0.75, 0.45],
                plot_rise: 3.5,
            },
        ],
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
                    setback: 1.5,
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
                context: Context::AlongPlotEdges {
                    uses: GARDENS,
                    edges: &[Edge::Front, Edge::Back, Edge::Left, Edge::Right],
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

    /// The first placement rule placing houses: its setback, path width and
    /// plot uses.
    pub(crate) fn house(&self) -> Option<(f32, f32, &'static [PlotUse])> {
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
