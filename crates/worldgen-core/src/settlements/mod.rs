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
mod region;
mod rules;

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::{Arc, Mutex, MutexGuard};

use serde::Serialize;

pub use geometry::{Bounds, Rect};
pub use layout::{Block, Green, Plot, Settlement, Way, WayKind};
pub(crate) use placements::hedge_shrubs;
pub use region::{Road, suitability};
pub use rules::{
    Context, Edge, Era, FarmRules, GreenRules, KindRules, LaneRules, PathRules, Placement,
    PlacementRule, PlotSize, PlotUse, RegionRules, RoadRules, SettlementKind, SettlementRules,
    SuitabilityRules,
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

/// Over how many metres beyond a road's or street's edge its bare ground
/// eases into the meadow.
pub const WAY_EDGE: f32 = 1.2;

/// Where under a house its bare ground eases into the lawn (#263): metres
/// inside its walls, bare from the first, lawn from the second. Inside, so
/// the ground lattice (2 m apart near the eye) blends it out by the walls
/// and the lawn meets the house; no apron of bare ground shows round it.
pub const HOUSE_SKIRT: [f32; 2] = [1.2, 0.4];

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
    /// The lawn rule's fade and plot uses, if the rules have one.
    lawn: Option<(f32, &'static [PlotUse])>,
    rules: Option<SettlementRules>,
}

impl SettlementPlan {
    /// The plan of `area` of `surface`'s world under `rules`; empty in the
    /// geological valley, which has no settlements
    /// (`docs/geological-valley.md`).
    pub fn of_area(surface: &TerrainSurface, rules: &SettlementRules, area: Bounds) -> Self {
        if surface.source() == SurfaceSource::GeologicalValley {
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

    /// Every road and street of the plan.
    pub fn ways(&self) -> impl Iterator<Item = Way> + '_ {
        self.roads.iter().map(|road| road.way()).chain(
            self.settlements
                .iter()
                .flat_map(|settlement| settlement.streets.iter().cloned()),
        )
    }

    /// The houses whose centre lies in chunk `coord` of `size`, in plan order:
    /// each house is in exactly one chunk.
    pub fn owned_buildings(&self, coord: ChunkCoord, size: f32) -> Vec<BuildingPlacement> {
        // The chunk owning a coordinate, as the scenery's cells are owned.
        let owner = |value: f32| ((value + size * 0.5) / size).floor() as i32;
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
    /// roads and streets ([`Self::way_share`]) and the houses' clearings.
    pub fn bare_at(&self, point: [f32; 2]) -> f32 {
        self.house_bare(point).max(self.way_share(point))
    }

    /// How much of the ground at `point` the houses keep bare, `0` to `1`
    /// (#263): the ground under each house, easing into its garden's lawn
    /// within [`HOUSE_SKIRT`] of its walls, and the trodden path the house
    /// rule lays from its door steps to the street or the gate. The rest of
    /// a house's clearing is lawn: the scenery keeps off it, the grass not.
    pub fn house_bare(&self, point: [f32; 2]) -> f32 {
        let path = self.rules.and_then(|rules| rules.house()).map(|h| h.1);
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
            if let Some(path) = path.filter(|&path| path > 0.0) {
                let [door_x, door_z] = house.plan.door();
                let [dx, _, dz] = house.to_world([door_x, 0.0, door_z]);
                let [lx, _] = plot.rect.local([dx, dz]);
                // Out through the front, a little onto the street or past
                // the gate.
                let out = plot.rect.world([lx, plot.rect.half[1] + 1.5]);
                let off = geometry::segment_distance(point, [dx, dz], out);
                most = most.max(1.0 - smoothstep(path * 0.5 - 0.2, path * 0.5 + 0.6, off));
            }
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
        self.roads
            .iter()
            .filter(|road| road.bounds.grow(reach).contains(point))
            .map(|road| geometry::polyline_distance(point, &road.points) - road.width * 0.5)
            .chain(self.settlements.iter().flat_map(|settlement| {
                settlement
                    .streets
                    .iter()
                    .filter(move |street| {
                        settlement.bounds.grow(reach).contains(point)
                            && street.bounds.grow(reach).contains(point)
                    })
                    .map(move |street| street.outside(point))
            }))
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
        let Some((fade, uses)) = self.lawn else {
            return Vec::new();
        };
        self.plots()
            .filter(|(_, plot)| uses.contains(&plot.use_))
            .map(|(_, plot)| plot.tended(fade))
            .collect()
    }
}

impl Plot {
    /// How far outside the plot `point` lies, metres; 0 inside. The green
    /// is its outline.
    pub fn outside(&self, point: [f32; 2]) -> f32 {
        if let Some(green) = self.green {
            return green.outside(point);
        }
        self.rect.outside(point)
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
    let [x, z] = chunk_origin(coord, size);
    let area = Bounds {
        min: [x, z],
        max: [x + size, z + size],
    }
    .grow(PLAN_MARGIN);
    SettlementPlan::of_area(surface, &SettlementRules::MEDIEVAL, area)
}

#[cfg(test)]
mod tests;
