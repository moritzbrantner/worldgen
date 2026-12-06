//! CPU-side chunk meshes in the viewer's vertex layout, built on the
//! generation threads so the main thread only creates GPU buffers.

use bytemuck::{Pod, Zeroable};
use glam::Vec3;
use worldgen_core::{ChunkSnapshot, ValleyDetailMesh};

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub color: [f32; 3],
}

/// One chunk's renderable mesh with its world-space bounds.
#[derive(Debug, Default)]
pub struct MeshData {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub min: Vec3,
    pub max: Vec3,
    /// Triangles added by [`MeshData::add_skirts`]; not source geometry.
    pub skirt_triangles: u32,
}

impl MeshData {
    pub fn from_chunk(chunk: &ChunkSnapshot) -> Self {
        Self::from_channels(
            &chunk.positions,
            &chunk.normals,
            &chunk.colors,
            chunk.indices.clone(),
        )
    }

    pub fn from_valley(mesh: ValleyDetailMesh) -> Self {
        Self::from_channels(&mesh.positions, &mesh.normals, &mesh.colors, mesh.indices)
    }

    fn from_channels(
        positions: &[f32],
        normals: &[f32],
        colors: &[f32],
        indices: Vec<u32>,
    ) -> Self {
        let vertices: Vec<Vertex> = positions
            .as_chunks::<3>()
            .0
            .iter()
            .zip(normals.as_chunks::<3>().0)
            .zip(colors.as_chunks::<3>().0)
            .map(|((position, normal), color)| Vertex {
                position: *position,
                normal: *normal,
                color: *color,
            })
            .collect();
        let (min, max) = bounds(&vertices);
        Self {
            vertices,
            indices,
            min,
            max,
            skirt_triangles: 0,
        }
    }

    pub fn triangles(&self) -> u64 {
        (self.indices.len() / 3) as u64
    }

    pub fn is_empty(&self) -> bool {
        self.indices.is_empty()
    }

    /// Hangs a vertical skirt of `depth` metres under the four borders of a
    /// row-major `(resolution + 1)^2` vertex grid. Neighbouring chunks of
    /// different LOD share every coarse border vertex but not the finer
    /// side's in-between ones; the skirt covers the T-junction slivers.
    pub fn add_skirts(&mut self, resolution: u32, depth: f32) {
        let side = resolution + 1;
        if self.vertices.len() != (side * side) as usize {
            return;
        }
        let edges: [Vec<u32>; 4] = [
            (0..side).collect(),
            (0..side).map(|column| resolution * side + column).collect(),
            (0..side).map(|row| row * side).collect(),
            (0..side).map(|row| row * side + resolution).collect(),
        ];
        let before = self.indices.len();
        for edge in edges {
            let first_lowered = self.vertices.len() as u32;
            for &index in &edge {
                let mut vertex = self.vertices[index as usize];
                vertex.position[1] -= depth;
                self.vertices.push(vertex);
            }
            for (offset, pair) in edge.windows(2).enumerate() {
                let lowered = first_lowered + offset as u32;
                self.indices.extend_from_slice(&[
                    pair[0],
                    lowered,
                    pair[1],
                    pair[1],
                    lowered,
                    lowered + 1,
                ]);
            }
        }
        self.skirt_triangles += ((self.indices.len() - before) / 3) as u32;
        self.min.y -= depth;
    }
}

fn bounds(vertices: &[Vertex]) -> (Vec3, Vec3) {
    vertices.iter().fold(
        (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)),
        |(min, max), vertex| {
            let position = Vec3::from_array(vertex.position);
            (min.min(position), max.max(position))
        },
    )
}

#[cfg(test)]
mod tests {
    use worldgen_core::{ChunkConfig, ChunkCoord, WorldConfig, generate_valley_detail};

    use super::*;

    #[test]
    fn valley_detail_keeps_its_triangles_and_bounds() {
        let world = WorldConfig::from_seed_text("geological valley");
        let config = ChunkConfig::new(ChunkConfig::DEMO.size, 12).unwrap();
        let detail = generate_valley_detail(world, ChunkCoord::new(-1, 0), config).unwrap();
        let triangles = detail.triangle_count() as u64;
        let mesh = MeshData::from_valley(detail);

        assert_eq!(mesh.triangles(), triangles);
        assert_eq!(mesh.vertices.len(), 13 * 13);
        assert!(mesh.min.cmple(mesh.max).all());
        assert!(mesh.max.x - mesh.min.x >= ChunkConfig::DEMO.size);
    }

    #[test]
    fn skirts_add_two_triangles_per_border_segment_below_the_border() {
        let world = WorldConfig::from_seed_text("geological valley");
        let config = ChunkConfig::new(ChunkConfig::DEMO.size, 6).unwrap();
        let mut mesh = MeshData::from_valley(
            generate_valley_detail(world, ChunkCoord::ORIGIN, config).unwrap(),
        );
        let source = mesh.triangles();
        let lowest = mesh.min.y;
        mesh.add_skirts(6, 5.0);

        assert_eq!(mesh.triangles(), source + 4 * 6 * 2);
        assert_eq!(u64::from(mesh.skirt_triangles), 4 * 6 * 2);
        assert_eq!(mesh.vertices.len(), 7 * 7 + 4 * 7);
        assert_eq!(mesh.min.y, lowest - 5.0);
        // The first skirt vertex hangs under the grid's first vertex.
        let corner = mesh.vertices[0].position;
        let lowered = mesh.vertices[49].position;
        assert_eq!([lowered[0], lowered[1] + 5.0, lowered[2]], corner);
    }
}
