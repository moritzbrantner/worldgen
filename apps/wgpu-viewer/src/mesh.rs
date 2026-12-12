//! CPU-side chunk payloads, built on the generation threads as render-engine
//! mesh data (#123), so the main thread only hands them to the `World`
//! ([`crate::scene`]): terrain, overhang and water meshes in world space, and
//! the scenery's placements.

use glam::{Vec2, Vec3, Vec4};
use render_engine::{grass::GrassTile, mesh::MeshData};
use worldgen_core::{ChunkSnapshot, ValleyDetailMesh, WorldInstance};
use worldgen_meadow::MeadowChunk;

/// Grid quantum of compact terrain positions, metres: a power of two, so a
/// world coordinate on the grid is exact in `f32` and neighbouring chunks,
/// which share border vertices, keep sharing them in render-engine's compact
/// vertices (#76).
pub const POSITION_QUANTUM: f32 = 1.0 / 128.0;

/// Water depth, metres, at which a water vertex's alpha reaches 1: the water
/// material reads `fallback_depth × alpha` where nothing is drawn behind it.
pub const WATER_FALLBACK_DEPTH: f32 = 3.0;

/// One generated chunk as the scene uploads it.
#[derive(Debug, Default)]
pub struct ChunkPayload {
    /// The ground, LOD skirts included.
    pub terrain: MeshData,
    /// Triangles [`add_skirts`] added to `terrain`; not source geometry.
    pub skirt_triangles: u32,
    /// The rock overhang (cave) trimesh, flat shaded.
    pub overhang: Option<MeshData>,
    /// The water surface: only the vertices its triangles use.
    pub water: Option<MeshData>,
    pub trees: Vec<WorldInstance>,
    pub shrubs: Vec<WorldInstance>,
    pub rocks: Vec<WorldInstance>,
    /// Its building, if it has one (#126), drawn from the outpost kit.
    pub buildings: Vec<worldgen_core::BuildingPlacement>,
    /// Grass Lab's meadow patches (#125); `None` for chunks too coarse to
    /// carry one.
    pub meadow: Option<MeadowChunk>,
    /// The meadow's grass as render-engine's grass field (#142); `None`
    /// where the chunk carries no meadow or grows no grass.
    pub grass: Option<GrassTile>,
    /// The grass's cover at every terrain vertex, at any level of detail,
    /// which tints the ground under the field (#142); empty for valley chunks.
    pub grass_cover: Vec<[u8; 4]>,
    /// The leaf litter under the crowns at every terrain vertex (#155,
    /// `worldgen_forest::canopy`), which tints the ground under the kits'
    /// trees; empty for valley chunks.
    pub canopy: Vec<u8>,
    /// The forest floor under the trees (`worldgen_forest::understory`): ground cover, roots
    /// and dead wood on the drawn ground, drawn from their kits only; empty for valley chunks
    /// and the coarsest ring.
    pub understory: Vec<worldgen_forest::Plant>,
    /// Per terrain vertex, its exposed rock and bank gravel (#127,
    /// `ChunkSnapshot::ground`), which the textured ground blends by; empty
    /// for valley chunks.
    pub ground: Vec<u8>,
}

impl ChunkPayload {
    /// Every resource of an ordinary world chunk.
    pub fn from_chunk(chunk: ChunkSnapshot) -> Self {
        let understory =
            worldgen_forest::understory(&chunk.trees, &worldgen_forest::Ground::of(&chunk));
        // The buildings keep their ground clear of grass (#146), and the grass gives way to the
        // forest floor's pieces.
        let clearings: Vec<[f32; 5]> = chunk
            .buildings
            .iter()
            .map(|b| b.clearing(0.0))
            .chain(worldgen_forest::floor_clearings(&understory))
            .collect();
        // The grass thins under dense crowns (#168).
        let shade = worldgen_forest::shade(
            &chunk.positions,
            chunk.config.size,
            chunk.config.resolution,
            &worldgen_forest::plants(&chunk.trees, &[]),
        );
        let source = worldgen_meadow::Source {
            coord: [chunk.coord.x, chunk.coord.z],
            size: chunk.config.size,
            resolution: chunk.config.resolution,
            positions: &chunk.positions,
            normals: &chunk.normals,
            biomes: &chunk.biomes,
            moistures: &chunk.moistures,
            water_depths: &chunk.water_depths,
            wetness: &chunk.wetness,
            shade: &shade,
            clearings: &clearings,
        };
        let meadow = source
            .carries_meadow()
            .then(|| MeadowChunk::new(worldgen_meadow::place(&source)));
        let grass_cover = worldgen_meadow::field::grass_cover(&source);
        let canopy = worldgen_forest::floor_canopy(&chunk.positions, &chunk.trees, &understory);
        let grass = worldgen_meadow::field::grows_field(&source, &grass_cover).then(|| {
            worldgen_meadow::render::field_tile(&worldgen_meadow::field::GrassField::on_lattice(
                source.coord,
                source.size,
                source.resolution,
                source.positions,
                grass_cover.clone(),
            ))
        });
        Self {
            meadow,
            grass,
            grass_cover,
            canopy,
            understory,
            ground: chunk.ground,
            // Wet banks as the colours' alpha: the ground's wetness mask (#127).
            terrain: with_alpha(
                channels(
                    &chunk.positions,
                    &chunk.normals,
                    &chunk.colors,
                    chunk.indices,
                ),
                &chunk.wetness,
            ),
            skirt_triangles: 0,
            overhang: flat_shaded(&chunk.cave_positions, &chunk.cave_indices),
            water: water_surface(
                &chunk.water_positions,
                &chunk.water_depths,
                &chunk.water_attributes,
                &chunk.water_indices,
            ),
            trees: chunk.trees,
            shrubs: chunk.shrubs,
            rocks: chunk.rocks,
            buildings: chunk.buildings,
        }
    }

    /// A geological valley detail chunk: terrain only, with LOD skirts of
    /// `skirt_depth` metres when given.
    pub fn from_valley(detail: ValleyDetailMesh, skirt_depth: Option<f32>) -> Self {
        let resolution = detail.resolution;
        let mut terrain = channels(
            &detail.positions,
            &detail.normals,
            &detail.colors,
            detail.indices,
        );
        let skirt_triangles =
            skirt_depth.map_or(0, |depth| add_skirts(&mut terrain, resolution, depth));
        Self {
            terrain,
            skirt_triangles,
            ..Self::default()
        }
    }

    /// Nothing to draw (a valley chunk outside the scene).
    pub fn is_empty(&self) -> bool {
        self.terrain.indices.is_empty()
            && self.overhang.is_none()
            && self.water.is_none()
            && self.trees.is_empty()
            && self.shrubs.is_empty()
            && self.rocks.is_empty()
            && self.meadow.is_none()
            && self.grass.is_none()
    }

    /// The chunk's own triangles: terrain (skirts included), overhang and water.
    pub fn triangles(&self) -> u64 {
        [
            Some(&self.terrain),
            self.overhang.as_ref(),
            self.water.as_ref(),
        ]
        .into_iter()
        .flatten()
        .map(|mesh| mesh.indices.len() as u64 / 3)
        .sum()
    }
}

pub fn vectors(values: &[f32]) -> Vec<Vec3> {
    values
        .as_chunks::<3>()
        .0
        .iter()
        .map(|value| Vec3::from_array(*value))
        .collect()
}

fn channels(positions: &[f32], normals: &[f32], colors: &[f32], indices: Vec<u32>) -> MeshData {
    MeshData {
        positions: vectors(positions),
        normals: vectors(normals),
        colors: colors
            .as_chunks::<3>()
            .0
            .iter()
            .map(|[r, g, b]| Vec4::new(*r, *g, *b, 1.0))
            .collect(),
        indices,
        ..MeshData::default()
    }
}

/// A trimesh with one face normal per triangle (its vertices repeated), or
/// `None` without triangles.
fn flat_shaded(positions: &[f32], indices: &[u32]) -> Option<MeshData> {
    if indices.is_empty() {
        return None;
    }
    let source = vectors(positions);
    let mut mesh = MeshData::default();
    for triangle in indices.as_chunks::<3>().0 {
        let [a, b, c] = triangle.map(|index| source[index as usize]);
        let normal = (b - a).cross(c - a).normalize_or(Vec3::Y);
        let first = mesh.positions.len() as u32;
        mesh.positions.extend([a, b, c]);
        mesh.normals.extend([normal; 3]);
        mesh.indices.extend([first, first + 1, first + 2]);
    }
    Some(mesh)
}

/// The water surface's used vertices, facing up (#124): the flow plane's
/// downstream and across metres as UVs, the local current and the foam
/// allowed as the colour's red and green (`WaterMaterial::vertex_inputs`) and
/// the depth as its alpha ([`WATER_FALLBACK_DEPTH`]); `None` without water.
fn water_surface(
    positions: &[f32],
    depths: &[f32],
    attributes: &[f32],
    indices: &[u32],
) -> Option<MeshData> {
    if indices.is_empty() {
        return None;
    }
    let source = vectors(positions);
    let mut remap = vec![u32::MAX; source.len()];
    let mut mesh = MeshData::default();
    for &index in indices {
        let slot = &mut remap[index as usize];
        if *slot == u32::MAX {
            *slot = mesh.positions.len() as u32;
            mesh.positions.push(source[index as usize]);
            mesh.normals.push(Vec3::Y);
            let alpha = (depths[index as usize] / WATER_FALLBACK_DEPTH).clamp(0.0, 1.0);
            let at = index as usize * worldgen_core::WATER_ATTRIBUTES;
            let &[u, v, current, foam] = &attributes[at..at + 4] else {
                unreachable!("four attributes a vertex")
            };
            mesh.uvs.push(Vec2::new(u, v));
            mesh.colors.push(Vec4::new(current, foam, 0.0, alpha));
        }
        mesh.indices.push(*slot);
    }
    Some(mesh)
}

/// Hangs a vertical skirt of `depth` metres under the four borders of a
/// row-major `(resolution + 1)^2` vertex grid and returns the triangles it
/// added. Neighbouring chunks of different LOD share every coarse border
/// vertex but not the finer side's in-between ones; the skirt covers the
/// T-junction slivers.
pub fn add_skirts(mesh: &mut MeshData, resolution: u32, depth: f32) -> u32 {
    let side = resolution + 1;
    if mesh.positions.len() != (side * side) as usize {
        return 0;
    }
    let before = mesh.indices.len();
    for edge in skirt_edges(resolution) {
        for &index in &edge {
            let index = index as usize;
            mesh.positions.push(mesh.positions[index] - Vec3::Y * depth);
            mesh.normals.push(mesh.normals[index]);
            mesh.colors.push(mesh.colors[index]);
        }
    }
    let first_lowered = side * side;
    for (number, edge) in skirt_edges(resolution).iter().enumerate() {
        let first = first_lowered + number as u32 * side;
        for (offset, pair) in edge.windows(2).enumerate() {
            let lowered = first + offset as u32;
            mesh.indices.extend_from_slice(&[
                pair[0],
                lowered,
                pair[1],
                pair[1],
                lowered,
                lowered + 1,
            ]);
        }
    }
    ((mesh.indices.len() - before) / 3) as u32
}

/// The four border rows of a `(resolution + 1)^2` grid, in skirt order.
fn skirt_edges(resolution: u32) -> [Vec<u32>; 4] {
    let side = resolution + 1;
    [
        (0..side).collect(),
        (0..side).map(|column| resolution * side + column).collect(),
        (0..side).map(|row| row * side).collect(),
        (0..side).map(|row| row * side + resolution).collect(),
    ]
}

/// `mesh` with `alpha` as its colours' alpha, one per vertex.
fn with_alpha(mut mesh: MeshData, alpha: &[f32]) -> MeshData {
    for (color, alpha) in mesh.colors.iter_mut().zip(alpha) {
        color.w = *alpha;
    }
    mesh
}

#[cfg(test)]
mod tests {
    use worldgen_core::{
        ChunkConfig, ChunkCoord, WorldConfig, generate_chunk, generate_valley_detail,
    };

    use super::*;

    fn valley(coord: ChunkCoord, resolution: u32) -> ValleyDetailMesh {
        let world = WorldConfig::from_seed_text("geological valley");
        let config = ChunkConfig::new(ChunkConfig::DEMO.size, resolution).unwrap();
        generate_valley_detail(world, coord, config).unwrap()
    }

    #[test]
    fn valley_detail_keeps_its_triangles() {
        let detail = valley(ChunkCoord::new(-1, 0), 12);
        let triangles = detail.triangle_count() as u64;
        let payload = ChunkPayload::from_valley(detail, None);
        assert_eq!(payload.triangles(), triangles);
        assert_eq!(payload.terrain.positions.len(), 13 * 13);
        assert_eq!(payload.terrain.colors.len(), 13 * 13);
    }

    #[test]
    fn skirts_add_two_triangles_per_border_segment_below_the_border() {
        let detail = valley(ChunkCoord::ORIGIN, 6);
        let source = detail.triangle_count() as u64;
        let corner = Vec3::new(
            detail.positions[0],
            detail.positions[1],
            detail.positions[2],
        );
        let payload = ChunkPayload::from_valley(detail, Some(5.0));

        assert_eq!(payload.triangles(), source + 4 * 6 * 2);
        assert_eq!(payload.skirt_triangles, 4 * 6 * 2);
        assert_eq!(payload.terrain.positions.len(), 7 * 7 + 4 * 7);
        // The first skirt vertex hangs under the grid's first vertex.
        assert_eq!(payload.terrain.positions[49], corner - Vec3::Y * 5.0);
    }

    #[test]
    fn world_chunks_carry_every_resource() {
        let world = WorldConfig::from_seed_text("green hills");
        let config = ChunkConfig::new(64.0, 16).unwrap();
        // The river runs along z near x = 0, so a chunk on it has water.
        let chunk = (-3..3)
            .map(|z| generate_chunk(world, ChunkCoord::new(0, z), config).unwrap())
            .find(|chunk| !chunk.water_indices.is_empty())
            .expect("a river chunk");
        let (water_triangles, scenery) = (
            chunk.water_indices.len() / 3,
            (chunk.trees.len(), chunk.shrubs.len(), chunk.rocks.len()),
        );
        let payload = ChunkPayload::from_chunk(chunk);
        assert_eq!(payload.terrain.positions.len(), 17 * 17);
        let water = payload.water.as_ref().expect("water");
        assert_eq!(water.indices.len() / 3, water_triangles);
        assert!(water.positions.len() < 17 * 17, "only used vertices");
        assert!(water.normals.iter().all(|normal| *normal == Vec3::Y));
        assert!(
            water
                .colors
                .iter()
                .all(|color| (0.0..=1.0).contains(&color.w))
        );
        // Shore vertices (#124): out of the water, so alpha 0, no current.
        assert!(
            water
                .colors
                .iter()
                .any(|color| color.w == 0.0 && color.x == 0.0)
        );
        assert_eq!(water.uvs.len(), water.positions.len());
        assert_eq!(
            (
                payload.trees.len(),
                payload.shrubs.len(),
                payload.rocks.len()
            ),
            scenery
        );
    }

    #[test]
    fn overhangs_are_flat_shaded_with_outward_normals() {
        let positions = [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];
        let mesh = flat_shaded(&positions, &[0, 2, 1]).expect("one triangle");
        assert_eq!(mesh.positions.len(), 3);
        assert_eq!(mesh.normals, vec![Vec3::Y; 3]);
        assert!(flat_shaded(&positions, &[]).is_none());
    }
}
