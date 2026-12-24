//! The map tile of a chunk (#195): a small top-down picture of the ground the
//! page's minimap and `M` map show, drawn from the same surface, scenery
//! lattice and building the chunk's snapshot comes from.
//!
//! A tile is a pure function of the world, the chunk address, the chunk size
//! and the pixel count; it does not depend on a chunk's level of detail, so
//! the map agrees with every level the world streams. Pixel `(column, row)`
//! is the ground at the centre of its square: rows run north to south (+z),
//! columns west to east (+x).

use serde::Serialize;

use crate::{
    Biome, ChunkConfig, ChunkCoord, RoofVariant, SettlementPlan, SettlementRules, TerrainSurface,
    WorldConfig, WorldInstance,
    chunk::{chunk_origin, vertex_world_coordinate},
    ground::{bare_ground_color, mix, shore_color},
    scenery::{LatticePlant, PlantLattice, lattice_plant},
    settlements::{Boundary, Bounds, PartUse, Piece, PlotUse, WaySurface, chunk_plan_under},
    surface::WaterMemo,
};

/// Pixels along each side of the page's map tiles: 2 m a pixel on its 64 m
/// chunks (`worldgen_runtime::CHUNK_SIZE`).
pub const MAP_TILE_PIXELS: u32 = 32;

/// The light the map's hillshade falls from: the north-west, high.
const SUN: [f32; 3] = [-0.48, 0.73, -0.48];

const SHALLOW_WATER: [f32; 3] = [0.33, 0.60, 0.70];
const DEEP_WATER: [f32; 3] = [0.09, 0.25, 0.45];
const BROADLEAF_CROWN: [f32; 3] = [0.10, 0.27, 0.10];
const CONIFER_CROWN: [f32; 3] = [0.05, 0.19, 0.12];
const SHINGLE_ROOF: [f32; 3] = [0.62, 0.32, 0.22];
const SLATE_ROOF: [f32; 3] = [0.30, 0.33, 0.40];
/// The settlements' plan (#259): the ways by surface (#266), and the plots
/// by use.
const ROAD: [f32; 3] = [0.71, 0.63, 0.47];
/// The grass between and beside a grass track's ruts (#266).
const TRACK_GRASS: [f32; 3] = [0.56, 0.62, 0.36];
/// A fruit tree's crown (#268): lighter than the woods'.
const FRUIT_CROWN: [f32; 3] = [0.30, 0.48, 0.16];
/// A garden kit piece (#268).
const PIECE: [f32; 3] = [0.45, 0.33, 0.22];

/// A plot's part on the map by its use (#268).
pub fn part_color(part: PartUse) -> [f32; 3] {
    match part {
        PartUse::FrontGarden => [0.70, 0.66, 0.42],
        PartUse::KitchenGarden => [0.55, 0.68, 0.36],
        PartUse::Orchard => [0.48, 0.70, 0.40],
        PartUse::Yard => [0.70, 0.60, 0.44],
        PartUse::Pasture => [0.62, 0.70, 0.36],
        PartUse::Green => [0.36, 0.80, 0.36],
    }
}

/// A boundary's colour on the map (#268).
pub fn boundary_color(boundary: Boundary) -> [f32; 3] {
    match boundary {
        Boundary::Hedge => [0.12, 0.34, 0.12],
        Boundary::Wattle => [0.50, 0.36, 0.20],
        Boundary::PostAndRail => [0.42, 0.28, 0.16],
        Boundary::Picket => [0.92, 0.90, 0.84],
        Boundary::DryStoneWall => [0.60, 0.58, 0.55],
    }
}

/// A way's colour on the map by its surface (#266).
pub fn way_color(surface: WaySurface) -> [f32; 3] {
    match surface {
        WaySurface::Gravel => [0.78, 0.74, 0.64],
        WaySurface::Earth => [0.64, 0.50, 0.33],
        WaySurface::Mud => [0.46, 0.37, 0.27],
        WaySurface::Cobble => [0.58, 0.58, 0.60],
    }
}
/// How dark a plot's edge is drawn, within a pixel of it.
const PLOT_EDGE: f32 = 0.72;

/// The map's ground colour of a biome where its ground is not bare: the
/// grass the world grows over it, as it reads from above, where the mesh's
/// vertex colour is the soil under the grass (the drylands' grass is dry,
/// not sand).
fn map_biome_color(biome: Biome) -> [f32; 3] {
    match biome {
        Biome::Plains => [0.38, 0.56, 0.26],
        Biome::Forest => [0.24, 0.44, 0.21],
        Biome::Drylands => [0.55, 0.54, 0.30],
        Biome::Alpine => [0.44, 0.47, 0.41],
        Biome::Tundra => [0.50, 0.57, 0.50],
    }
}

/// A tree crown's radius on the map per unit of the tree's scale, metres.
const CROWN_PER_SCALE: f32 = 1.4;

/// What the map shows at one pixel, besides its colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[repr(u8)]
pub enum MapCover {
    Ground = 0,
    Water = 1,
    Forest = 2,
    Building = 3,
    /// A road or street (#259).
    Road = 4,
    /// A settlement's plot (#259): a house plot, garden or green.
    Plot = 5,
}

/// One chunk's map tile: `pixels × pixels` RGBA bytes, row-major from the
/// north-west corner, and what each pixel shows.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MapTile {
    pub coord: ChunkCoord,
    pub pixels: u32,
    pub rgba: Vec<u8>,
    pub cover: Vec<MapCover>,
}

impl MapTile {
    /// The world position (x, z) of pixel `(column, row)`'s centre in a tile
    /// of `pixels` for chunk `coord` of `size`: vertex `2 × index + 1` of the
    /// chunk's lattice at resolution `2 × pixels`, bit for bit.
    pub fn pixel_centre(
        coord: ChunkCoord,
        size: f32,
        pixels: u32,
        [column, row]: [u32; 2],
    ) -> [f32; 2] {
        let resolution = pixels * 2;
        let step = size / resolution as f32;
        [
            vertex_world_coordinate(coord.x, column * 2 + 1, resolution, step, size),
            vertex_world_coordinate(coord.z, row * 2 + 1, resolution, step, size),
        ]
    }

    pub fn cover_at(&self, [column, row]: [u32; 2]) -> MapCover {
        self.cover[(row * self.pixels + column) as usize]
    }
}

/// The pixels of a picture of an area: the map tiles of every chunk the area
/// touches, side by side, so it covers whole chunks and at least the area.
/// Pixel `(0, 0)` is the north-west corner.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MapGrid {
    first: ChunkCoord,
    /// Chunks along x and along z.
    chunks: [u32; 2],
    size: f32,
    pixels: u32,
}

impl MapGrid {
    /// The grid over `area` on chunks of `size` metres, `pixels` along each
    /// side of a chunk's tile (at least one).
    pub fn over(area: Bounds, size: f32, pixels: u32) -> Self {
        let index = |[x, z]: [f32; 2]| [x, z].map(|value| ChunkCoord::axis_index(value, size));
        let ([x0, z0], [x1, z1]) = (index(area.min), index(area.max));
        Self {
            first: ChunkCoord::new(x0, z0),
            chunks: [x0.abs_diff(x1) + 1, z0.abs_diff(z1) + 1],
            size,
            pixels: pixels.max(1),
        }
    }

    pub fn width(&self) -> u32 {
        self.chunks[0] * self.pixels
    }

    pub fn height(&self) -> u32 {
        self.chunks[1] * self.pixels
    }

    /// The side of a pixel, metres.
    pub fn metres_per_pixel(&self) -> f32 {
        self.size / self.pixels as f32
    }

    /// The ground it covers.
    pub fn bounds(&self) -> Bounds {
        let [columns, rows] = self.chunks.map(|count| count as i32);
        let end = ChunkCoord::new(self.first.x + columns, self.first.z + rows);
        Bounds {
            min: chunk_origin(self.first, self.size),
            max: chunk_origin(end, self.size),
        }
    }

    /// The world position (x, z) of pixel `(column, row)`'s centre.
    pub fn pixel_centre(&self, [column, row]: [u32; 2]) -> [f32; 2] {
        let coord = self.chunk([column / self.pixels, row / self.pixels]);
        let within = [column % self.pixels, row % self.pixels];
        MapTile::pixel_centre(coord, self.size, self.pixels, within)
    }

    /// Every pixel's centre, row-major from the north-west corner.
    pub fn pixel_centres(&self) -> impl Iterator<Item = [f32; 2]> + '_ {
        (0..self.height()).flat_map(move |row| {
            (0..self.width()).map(move |column| self.pixel_centre([column, row]))
        })
    }

    fn chunk(&self, [column, row]: [u32; 2]) -> ChunkCoord {
        ChunkCoord::new(self.first.x + column as i32, self.first.z + row as i32)
    }
}

/// The map tile of chunk `coord` of a single-seed world.
pub fn map_tile(world: WorldConfig, coord: ChunkCoord, size: f32, pixels: u32) -> MapTile {
    TerrainSurface::new(world).map_tile(coord, size, pixels)
}

impl TerrainSurface {
    /// The map tile of chunk `coord` of `size` metres, `pixels` a side
    /// (at least one): the ground by the rules the chunk's mesh colours it by
    /// (rock and snow from height and slope, the shore's gravel, the
    /// biome elsewhere, in the map's grass colours), shaded by its slope;
    /// water where the snapshot has water; the settlements' plan (#259): the
    /// roads and streets, the plots coloured by use with their edges, and the
    /// houses' roofs, whichever chunk owns them; the crowns of the chunk's
    /// trees.
    pub fn map_tile(&self, coord: ChunkCoord, size: f32, pixels: u32) -> MapTile {
        self.map_tile_under(&SettlementRules::MEDIEVAL, coord, size, pixels)
    }

    /// The map of `grid` with the settlements `rules` plan: its chunks'
    /// tiles ([`Self::map_tile`]) stitched into one picture, RGB bytes
    /// row-major from the north-west corner.
    pub fn map_image(&self, rules: &SettlementRules, grid: &MapGrid) -> Vec<u8> {
        let (pixels, width) = (grid.pixels as usize, grid.width() as usize);
        let mut image = vec![0; width * grid.height() as usize * 3];
        // One row of tiles at a time: a band of the picture.
        for (row, band) in (0..).zip(image.chunks_exact_mut(width * pixels * 3)) {
            for column in 0..grid.chunks[0] {
                let coord = grid.chunk([column, row]);
                let tile = self.map_tile_under(rules, coord, grid.size, grid.pixels);
                let left = column as usize * pixels * 3;
                for (line, source) in band
                    .chunks_exact_mut(width * 3)
                    .zip(tile.rgba.chunks_exact(pixels * 4))
                {
                    let target = line[left..].as_chunks_mut::<3>().0.iter_mut();
                    for (target, source) in target.zip(source.as_chunks::<4>().0) {
                        target.copy_from_slice(&source[..3]);
                    }
                }
            }
        }
        image
    }

    fn map_tile_under(
        &self,
        rules: &SettlementRules,
        coord: ChunkCoord,
        size: f32,
        pixels: u32,
    ) -> MapTile {
        let pixels = pixels.max(1);
        let config = ChunkConfig {
            size,
            resolution: pixels,
        };
        let count = (pixels * pixels) as usize;
        let mut rgba = Vec::with_capacity(count * 4);
        let mut cover = Vec::with_capacity(count);
        let mut memo = WaterMemo::default();
        let plan = chunk_plan_under(self, rules, coord, size);
        let trees = chunk_trees(self, coord, config, &plan, &mut memo);
        // The side of a pixel, metres.
        let pixel = size / pixels as f32;
        for row in 0..pixels {
            for column in 0..pixels {
                let [x, z] = MapTile::pixel_centre(coord, size, pixels, [column, row]);
                let (color, what) = self.map_pixel(x, z, &plan, &trees, pixel, &mut memo);
                rgba.extend(color.map(|channel| (channel.clamp(0.0, 1.0) * 255.0).round() as u8));
                rgba.push(255);
                cover.push(what);
            }
        }
        MapTile {
            coord,
            pixels,
            rgba,
            cover,
        }
    }

    fn map_pixel(
        &self,
        x: f32,
        z: f32,
        plan: &SettlementPlan,
        trees: &[WorldInstance],
        pixel: f32,
        memo: &mut WaterMemo,
    ) -> ([f32; 3], MapCover) {
        if let Some(building) = plan.buildings().find(|building| building.clears(x, z, 0.0)) {
            let roof = match building.roof {
                RoofVariant::Shingle => SHINGLE_ROOF,
                RoofVariant::Slate => SLATE_ROOF,
            };
            return (roof, MapCover::Building);
        }
        let sample = self.sample_with(x, z, memo);
        let depth = sample.water_depth();
        if depth > 0.0 {
            let deep = (depth / 3.0).clamp(0.0, 1.0);
            let water = mix(SHALLOW_WATER, DEEP_WATER, deep);
            // A ford (#263): the way's gravel through the water.
            if plan.way_share([x, z]) >= 0.5 {
                return (mix(water, ROAD, 0.55), MapCover::Water);
            }
            return (water, MapCover::Water);
        }
        let gradient = self.gradient_with(x, z, memo);
        let shore = self.shore_with(x, z, memo);
        let ground = shore_color(
            bare_ground_color(sample.height, gradient.slope)
                .unwrap_or_else(|| map_biome_color(sample.biome)),
            sample.height,
            depth,
            &shore,
        );
        let [nx, ny, nz] = gradient.normal;
        let light = (nx * SUN[0] + ny * SUN[1] + nz * SUN[2]).max(0.0);
        // Flat ground keeps its colour; slopes facing the sun lighten, the
        // others darken.
        let shade = 0.55 + 0.45 * light / SUN[1];
        if let Some((surface, share)) = plan.surface_at([x, z])
            && share >= 0.5
        {
            return (
                way_color(surface).map(|channel| channel * shade),
                MapCover::Road,
            );
        }
        // On a way but off its surface: a grass track's grass.
        if plan.way_share([x, z]) >= 0.5 {
            return (TRACK_GRASS.map(|channel| channel * shade), MapCover::Road);
        }
        if let Some((_, plot)) = plan.plot_at([x, z]) {
            let line = (pixel * 0.6).max(0.2);
            // Its trees and the garden kit's pieces.
            for content in &plot.contents {
                let [cx, cz] = content.position;
                let (radius, color) = match content.piece {
                    Piece::FruitTree { .. } => (1.8, FRUIT_CROWN),
                    Piece::GardenTree(_) => (2.6, BROADLEAF_CROWN),
                    Piece::Prop(_) => (content.size[0].max(content.size[1]) * 0.5, PIECE),
                    Piece::Bed { .. } => continue,
                };
                if (x - cx).powi(2) + (z - cz).powi(2) <= radius.max(pixel * 0.75).powi(2) {
                    let cover = match content.piece {
                        Piece::Prop(_) => MapCover::Plot,
                        _ => MapCover::Forest,
                    };
                    return (color.map(|c| c * shade), cover);
                }
            }
            // Its boundaries (#268), each along its edge, gates open.
            let boundaries = plan.rules().map(|rules| &rules.plots.boundaries);
            if let Some(inset) = boundaries.map(|b| b.inset.max(b.hedge_inset * 0.5)) {
                for boundary in &plot.boundaries {
                    let start = boundary.point(&plot.rect, 0.0, inset);
                    let local = plot.rect.local([x, z]);
                    let at = plot.rect.local(start);
                    let (across, along) = match boundary.edge {
                        crate::settlements::Edge::Front | crate::settlements::Edge::Back => {
                            (local[1] - at[1], local[0])
                        }
                        _ => (local[0] - at[0], local[1]),
                    };
                    if across.abs() <= line
                        && boundary
                            .runs
                            .iter()
                            .any(|run| (run[0]..=run[1]).contains(&along))
                    {
                        return (
                            boundary_color(boundary.boundary).map(|c| c * shade),
                            MapCover::Plot,
                        );
                    }
                }
            }
            let color = plot
                .parts
                .iter()
                .find(|part| part.rect.contains([x, z]))
                .map_or(part_color(PartUse::Pasture), |part| part_color(part.use_));
            let color = match plot.green {
                Some(_) => part_color(PartUse::Green),
                None => color,
            };
            // A plot's edge, within a pixel of it, darker: the plots read
            // apart where they meet.
            let [lx, lz] = plot.rect.local([x, z]);
            let [hx, hz] = plot.rect.half;
            let edge =
                plot.use_ != PlotUse::Green && (hx - lx.abs()).min(hz - lz.abs()) < pixel * 0.75;
            let color = if edge {
                color.map(|c| c * PLOT_EDGE)
            } else {
                color
            };
            return (color.map(|channel| channel * shade), MapCover::Plot);
        }
        let ground = ground.map(|channel| channel * shade);
        // Every tree covers at least its own pixel: half the pixel's diagonal.
        let least_crown = pixel * 0.75;
        let crown = trees.iter().find(|tree| {
            let [tx, _, tz] = tree.position;
            let radius = (CROWN_PER_SCALE * tree.scale).max(least_crown);
            (x - tx).powi(2) + (z - tz).powi(2) <= radius * radius
        });
        match crown {
            Some(tree) => {
                let conifer = tree.species.is_some_and(|species| species.is_conifer());
                let crown = if conifer {
                    CONIFER_CROWN
                } else {
                    BROADLEAF_CROWN
                };
                (
                    mix(ground, crown.map(|c| c * shade), 0.85),
                    MapCover::Forest,
                )
            }
            None => (ground, MapCover::Ground),
        }
    }
}

/// The trees of chunk `coord`: the trees of its snapshot, from the same
/// scenery lattice ([`crate::generate_instances`] without its shrubs and
/// rocks), clear of the plan as there.
fn chunk_trees(
    surface: &TerrainSurface,
    coord: ChunkCoord,
    config: ChunkConfig,
    plan: &SettlementPlan,
    memo: &mut WaterMemo,
) -> Vec<WorldInstance> {
    let cells = PlantLattice::cells(config);
    let mut trees = Vec::new();
    for row in 0..cells {
        for column in 0..cells {
            if let Some(LatticePlant::Tree(tree)) =
                lattice_plant(coord, config, surface, Some(plan), [column, row], memo)
            {
                trees.push(tree);
            }
        }
    }
    trees
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{chunk_plan, generate_chunk};

    const SIZE: f32 = 64.0;

    fn world() -> WorldConfig {
        WorldConfig::from_seed_text("green hills")
    }

    #[test]
    fn a_map_image_is_its_chunks_tiles_side_by_side() {
        let area = Bounds {
            min: [-40.0, 10.0],
            max: [70.0, 20.0],
        };
        let grid = MapGrid::over(area, SIZE, 8);
        // Chunks -1 to 1 along x, chunk 0 along z.
        assert_eq!([grid.width(), grid.height()], [24, 8]);
        assert_eq!(grid.metres_per_pixel(), 8.0);
        assert_eq!(
            grid.bounds(),
            Bounds {
                min: [-96.0, -32.0],
                max: [96.0, 32.0]
            }
        );
        let surface = TerrainSurface::new(world());
        let image = surface.map_image(&SettlementRules::MEDIEVAL, &grid);
        assert_eq!(image.len(), 24 * 8 * 3);
        let centres: Vec<_> = grid.pixel_centres().collect();
        for x in -1..=1 {
            let coord = ChunkCoord::new(x, 0);
            let tile = surface.map_tile(coord, SIZE, 8);
            for (row, column) in (0..8).flat_map(|row| (0..8).map(move |column| (row, column))) {
                let at = (row * 24 + (x + 1) as u32 * 8 + column) as usize;
                let from = ((row * 8 + column) * 4) as usize;
                assert_eq!(image[at * 3..at * 3 + 3], tile.rgba[from..from + 3]);
                let centre = MapTile::pixel_centre(coord, SIZE, 8, [column, row]);
                assert_eq!(centres[at], centre);
            }
        }
    }

    #[test]
    fn tiles_are_exactly_deterministic() {
        let coord = ChunkCoord::new(2, -3);
        let first = map_tile(world(), coord, SIZE, MAP_TILE_PIXELS);
        let second = map_tile(world(), coord, SIZE, MAP_TILE_PIXELS);
        assert_eq!(first, second);
        assert_eq!(
            first.rgba.len(),
            (MAP_TILE_PIXELS * MAP_TILE_PIXELS * 4) as usize
        );
        assert!(first.rgba.chunks(4).all(|pixel| pixel[3] == 255));
        // Another seed draws another map.
        let other = map_tile(
            WorldConfig::from_seed_text("other"),
            coord,
            SIZE,
            MAP_TILE_PIXELS,
        );
        assert_ne!(first.rgba, other.rgba);
    }

    #[test]
    fn tiles_do_not_depend_on_the_order_they_are_drawn_in() {
        let coords = [
            ChunkCoord::new(0, 0),
            ChunkCoord::new(-4, 1),
            ChunkCoord::new(3, 3),
        ];
        let forward: Vec<_> = coords
            .iter()
            .map(|&coord| map_tile(world(), coord, SIZE, MAP_TILE_PIXELS))
            .collect();
        let backward: Vec<_> = coords
            .iter()
            .rev()
            .map(|&coord| map_tile(world(), coord, SIZE, MAP_TILE_PIXELS))
            .collect();
        assert_eq!(forward, backward.into_iter().rev().collect::<Vec<_>>());
    }

    /// The chunk at resolution `2 × pixels`, whose odd vertices are the
    /// tile's pixel centres.
    fn snapshot(coord: ChunkCoord) -> crate::ChunkSnapshot {
        generate_chunk(
            world(),
            coord,
            ChunkConfig::new(SIZE, MAP_TILE_PIXELS * 2).unwrap(),
        )
        .unwrap()
    }

    fn pixel_of(coord: ChunkCoord, [x, z]: [f32; 2]) -> [u32; 2] {
        let step = SIZE / MAP_TILE_PIXELS as f32;
        let origin = [coord.x, coord.z].map(|c| c as f32 * SIZE - SIZE * 0.5);
        [(x - origin[0]) / step, (z - origin[1]) / step]
            .map(|p| (p.floor() as u32).min(MAP_TILE_PIXELS - 1))
    }

    #[test]
    fn tiles_show_water_exactly_where_the_snapshot_has_water() {
        let side = (MAP_TILE_PIXELS * 2 + 1) as usize;
        let mut wet = 0;
        let mut dry = 0;
        for coord in (-6..=6).flat_map(|x| (-6..=6).map(move |z| ChunkCoord::new(x, z))) {
            let tile = map_tile(world(), coord, SIZE, MAP_TILE_PIXELS);
            // Dry chunks are cheap to check from the tile alone.
            if !tile.cover.contains(&MapCover::Water) && dry > 4 {
                continue;
            }
            let chunk = snapshot(coord);
            for row in 0..MAP_TILE_PIXELS {
                for column in 0..MAP_TILE_PIXELS {
                    let vertex = (row as usize * 2 + 1) * side + column as usize * 2 + 1;
                    let [x, z] = MapTile::pixel_centre(coord, SIZE, MAP_TILE_PIXELS, [column, row]);
                    assert_eq!(chunk.positions[vertex * 3], x);
                    assert_eq!(chunk.positions[vertex * 3 + 2], z);
                    let cover = tile.cover_at([column, row]);
                    if cover == MapCover::Building {
                        continue;
                    }
                    let water = chunk.water_depths[vertex] > 0.0;
                    assert_eq!(
                        cover == MapCover::Water,
                        water,
                        "chunk {coord:?} pixel {column},{row}"
                    );
                    if water {
                        wet += 1;
                    }
                }
            }
            dry += 1;
        }
        assert!(wet > 100, "the area holds water: {wet} wet pixels");
    }

    #[test]
    fn tiles_show_the_snapshots_trees_and_buildings() {
        let mut trees = 0;
        let mut buildings = 0;
        for coord in (-5..=5).flat_map(|x| (-5..=5).map(move |z| ChunkCoord::new(x, z))) {
            let tile = map_tile(world(), coord, SIZE, MAP_TILE_PIXELS);
            let chunk = snapshot(coord);
            for tree in &chunk.trees {
                let [x, _, z] = tree.position;
                assert_eq!(
                    tile.cover_at(pixel_of(coord, [x, z])),
                    MapCover::Forest,
                    "tree at {x}, {z} in {coord:?}"
                );
                trees += 1;
            }
            for building in &chunk.buildings {
                let [x, _, z] = building.position;
                assert_eq!(tile.cover_at(pixel_of(coord, [x, z])), MapCover::Building);
                buildings += 1;
            }
            // A roof only where a house stands, whichever chunk owns it (#259).
            let plan = chunk_plan(&TerrainSurface::new(world()), coord, SIZE);
            for row in 0..MAP_TILE_PIXELS {
                for column in 0..MAP_TILE_PIXELS {
                    if tile.cover_at([column, row]) == MapCover::Building {
                        let [x, z] =
                            MapTile::pixel_centre(coord, SIZE, MAP_TILE_PIXELS, [column, row]);
                        assert!(plan.buildings().any(|b| b.clears(x, z, 0.0)), "{coord:?}");
                    }
                }
            }
            if chunk.trees.is_empty() {
                assert!(!tile.cover.contains(&MapCover::Forest), "{coord:?}");
            }
        }
        assert!(trees > 50, "{trees} trees");
        assert!(buildings > 0, "{buildings} buildings");
    }

    #[test]
    fn neighbouring_tiles_meet_without_a_seam() {
        // The east column of one tile and the west column of the next are
        // 2 m apart on the same ground: their colours stay close.
        let west = map_tile(world(), ChunkCoord::new(0, 0), SIZE, MAP_TILE_PIXELS);
        let east = map_tile(world(), ChunkCoord::new(1, 0), SIZE, MAP_TILE_PIXELS);
        let mut differing = 0;
        for row in 0..MAP_TILE_PIXELS {
            let at = |tile: &MapTile, column: u32| {
                let index = ((row * MAP_TILE_PIXELS + column) * 4) as usize;
                tile.rgba[index..index + 3].to_vec()
            };
            let (a, b) = (at(&west, MAP_TILE_PIXELS - 1), at(&east, 0));
            if a.iter().zip(&b).any(|(a, b)| a.abs_diff(*b) > 40) {
                differing += 1;
            }
        }
        assert!(differing <= MAP_TILE_PIXELS / 4, "{differing} rows differ");
    }
}
