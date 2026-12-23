//! Settlements (#258, first look #259): villages, hamlets and lone farms and
//! the roads between them, generated top-down on one rule system
//! (`docs/settlements.md`).
//!
//! Each level is decided whole and then divided; a level only refines its
//! parent and never changes its shape:
//!
//! 1. **region** ([`region`]): settlement sites where the land suits them
//!    (a density layer of the fields worldgen has, scaled by the world's
//!    density setting) and the roads linking neighbours over the terrain;
//! 2. **settlement** ([`layout`]): its outline, main streets and green;
//! 3. **blocks and plots**: the strips along the streets and round the
//!    green, cut into plots;
//! 4. **plot uses**: house, garden or green, a house plot divided into the
//!    house and its garden;
//! 5. **placements** ([`placements`]): what stands where by context, the
//!    houses on house plots, hedges along garden edges and the fields'
//!    borders, lawn on gardens and the green, from [`SettlementRules`]'
//!    placement rules.
//!
//! The rules ([`SettlementRules`]) are data; the levels read them. Hedges
//! (`hedges.rs` before), the tended gardens (`land_use.rs`, #255) and the
//! houses (`buildings.rs`, #126) are placed by them.
//!
//! **Streaming.** Every level is a pure function of the world and the rules,
//! evaluated from the region down for any area ([`SettlementPlan::of_area`]):
//! a chunk gathers the plan of its own ground and a margin, so a road or plot
//! crossing a chunk border is the same from both sides at every level of
//! detail. A process-wide memo keeps what each level decided, keyed by the
//! world and the rules; it only saves work and never changes a result.

mod geometry;
mod layout;
mod placements;
mod plots;
mod region;
mod rules;
mod ways;

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::{Arc, Mutex, MutexGuard};

use serde::Serialize;

pub use geometry::{Bounds, Rect};
pub use layout::{Block, Green, Plot, Settlement};
pub(crate) use placements::hedge_shrubs;
pub(crate) use plots::garden_trees;
pub use plots::{Content, Part, Piece, PlotBoundary, Segment, fit_run};
pub use region::{Road, suitability};
pub use rules::{
    Band, Boundary, BoundaryRule, BoundaryRules, COBBLED_CORE, Context, Depth, DivisionRule, Edge,
    EdgeKind, Era, FarmRules, Fruit, GreenRules, KindRules, LaneRules, PATH_SURFACE, PartUse,
    PathRules, Placement, PlacementRule, PlotRules, PlotSize, PlotUse, Profile, Prop, RegionRules,
    RoadRules, SettlementKind, SettlementRules, Spot, SuitabilityRules, TreeKind, VacantUse,
    WayKindRule, WayLevel, WayStyle, WaySurface,
};
pub use ways::{
    Ground, Projection, SHOULDER, STATION, TRANSITION, WAY_FLOATS, Way, WayKind, WayMesh,
    pack_ways, ribbon_lift, ribbon_station, ribbons, unpack_ways,
};

use crate::{
    BuildingPlacement, ChunkCoord, FinalSurface, SurfaceSource, TendedArea, TerrainSurface,
    chunk_origin, seeds::Layer, smoothstep,
};

/// A settlement's site (level 1): where it stands, how large it is and its
/// era.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Site {
    /// Its cell: a region cell for a hamlet or village, a farm cell for a
    /// farm.
    pub cell: [i32; 2],
    pub kind: SettlementKind,
    /// Its centre, world x and z.
    pub centre: [f32; 2],
    /// How well the land round it suits building, `0` to `1`.
    pub score: f32,
    /// The radius of its outline, metres.
    pub radius: f32,
    pub era: Era,
}

/// How far beyond a chunk its plan is gathered, metres: more than the
/// scenery's queries reach past its border (a tree's crown, a rock's
/// neighbours) plus their clearances, so a query near the border finds
/// every plot and way its neighbour finds.
pub const PLAN_MARGIN: f32 = 24.0;

/// Over how many metres beyond a road's or street's edge scenery and hedges
/// ease in ([`SettlementPlan::way_share`]).
pub const WAY_EDGE: f32 = 1.2;

/// Where the ground under `style`'s surface is bare (#266), metres from its
/// edge (negative inside): bare in full from the first, grass from the
/// second. The grass grows up to the edge, under its surface's fading
/// fringe, so no pale verge shows beyond it; a narrow strip (a grass track's
/// rut) is bare in its middle only, and keeps its grass between the ruts.
pub fn way_verge(style: &WayStyle) -> [f32; 2] {
    let narrowest = style
        .strips()
        .iter()
        .map(|strip| strip[1])
        .fold(f32::INFINITY, f32::min);
    [-(narrowest * 0.8).min(0.6), 0.5]
}

/// Where the ground under a plot's patch (a bed, a yard) is bare (#268),
/// metres from its edge: in full to its edge, grass from the second. On the
/// 2 m lattice the walks between a kitchen garden's beds are dug soil too.
pub const PATCH_VERGE: [f32; 2] = [0.0, 0.7];

/// Where the ground under a plot's path is bare (#268), metres from its edge:
/// in its middle only, the lawn growing to its edge, so no pale patch of
/// thinned lawn shows round it on the 2 m lattice. Its ribbon draws it.
pub const PATH_VERGE: [f32; 2] = [-0.45, 0.15];

/// Where under a house its bare ground eases into the garden (#263): metres
/// inside its walls, bare from the first, grass from the second. A lattice
/// step (2 m near the eye) inside (#268), so no vertex outside the walls is
/// bare and the grass between a bare vertex and the next thins only under
/// the walls: no pale patch shows round the house on the lattice. The grass
/// keeps off the footprint by the house's own clearing
/// ([`BuildingPlacement::grass_clearing`]).
pub const HOUSE_SKIRT: [f32; 2] = [2.4, 1.4];

/// Entries a memo map keeps before it starts over.
const MEMO_CAP: usize = 1 << 14;

/// What the levels decided for one world and one rule set, kept for the
/// chunks that ask again.
pub(crate) struct Memo {
    /// The world's final surface: the houses are fitted to it.
    pub(crate) surface: TerrainSurface,
    /// The same surface read with the world's own seeds only
    /// ([`TerrainSurface::world_level`]): levels 1 to 3 read it, so an edit
    /// to an area's seeds moves no site, road or plot, only the houses it
    /// stands under (`docs/settlements.md`).
    pub(crate) coarse: TerrainSurface,
    pub(crate) rules: SettlementRules,
    /// The key the plan's random draws read.
    pub(crate) key: u64,
    sites: Mutex<HashMap<[i32; 2], Option<Site>>>,
    links: Mutex<HashMap<[i32; 2], Arc<Vec<[i32; 2]>>>>,
    roads: Mutex<HashMap<[[i32; 2]; 2], Option<Arc<Road>>>>,
    settlements: Mutex<HashMap<[i32; 2], Option<Arc<Settlement>>>>,
    farms: Mutex<HashMap<[i32; 2], Option<Arc<Settlement>>>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// `map`'s value for `key`, made by `make` (outside the lock) when absent.
fn cached<K: Eq + Hash + Copy, V: Clone>(
    map: &Mutex<HashMap<K, V>>,
    key: K,
    make: impl FnOnce() -> V,
) -> V {
    if let Some(value) = lock(map).get(&key) {
        return value.clone();
    }
    let value = make();
    let mut map = lock(map);
    if map.len() >= MEMO_CAP {
        map.clear();
    }
    map.entry(key).or_insert(value).clone()
}

impl Memo {
    fn new(surface: TerrainSurface, rules: SettlementRules) -> Self {
        let key = surface.field.shared(Layer::Terrain);
        Self {
            coarse: surface.world_level(),
            surface,
            rules,
            key,
            sites: Default::default(),
            links: Default::default(),
            roads: Default::default(),
            settlements: Default::default(),
            farms: Default::default(),
        }
    }

    /// The memo of `surface` under `rules`, shared by every caller in the
    /// process.
    fn of(surface: &TerrainSurface, rules: &SettlementRules) -> Arc<Self> {
        static MEMOS: Mutex<Vec<Arc<Memo>>> = Mutex::new(Vec::new());
        let mut memos = lock(&MEMOS);
        if let Some(memo) = memos
            .iter()
            .find(|memo| memo.rules == *rules && memo.surface == *surface)
        {
            return memo.clone();
        }
        if memos.len() >= 4 {
            memos.remove(0);
        }
        let memo = Arc::new(Self::new(surface.clone(), *rules));
        memos.push(memo.clone());
        memo
    }

    pub(crate) fn site(&self, cell: [i32; 2]) -> Option<Site> {
        cached(&self.sites, cell, || region::site(self, cell))
    }

    pub(crate) fn links(&self, cell: [i32; 2]) -> Arc<Vec<[i32; 2]>> {
        cached(&self.links, cell, || Arc::new(region::links(self, cell)))
    }

    pub(crate) fn road(&self, a: [i32; 2], b: [i32; 2]) -> Option<Arc<Road>> {
        cached(&self.roads, [a, b], || {
            region::road(self, a, b).map(Arc::new)
        })
    }

    fn settlement(&self, cell: [i32; 2]) -> Option<Arc<Settlement>> {
        cached(&self.settlements, cell, || {
            layout::settlement(self, cell).map(Arc::new)
        })
    }

    fn farm(&self, cell: [i32; 2]) -> Option<Arc<Settlement>> {
        cached(&self.farms, cell, || layout::farm(self, cell).map(Arc::new))
    }
}

/// The settlement plan of an area: every settlement and road that reaches
/// it, laid out whole.
#[derive(Clone, Debug, Default)]
pub struct SettlementPlan {
    /// Hamlets and villages by region cell, then farms by farm cell.
    pub settlements: Vec<Arc<Settlement>>,
    pub roads: Vec<Arc<Road>>,
    /// The lawn rule's fade and the parts it mows, if the rules have one.
    lawn: Option<(f32, &'static [PartUse])>,
    rules: Option<SettlementRules>,
}

impl SettlementPlan {
    /// The plan of `area` of `surface`'s world under `rules`; empty in the
    /// geological valley, which has no settlements
    /// (`docs/geological-valley.md`), and in the regional landscape until it
    /// has hydrology (#181, `docs/regional-context.md`).
    pub fn of_area(surface: &TerrainSurface, rules: &SettlementRules, area: Bounds) -> Self {
        if matches!(
            surface.source(),
            SurfaceSource::GeologicalValley | SurfaceSource::Regional { .. }
        ) {
            return Self::default();
        }
        let memo = Memo::of(surface, rules);
        let mut settlements = Vec::new();
        let reach = rules.largest_radius() * 1.5 + rules.deepest_plot() * 2.0;
        let [min_x, min_z] = region::cell_of(rules, [area.min[0] - reach, area.min[1] - reach]);
        let [max_x, max_z] = region::cell_of(rules, [area.max[0] + reach, area.max[1] + reach]);
        for z in min_z..=max_z {
            for x in min_x..=max_x {
                // Only sites near enough to reach the area are laid out.
                let Some(site) = memo.site([x, z]) else {
                    continue;
                };
                if !Bounds::around([site.centre]).grow(reach).intersects(&area) {
                    continue;
                }
                if let Some(settlement) = memo.settlement([x, z])
                    && settlement.bounds.intersects(&area)
                {
                    settlements.push(settlement);
                }
            }
        }
        let farm = rules.farm;
        // A farm's plot lies within its search and garden of its spot.
        let reach = farm.search * 2.0 + 20.0;
        let cell_of = |value: f32| (value / farm.cell).floor() as i32;
        for z in cell_of(area.min[1] - reach)..=cell_of(area.max[1] + reach) {
            for x in cell_of(area.min[0] - reach)..=cell_of(area.max[0] + reach) {
                if let Some(farm) = memo.farm([x, z])
                    && farm.bounds.intersects(&area)
                {
                    settlements.push(farm);
                }
            }
        }
        Self {
            settlements,
            roads: region::roads_near(&memo, area),
            lawn: rules.lawn(),
            rules: Some(*rules),
        }
    }

    /// The rules the plan was made by.
    pub fn rules(&self) -> Option<&SettlementRules> {
        self.rules.as_ref()
    }

    /// Every house of the plan.
    pub fn buildings(&self) -> impl Iterator<Item = &BuildingPlacement> {
        self.plots().filter_map(|(_, plot)| plot.house.as_ref())
    }

    /// Every plot of the plan with its settlement.
    pub fn plots(&self) -> impl Iterator<Item = (&Settlement, &Plot)> {
        self.settlements.iter().flat_map(|settlement| {
            settlement
                .plots
                .iter()
                .map(move |plot| (&**settlement, plot))
        })
    }

    /// Every road, street and lane of the plan.
    pub fn ways(&self) -> impl Iterator<Item = &Way> + '_ {
        self.roads.iter().map(|road| &road.way).chain(
            self.settlements
                .iter()
                .flat_map(|settlement| settlement.streets.iter()),
        )
    }

    /// Every path, bed and yard the plan's plots lay on the ground (#268).
    pub fn grounds(&self) -> impl Iterator<Item = &Way> + '_ {
        self.settlements
            .iter()
            .flat_map(|settlement| settlement.grounds.iter())
    }

    /// The ways and the plots' ground: everything drawn as a ribbon (#266,
    /// #268).
    pub fn surfaces(&self) -> impl Iterator<Item = &Way> + '_ {
        self.ways().chain(self.grounds())
    }

    /// The plots' ground whose bounds, `reach` metres larger, hold `point`.
    fn grounds_near(&self, point: [f32; 2], reach: f32) -> impl Iterator<Item = &Way> + '_ {
        self.settlements
            .iter()
            .filter(move |settlement| settlement.bounds.grow(reach).contains(point))
            .flat_map(|settlement| settlement.grounds.iter())
            .filter(move |way| way.bounds.grow(reach).contains(point))
    }

    /// The ways whose bounds, `reach` metres larger, hold `point`.
    fn ways_near(&self, point: [f32; 2], reach: f32) -> impl Iterator<Item = &Way> + '_ {
        self.roads
            .iter()
            .map(|road| &road.way)
            .chain(
                self.settlements
                    .iter()
                    .filter(move |settlement| settlement.bounds.grow(reach).contains(point))
                    .flat_map(|settlement| settlement.streets.iter()),
            )
            .filter(move |way| way.bounds.grow(reach).contains(point))
    }

    /// The ways' surface at `point` and how much of the ground there it
    /// covers, `0` to `1` (#266): whole on it, easing out over its verge
    /// ([`way_verge`]); on a grass track, its ruts only. The plots' paths,
    /// beds and yards are surfaces too (#268). Where ways meet, the one
    /// covering most.
    pub fn surface_at(&self, point: [f32; 2]) -> Option<(WaySurface, f32)> {
        let mut best: Option<(WaySurface, f32)> = None;
        for way in self
            .ways_near(point, WAY_EDGE)
            .chain(self.grounds_near(point, WAY_EDGE))
        {
            let (off, surface) = way.off_surface(point);
            let [bare, grass] = match way.kind {
                // A bed or a yard is dug or trodden to its edge (#268): on the 2 m lattice the
                // walks between beds are bare as well, a dug garden.
                WayKind::Patch => PATCH_VERGE,
                WayKind::Path => PATH_VERGE,
                _ => way_verge(&way.style),
            };
            let share = 1.0 - smoothstep(bare, grass, off);
            if share > best.map_or(0.0, |(_, most)| most) {
                best = Some((surface, share));
            }
        }
        best
    }

    /// The ground's height at `point` where the ways level it (#266): the
    /// land's, `land`, eased to the ways' levelled heights by how much of
    /// the ground each takes there ([`Way::level`]); where ways meet, their
    /// heights averaged by it. `land` where none does.
    pub fn levelled(&self, point: [f32; 2], land: f32) -> f32 {
        let (mut sum, mut weights, mut most) = (0.0f32, 0.0f32, 0.0f32);
        for way in self.ways_near(point, 0.0) {
            if let Some((height, weight)) = way.level(point) {
                sum += height * weight;
                weights += weight;
                most = most.max(weight);
            }
        }
        if weights <= 0.0 {
            return land;
        }
        land + (sum / weights - land) * most
    }

    /// The houses whose centre lies in chunk `coord` of `size`, in plan order:
    /// each house is in exactly one chunk.
    pub fn owned_buildings(&self, coord: ChunkCoord, size: f32) -> Vec<BuildingPlacement> {
        // The chunk owning a coordinate, as the scenery's cells are owned.
        let owner = |value: f32| ChunkCoord::axis_index(value, size);
        self.buildings()
            .filter(|b| owner(b.position[0]) == coord.x && owner(b.position[2]) == coord.z)
            .copied()
            .collect()
    }

    /// The plot at `point`, if any, with its settlement.
    pub fn plot_at(&self, point: [f32; 2]) -> Option<(&Settlement, &Plot)> {
        self.plots().find(|(_, plot)| plot.outside(point) <= 0.0)
    }

    /// How much of `point` lies on a road or street, `0` to `1`: whole on it,
    /// easing out over [`WAY_EDGE`] beyond its edge.
    pub fn way_share(&self, point: [f32; 2]) -> f32 {
        1.0 - smoothstep(0.0, WAY_EDGE, self.way_outside(point, WAY_EDGE))
    }

    /// How much of the ground at `point` people keep bare, `0` to `1`: the
    /// ways' surfaces ([`Self::surface_at`]; a grass track's ruts, not the
    /// grass between them) and the houses' clearings.
    pub fn bare_at(&self, point: [f32; 2]) -> f32 {
        self.house_bare(point)
            .max(self.surface_at(point).map_or(0.0, |(_, share)| share))
    }

    /// How much of the ground at `point` the houses keep bare, `0` to `1`
    /// (#263): the ground under each house, easing into its garden within
    /// [`HOUSE_SKIRT`] of its walls. The rest of a house's clearing is its
    /// garden: the scenery keeps off it, the grass not. The door's path is
    /// a ribbon of its own since #268 ([`Self::grounds`]).
    pub fn house_bare(&self, point: [f32; 2]) -> f32 {
        let mut most = 0.0f32;
        for (_, plot) in self.plots() {
            let Some(house) = plot.house else {
                continue;
            };
            // Far from the plot by its circumscribed circle first: cheaper than
            // the turn into its frame.
            let [hx, hz] = plot.rect.half;
            let reach = hx.hypot(hz) + 3.0;
            let [px, pz] = plot.rect.centre;
            if (point[0] - px).powi(2) + (point[1] - pz).powi(2) > reach * reach
                || plot.rect.outside(point) > 3.0
            {
                continue;
            }
            let [cx, cz, hx, hz, yaw] = house.clearing(-crate::ATTACHED_REACH);
            let walls = Rect {
                centre: [cx, cz],
                half: [hx, hz],
                yaw,
            };
            // How far inside the walls the point lies; negative outside.
            let [lx, lz] = walls.local(point);
            let inside = (hx - lx.abs()).min(hz - lz.abs());
            most = most.max(smoothstep(HOUSE_SKIRT[1], HOUSE_SKIRT[0], inside));
            if most >= 1.0 {
                break;
            }
        }
        most
    }

    /// Whether scenery at `point` keeps clear of the plan: within
    /// `house_margin` of a house's clearing, or within `ground_margin` of a
    /// plot, the green, a road or a street.
    pub fn clears(&self, point: [f32; 2], house_margin: f32, ground_margin: f32) -> bool {
        let [x, z] = point;
        self.buildings().any(|b| b.clears(x, z, house_margin))
            || self
                .plots()
                .any(|(_, plot)| plot.outside(point) <= ground_margin)
            || self.way_outside(point, ground_margin.max(0.0)) <= ground_margin
    }

    /// How far outside every road and street `point` lies, metres, as far as
    /// `reach`: beyond it, the ways whose bounds are farther are skipped and
    /// the answer is only known to exceed `reach`.
    fn way_outside(&self, point: [f32; 2], reach: f32) -> f32 {
        self.ways_near(point, reach)
            .map(|way| way.outside(point))
            .fold(f32::INFINITY, f32::min)
    }

    /// Whether `point` lies within a hamlet's or village's outline, `margin`
    /// beyond.
    pub fn within_settlement(&self, point: [f32; 2], margin: f32) -> bool {
        self.settlements.iter().any(|settlement| {
            settlement.site.kind != SettlementKind::Farm && settlement.within(point, margin)
        })
    }

    /// The tended areas the lawn rule lays (#255): every plot of its uses,
    /// tended in full and fading out beyond; the green round.
    pub fn tended_areas(&self) -> Vec<TendedArea> {
        if self.lawn.is_none() {
            return Vec::new();
        }
        self.plots()
            .flat_map(|(_, plot)| plot.tended_parts(self.lawn))
            .collect()
    }

    /// Where people grow flowers (#268): every part the flowers rule names,
    /// in full on it and fading over [`FLOWER_FADE`] beyond, as tended
    /// ground's areas are laid ([`crate::tended_layer`]).
    pub fn flower_areas(&self) -> Vec<TendedArea> {
        self.plots()
            .flat_map(|(_, plot)| plot.parts.iter())
            .filter(|part| part.blooms)
            .map(|part| TendedArea {
                area: part.rect.as_clearing(),
                full: 0.0,
                fade: FLOWER_FADE,
                lobes: [0.0; 4],
            })
            .collect()
    }
}

/// Over how many metres beyond a front garden its flowers thin out (#268).
pub const FLOWER_FADE: f32 = 0.8;

impl Plot {
    /// How far outside the plot `point` lies, metres; 0 inside. The green
    /// is its outline.
    pub fn outside(&self, point: [f32; 2]) -> f32 {
        if let Some(green) = self.green {
            return green.outside(point);
        }
        self.rect.outside(point)
    }

    /// The parts of the plot the lawn rule (`lawn`: its fade and parts) mows
    /// (#268), as tended ground: each part's rectangle, the green round.
    pub fn tended_parts(
        &self,
        lawn: Option<(f32, &'static [PartUse])>,
    ) -> impl Iterator<Item = TendedArea> + '_ {
        let fade = lawn.map_or(0.0, |(fade, _)| fade);
        self.parts
            .iter()
            .filter(move |part| lawn.is_some_and(|(_, parts)| parts.contains(&part.use_)))
            .map(move |part| match self.green {
                Some(_) => self.tended(fade),
                None => TendedArea {
                    area: part.rect.as_clearing(),
                    full: 0.0,
                    fade,
                    lobes: [0.0; 4],
                },
            })
    }

    /// The plot as tended ground, fading out over `fade` metres beyond it.
    pub fn tended(&self, fade: f32) -> TendedArea {
        if let Some(green) = self.green {
            let [x, z] = green.centre;
            return TendedArea {
                area: [x, z, 0.0, 0.0, 0.0],
                full: green.radius,
                fade,
                lobes: green.lobes,
            };
        }
        TendedArea {
            area: self.rect.as_clearing(),
            full: 0.0,
            fade,
            lobes: [0.0; 4],
        }
    }
}

/// The plan of chunk `coord` of `size` and [`PLAN_MARGIN`] round it, under
/// the world's rules ([`SettlementRules::MEDIEVAL`]).
pub fn chunk_plan(surface: &TerrainSurface, coord: ChunkCoord, size: f32) -> SettlementPlan {
    chunk_plan_under(surface, &SettlementRules::MEDIEVAL, coord, size)
}

/// [`chunk_plan`] under `rules`.
pub(crate) fn chunk_plan_under(
    surface: &TerrainSurface,
    rules: &SettlementRules,
    coord: ChunkCoord,
    size: f32,
) -> SettlementPlan {
    let [x, z] = chunk_origin(coord, size);
    let area = Bounds {
        min: [x, z],
        max: [x + size, z + size],
    }
    .grow(PLAN_MARGIN);
    SettlementPlan::of_area(surface, rules, area)
}

#[cfg(test)]
mod tests;
