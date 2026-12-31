//! What grows and lies on a chunk: the jittered lattice of trees and shrubs, the species the
//! ground's ecology gives a tree, and the scenery stage that adds the settlements' garden trees
//! and hedges and the rocks.

use serde::Serialize;

use crate::{
    AreaId, Biome, ChunkConfig, ChunkCoord, RockForm, SettlementPlan, SurfaceSample,
    TerrainSurface,
    chunk::chunk_origin,
    chunk_plan, far,
    noise::{cell_units, smoothstep},
    rocks, settlements,
    surface::WaterMemo,
};

const TREE_SPACING: f32 = 9.0;

/// How far over a border the trees of two areas mix, at most (m).
const AREA_FRAY: f32 = 80.0;

/// How far beyond a building's footprint, chimney and steps trees, shrubs
/// and rocks keep clear of it (#146): a crown's reach, a bush's, a stone's.
pub(crate) const TREE_CLEARANCE: f32 = 3.0;

pub(crate) const SHRUB_CLEARANCE: f32 = 1.5;

/// How far beyond a plot, the green, a road or a street the lattice's trees
/// and shrubs keep (#259): a crown's reach over the edge, a bush's.
const TREE_GROUND: f32 = 1.5;

const SHRUB_GROUND: f32 = 0.3;

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorldInstance {
    pub position: [f32; 3],
    pub rotation: f32,
    pub scale: f32,
    /// What grows there, for a tree (#155); `None` for shrubs and rocks.
    /// Presentation only: the viewers pick the kit's model by it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub species: Option<TreeSpecies>,
    /// What lies there, for a rock (`docs/rocks.md`): its kind, its piece and
    /// the up direction it is turned to; `None` for trees and shrubs.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rock: Option<RockForm>,
}

/// The tree species of the ordinary world (#155), from the ground's ecology
/// at the tree ([`tree_species`]). Presentation only: placement, scale and
/// collision do not depend on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum TreeSpecies {
    Oak,
    Beech,
    Alder,
    Birch,
    ScotsPine,
    Spruce,
}

impl TreeSpecies {
    pub const ALL: [Self; 6] = [
        Self::Oak,
        Self::Beech,
        Self::Alder,
        Self::Birch,
        Self::ScotsPine,
        Self::Spruce,
    ];

    /// Its name, as it crosses to the browser.
    pub fn name(self) -> &'static str {
        match self {
            Self::Oak => "oak",
            Self::Beech => "beech",
            Self::Alder => "alder",
            Self::Birch => "birch",
            Self::ScotsPine => "scots-pine",
            Self::Spruce => "spruce",
        }
    }

    pub fn is_conifer(self) -> bool {
        matches!(self, Self::ScotsPine | Self::Spruce)
    }
}

/// The scenery stage of [`generate_chunk`]: its `trees`, `shrubs` and `rocks`.
/// Placement does not depend on `config.resolution`. Public so consumers and
/// benchmarks can measure or stage it (#38).
///
/// Trees and shrubs grow one per jittered cell across the full chunk, and more bushes along
/// the forests' edges, the fields' hedgerows and round the houses
/// (`hedges`); rocks lie where their
/// geology puts them, in world space and clear of the trunks
/// ([`generate_rocks`], `docs/rocks.md`).
pub fn generate_instances(
    coord: ChunkCoord,
    config: ChunkConfig,
    surface: &TerrainSurface,
) -> (Vec<WorldInstance>, Vec<WorldInstance>, Vec<WorldInstance>) {
    scenery(coord, &mut PlantLattice::new(surface, config))
}

pub(crate) fn scenery(
    coord: ChunkCoord,
    lattice: &mut PlantLattice<'_>,
) -> (Vec<WorldInstance>, Vec<WorldInstance>, Vec<WorldInstance>) {
    let (surface, config) = (lattice.surface, lattice.config);
    let mut trees = Vec::new();
    let mut shrubs = Vec::new();
    let mut water_memo = WaterMemo::default();
    // The settlements keep their ground clear (#146, #259): no tree, shrub or
    // rock stands in a house's walls, chimney or steps, on a plot, the green,
    // a road or a street.
    let plan = lattice.plan(coord);
    let cells = PlantLattice::cells(config);
    for row in 0..cells {
        for column in 0..cells {
            let plant = lattice_plant(
                coord,
                config,
                surface,
                Some(&plan),
                [column, row],
                &mut water_memo,
            );
            lattice.cells.insert((coord, [column, row]), plant);
            match plant {
                Some(LatticePlant::Tree(tree)) => trees.push(tree),
                Some(LatticePlant::Shrub(shrub)) => shrubs.push(shrub),
                None => {}
            }
        }
    }
    // The plots' broadleaf garden trees (#268), owned by the chunk holding
    // their trunks.
    let [origin_x, origin_z] = chunk_origin(coord, config.size);
    trees.extend(settlements::garden_trees(
        &plan,
        surface,
        origin_x..origin_x + config.size,
        origin_z..origin_z + config.size,
    ));
    let rocks = rocks::rocks_of(coord, lattice, &mut water_memo);
    // Then the hedges the settlement rules place: along the gardens' edges,
    // the fields' borders and the forests' edges, after the lattice's shrubs.
    shrubs.extend(settlements::hedge_shrubs(
        coord,
        &plan,
        &rocks,
        lattice,
        &mut water_memo,
    ));
    (trees, shrubs, rocks)
}

/// Maximum radius of ground litter around a tree, shared with the planting layer.
pub const CROWN_REACH: f32 = 5.5;

// Query just the neighbouring cells that can cover our edge. Same ownership,
// house clearance, water and ecology as the owner, independent of load order.
pub(crate) fn adjacent_trees(
    coord: ChunkCoord,
    lattice: &mut PlantLattice<'_>,
) -> Vec<WorldInstance> {
    let config = lattice.config;
    let [ox, oz] = chunk_origin(coord, config.size);
    let n = PlantLattice::cells(config);
    if n == 0 {
        return vec![];
    }
    let ring = (CROWN_REACH / PlantLattice::pitch(config)).ceil() as i32;
    let mut memo = WaterMemo::default();
    let mut trees = Vec::new();
    for row in -ring..n + ring {
        for col in -ring..n + ring {
            if (0..n).contains(&row) && (0..n).contains(&col) {
                continue;
            }
            let owner = ChunkCoord::new(coord.x + col.div_euclid(n), coord.z + row.div_euclid(n));
            let cell = [col.rem_euclid(n), row.rem_euclid(n)];
            // Most surrounding cells cast no litter here. Defer the owner's
            // building search until a tree actually reaches this chunk.
            let plant = lattice
                .cells
                .get(&(owner, cell))
                .copied()
                .unwrap_or_else(|| {
                    lattice_plant(owner, config, lattice.surface, None, cell, &mut memo)
                });
            if let Some(LatticePlant::Tree(tree)) = plant {
                let [x, _, z] = tree.position;
                if (x - x.clamp(ox, ox + config.size)).abs() <= CROWN_REACH
                    && (z - z.clamp(oz, oz + config.size)).abs() <= CROWN_REACH
                    && !lattice
                        .plan(owner)
                        .clears([x, z], TREE_CLEARANCE, TREE_GROUND)
                {
                    trees.push(tree);
                }
            }
        }
    }
    // The neighbours' garden trees (#268): the chunk's plan reaches
    // `PLAN_MARGIN` beyond it, farther than any crown.
    let plan = lattice.plan(coord);
    let (near_x, near_z) = (
        ox - CROWN_REACH..ox + config.size + CROWN_REACH,
        oz - CROWN_REACH..oz + config.size + CROWN_REACH,
    );
    trees.extend(
        settlements::garden_trees(&plan, lattice.surface, near_x, near_z)
            .into_iter()
            .filter(|tree| {
                let [x, _, z] = tree.position;
                !((ox..ox + config.size).contains(&x) && (oz..oz + config.size).contains(&z))
            }),
    );
    trees
}

/// What one cell of the scenery lattice grows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum LatticePlant {
    Tree(WorldInstance),
    Shrub(WorldInstance),
}

/// The tree or shrub of lattice cell `[column, row]` of chunk `coord`, or
/// none: a pure function of the world, the chunk and the cell, so the rocks
/// can ask about the cells of any chunk ([`PlantLattice`]).
pub(crate) fn lattice_plant(
    coord: ChunkCoord,
    config: ChunkConfig,
    surface: &TerrainSurface,
    plan: Option<&SettlementPlan>,
    [column, row]: [i32; 2],
    water_memo: &mut WaterMemo,
) -> Option<LatticePlant> {
    let [origin_x, origin_z] = chunk_origin(coord, config.size);
    let pitch = PlantLattice::pitch(config);
    let cells = PlantLattice::cells(config);
    let world_cell_x = coord.x * cells + column;
    let world_cell_z = coord.z * cells + row;
    let base_x = origin_x + (column as f32 + 0.5) * pitch;
    let base_z = origin_z + (row as f32 + 0.5) * pitch;
    // The area owning the cell centre chooses the instance (ecology)
    // and its cosmetic rotation and scale (scatter).
    let [_, _, seed, scatter, _, _] = surface.field.local(base_x, base_z);
    // One cell hash per stream: its lanes are independent values.
    let [jitter_x, jitter_z, choice, kind] =
        cell_units(world_cell_x, world_cell_z, seed, 0x51ed_270b);
    let [turn, size, pick, stray] = cell_units(world_cell_x, world_cell_z, scatter, 0x243f_6a88);
    let jitter_x = (jitter_x - 0.5) * pitch * 0.78;
    let jitter_z = (jitter_z - 0.5) * pitch * 0.78;
    let x = base_x + jitter_x;
    let z = base_z + jitter_z;
    let clear = |house: f32, ground: f32| plan.is_some_and(|p| p.clears([x, z], house, ground));
    // Instances are rooted on the final, carved surface.
    let sample = surface.sample_with(x, z, water_memo);
    let y = sample.height;
    let slope = surface.gradient_with(x, z, water_memo).slope;
    let biome = sample.biome;
    let water = sample.water;
    let shore = surface.shore_with(x, z, water_memo);
    let above = shore.bank_height(y);
    let near_water = water.is_wet() || above.abs() < 1.2;
    // Use the far canopy field at the real planting point. Saplings and
    // understory cluster at grove margins and along the dry bank.
    let stand = far::stand_density(x, z, seed);
    let bank = !water.is_wet() && above.is_finite() && above > 0.;
    let threshold = (tree_threshold(biome) - 0.65 * stand).clamp(0.05, 0.98);
    let riverside = bank && above > 0.42 && slope < 0.42 && kind < 0.35;
    if (riverside || !near_water) && slope < 0.95 && choice > threshold {
        if clear(TREE_CLEARANCE, TREE_GROUND) || shore.outside < 1.5 {
            return None;
        }
        let species = if riverside {
            TreeSpecies::Alder
        } else {
            tree_species(&sample, slope, above, kind, pick)
        };
        // Its area says which of them grow here (`crate::areas`). Two areas' woods mix along
        // their border: a tree looks its area up a little way off.
        let (east, south) = (stray * std::f32::consts::TAU).sin_cos();
        let area = AreaId::at(x + AREA_FRAY * turn * east, z + AREA_FRAY * turn * south);
        return Some(LatticePlant::Tree(WorldInstance {
            position: [x, y, z],
            rotation: turn * std::f32::consts::TAU,
            scale: 0.58 + size * if biome == Biome::Forest { 1.2 } else { 0.72 },
            species: Some(water_memo.area_kind(surface, area).tree(species, y, stray)),
            rock: None,
        }));
    }
    if (bank || !near_water)
        && slope < 1.25
        && choice > if bank { 0.08 } else { 0.34 - stand * 0.32 }
    {
        if clear(SHRUB_CLEARANCE, SHRUB_GROUND) {
            return None;
        }
        return Some(LatticePlant::Shrub(WorldInstance {
            position: [x, y, z],
            rotation: turn * std::f32::consts::TAU,
            scale: 0.24 + size * if bank { 0.68 } else { 0.48 },
            species: None,
            rock: None,
        }));
    }
    None
}

/// The scenery lattice of every chunk, asked cell by cell and remembered:
/// which trees stand near a point, whichever chunk owns them, so a rock near
/// a chunk border keeps clear of the neighbour's trunks as well as its own.
pub(crate) struct PlantLattice<'a> {
    pub(crate) surface: &'a TerrainSurface,
    pub(crate) config: ChunkConfig,
    plans: std::collections::HashMap<ChunkCoord, std::sync::Arc<SettlementPlan>>,
    cells: std::collections::HashMap<(ChunkCoord, [i32; 2]), Option<LatticePlant>>,
}

impl<'a> PlantLattice<'a> {
    pub(crate) fn new(surface: &'a TerrainSurface, config: ChunkConfig) -> Self {
        Self {
            surface,
            config,
            plans: Default::default(),
            cells: Default::default(),
        }
    }

    pub(crate) fn cells(config: ChunkConfig) -> i32 {
        (config.size / TREE_SPACING).round() as i32
    }

    fn pitch(config: ChunkConfig) -> f32 {
        config.size / Self::cells(config).max(1) as f32
    }

    /// The chunk owning world coordinate `value` along one axis.
    pub(crate) fn chunk_of(&self, value: f32) -> i32 {
        ChunkCoord::axis_index(value, self.config.size)
    }

    /// Keeps the `plan` its caller already made for chunk `coord`.
    pub(crate) fn remember_plan(&mut self, coord: ChunkCoord, plan: SettlementPlan) {
        self.plans.insert(coord, std::sync::Arc::new(plan));
    }

    /// The settlement plan of chunk `coord` and its margin (#259), remembered:
    /// everything its cells keep clear of.
    pub(crate) fn plan(&mut self, coord: ChunkCoord) -> std::sync::Arc<SettlementPlan> {
        let (surface, config) = (self.surface, self.config);
        self.plans
            .entry(coord)
            .or_insert_with(|| std::sync::Arc::new(chunk_plan(surface, coord, config.size)))
            .clone()
    }

    /// Whether any tree of any chunk stands within `radius` of `(x, z)`, or
    /// any shrub within `shrubs`.
    pub(crate) fn plant_within(
        &mut self,
        x: f32,
        z: f32,
        radius: f32,
        shrubs: f32,
        memo: &mut WaterMemo,
    ) -> bool {
        let config = self.config;
        let cells = Self::cells(config);
        let pitch = Self::pitch(config);
        // A cell's plant stands up to 0.39 of a cell from its centre.
        let reach = radius.max(shrubs) + pitch * 0.4;
        for cz in self.chunk_of(z - reach)..=self.chunk_of(z + reach) {
            for cx in self.chunk_of(x - reach)..=self.chunk_of(x + reach) {
                let coord = ChunkCoord::new(cx, cz);
                let [origin_x, origin_z] = chunk_origin(coord, config.size);
                let range = |centre: f32, origin: f32| {
                    let first = ((centre - reach - origin) / pitch - 0.5).ceil();
                    let last = ((centre + reach - origin) / pitch - 0.5).floor();
                    (first.max(0.0) as i32)..=(last.min((cells - 1) as f32) as i32)
                };
                for row in range(z, origin_z) {
                    for column in range(x, origin_x) {
                        let key = (coord, [column, row]);
                        let plant = match self.cells.get(&key) {
                            Some(plant) => *plant,
                            None => {
                                let plan = self.plan(coord);
                                let plant = lattice_plant(
                                    coord,
                                    config,
                                    self.surface,
                                    Some(&plan),
                                    [column, row],
                                    memo,
                                );
                                self.cells.insert(key, plant);
                                plant
                            }
                        };
                        let (position, within) = match plant {
                            Some(LatticePlant::Tree(tree)) => (tree.position, radius),
                            Some(LatticePlant::Shrub(shrub)) => (shrub.position, shrubs),
                            None => continue,
                        };
                        let [px, _, pz] = position;
                        if (px - x).powi(2) + (pz - z).powi(2) <= within * within {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }
}

/// What grows at a tree (#155) from the ground's ecology: conifers on thin
/// soil (steep or rugged ground), in the cold, the mountains and the
/// drylands; broadleaves on deeper soil. Scots pines take the dry and the
/// thinnest ground, spruces the cold and damp; alders the low banks a few
/// metres above the water, birches the poorer and colder ground, beeches the
/// forests' deep soil and oaks the open country. `kind` and `pick` are
/// uniform in `0..1` (the cell's ecology and scatter lanes), so species mix
/// at the edges of their grounds instead of following one contour.
pub fn tree_species(
    sample: &SurfaceSample,
    slope: f32,
    above_water: f32,
    kind: f32,
    pick: f32,
) -> TreeSpecies {
    let climate = sample.climate;
    // Soil thins on steep and rugged ground.
    let thin = smoothstep(0.25, 0.7, slope).max(smoothstep(0.1, 0.6, climate.ruggedness));
    let cold = smoothstep(-0.1, -0.45, climate.temperature);
    let dry = smoothstep(-0.05, -0.35, climate.moisture);
    let conifers = match sample.biome {
        Biome::Alpine => 0.75,
        Biome::Tundra => 0.6,
        Biome::Drylands => 0.45,
        Biome::Forest => 0.25,
        Biome::Plains => 0.1,
    } + 0.4 * thin
        + 0.3 * cold;
    if kind < conifers.min(0.95) {
        return if pick < 0.3 + 0.6 * dry.max(thin) - 0.3 * cold {
            TreeSpecies::ScotsPine
        } else {
            TreeSpecies::Spruce
        };
    }
    // Damp ground: the wettest, or low banks just above or below the nearest
    // water's level.
    let wet = smoothstep(0.4, 0.65, climate.moisture)
        .max(smoothstep(3.0, 1.2, above_water.abs()) * smoothstep(0.0, 0.3, climate.moisture));
    if pick < 0.6 * wet {
        TreeSpecies::Alder
    } else if pick > 0.85 - 0.45 * thin.max(cold) {
        TreeSpecies::Birch
    } else if sample.biome == Biome::Forest && pick < 0.6 * wet + 0.55 {
        TreeSpecies::Beech
    } else {
        TreeSpecies::Oak
    }
}

/// A tree cell grows a tree when its choice exceeds this (and the ground is
/// dry and not too steep): the share of cells with a tree is one minus it.
/// The far terrain's forest impression reads the same share (#152).
pub(crate) fn tree_threshold(biome: Biome) -> f32 {
    match biome {
        Biome::Forest => 0.18,
        Biome::Plains => 0.58,
        Biome::Tundra => 0.72,
        Biome::Drylands => 0.84,
        Biome::Alpine => 0.9,
    }
}
