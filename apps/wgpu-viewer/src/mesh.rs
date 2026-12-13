//! CPU-side chunk payloads, built on the generation threads as render-engine
//! mesh data (#123), so the main thread only hands them to the `World`
//! ([`crate::scene`]): terrain and water meshes in world space, and the kits'
//! plants, rocks and buildings, as `worldgen-scene`'s [`Chunk`]. The
//! buildings' collision massing is collision's alone; it is not drawn (#194).

use glam::{Vec2, Vec3, Vec4};
use render_engine::mesh::MeshData;
use worldgen_core::{ChunkSnapshot, ValleyDetailMesh};
use worldgen_forest::PlantFit;
use worldgen_meadow::MeadowChunk;
use worldgen_scene::{chunks::Chunk, layers::GroundLayers};

pub use worldgen_scene::layers::{POSITION_QUANTUM, WATER_FALLBACK_DEPTH};

/// One generated chunk as the scene uploads it.
pub type ChunkPayload = Chunk;

/// Every resource of an ordinary world chunk, its forests planted by `fit`, the fit the forests'
/// kits declare (#205); without one (`--no-forest`) it has no forests: no plants, litter or
/// shade.
pub fn from_chunk(chunk: ChunkSnapshot, fit: Option<&PlantFit>) -> ChunkPayload {
    let ground = worldgen_forest::Ground::of(&chunk);
    let understory = match fit {
        Some(_) => worldgen_forest::understory(&chunk.trees, &ground),
        None => Vec::new(),
    };
    // The buildings keep their ground clear of grass (#146), and the grass gives way to the
    // forest floor's pieces.
    let mut clearings: Vec<[f32; 5]> = chunk.buildings.iter().map(|b| b.clearing(0.0)).collect();
    // The grass thins under dense crowns (#168).
    let mut shade = vec![0.0; chunk.positions.len() / 3];
    let mut canopy = vec![0; chunk.positions.len() / 3];
    let mut plants = Vec::new();
    if let Some(fit) = fit {
        clearings.extend(worldgen_forest::floor_clearings(&understory, fit));
        shade = worldgen_forest::shade(
            &chunk.positions,
            chunk.config.size,
            chunk.config.resolution,
            &worldgen_forest::plants(&chunk.trees, &[]),
            fit,
        );
        canopy = worldgen_forest::floor_canopy(&chunk.positions, &chunk.trees, &understory, fit);
        // The kits' plants (#155) on the drawn ground, and the ivy and moss on them, the rocks
        // and the buildings (`docs/ivy-and-moss.md`), as the page's generation worker packs them
        // (`worldgen_forest::pack`).
        let (trees, shrubs) = worldgen_forest::rooted(&chunk.trees, &chunk.shrubs, &ground, fit);
        let overgrowth = worldgen_forest::overgrowth(&chunk.trees, &ground, fit);
        plants = trees
            .into_iter()
            .flatten()
            .chain(shrubs)
            .chain(understory)
            .chain(overgrowth)
            .collect();
    }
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
    let grass = worldgen_meadow::field::grows_field(&source, &grass_cover).then(|| {
        worldgen_scene::meadow::field_tile(&worldgen_meadow::field::GrassField::on_lattice(
            source.coord,
            source.size,
            source.resolution,
            source.positions,
            grass_cover.clone(),
        ))
    });
    // The textured ground's masks (#127): the litter under the crowns, the exposed rock and
    // the banks' gravel.
    let vertices = chunk.positions.len() / 3;
    let surface_mask = GroundLayers::masks(vertices, &canopy, &chunk.ground);
    ChunkPayload {
        meadow,
        grass,
        grass_cover,
        canopy,
        surface_mask,
        // Wet banks as the colours' alpha: the ground's wetness mask (#127).
        terrain: Some(with_alpha(
            channels(
                &chunk.positions,
                &chunk.normals,
                &chunk.colors,
                chunk.indices,
            ),
            &chunk.wetness,
        )),
        skirt_triangles: 0,
        water: water_surface(
            &chunk.water_positions,
            &chunk.water_depths,
            &chunk.water_attributes,
            &chunk.water_indices,
        ),
        plants,
        rocks: worldgen_rocks::rocks(&chunk.rocks)
            .into_iter()
            .map(|(_, rock)| rock)
            .collect(),
        buildings: chunk.buildings,
    }
}

/// A geological valley detail chunk: terrain only, with LOD skirts of
/// `skirt_depth` metres when given.
pub fn from_valley(detail: ValleyDetailMesh, skirt_depth: Option<f32>) -> ChunkPayload {
    let resolution = detail.resolution;
    let mut terrain = channels(
        &detail.positions,
        &detail.normals,
        &detail.colors,
        detail.indices,
    );
    let skirt_triangles =
        skirt_depth.map_or(0, |depth| add_skirts(&mut terrain, resolution, depth));
    ChunkPayload {
        terrain: Some(terrain),
        skirt_triangles,
        ..ChunkPayload::default()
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

/// The fit the viewer's tests plant with, so they run without kits: explicit footprints (m),
/// about the kits' sizes. The viewer plants with the kits' own (`worldgen_scene::forest::plant_fit`).
#[cfg(test)]
pub fn test_fit() -> PlantFit {
    use worldgen_forest::{PieceFit, Role};
    PlantFit::from_fn(|model| match model.role() {
        Role::Tree => PieceFit {
            footprint: [8.0, 8.0, 15.0],
            fitted: 0.0,
        },
        Role::Bush => PieceFit {
            footprint: [2.0, 2.0, 2.0],
            fitted: 0.0,
        },
        Role::Cover | Role::Wood => PieceFit {
            footprint: [1.5, 1.5, 0.5],
            fitted: 0.0,
        },
        // The ivy's and moss's pieces fitted to a host are sized by their fit: give them one.
        Role::Climber | Role::Mat => PieceFit {
            footprint: [1.0, 1.0, 2.0],
            fitted: 0.4,
        },
    })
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
        let payload = from_valley(detail, None);
        assert_eq!(payload.triangles(), triangles);
        assert_eq!(payload.terrain.as_ref().unwrap().positions.len(), 13 * 13);
        assert_eq!(payload.terrain.as_ref().unwrap().colors.len(), 13 * 13);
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
        let payload = from_valley(detail, Some(5.0));

        assert_eq!(payload.triangles(), source + 4 * 6 * 2);
        assert_eq!(payload.skirt_triangles, 4 * 6 * 2);
        assert_eq!(
            payload.terrain.as_ref().unwrap().positions.len(),
            7 * 7 + 4 * 7
        );
        // The first skirt vertex hangs under the grid's first vertex.
        assert_eq!(
            payload.terrain.as_ref().unwrap().positions[49],
            corner - Vec3::Y * 5.0
        );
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
        let (water_triangles, shrubs, rocks) = (
            chunk.water_indices.len() / 3,
            chunk.shrubs.len(),
            chunk.rocks.len(),
        );
        let payload = from_chunk(chunk, Some(&test_fit()));
        assert_eq!(payload.terrain.as_ref().unwrap().positions.len(), 17 * 17);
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
        // Every shrub is a kit plant, as are the trees and the understory; every rock a piece.
        assert!(payload.plants.len() >= shrubs);
        assert_eq!(payload.rocks.len(), rocks);
    }
}
