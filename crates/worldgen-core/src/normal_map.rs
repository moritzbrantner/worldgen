//! Object-space normal maps of the drawn ground (#158): a coarse level of detail keeps the
//! shading of the full-resolution heights for one texture read a pixel. Terrain is never
//! rotated, so the map holds world (Y-up) normals, which render-engine reads as an object-space
//! map (`NormalMapSpace::Object`) under the textured ground's layers.
//!
//! The technique is the standard one for heightfield LOD (Losasso & Hoppe 2004, "Geometry
//! Clipmaps", §5.2: a normal map per level from the finer heights; Unreal's and Unity's terrain
//! "base normal map"): heights on a lattice one texel apart, one texel beyond the extent on every
//! side, and central differences between neighbouring texels.
//!
//! Texel centres lie on the lattice (`origin + i · texel`), corners included, so two maps that
//! share a border sample the same normals along it and neighbouring chunks meet without a seam.
//! A mesh reads the map at [`NormalMap::uv`].

/// The texel of a chunk's map, metres (#158): about the source heights' detail.
pub const CHUNK_NORMAL_TEXEL: f32 = 1.0;

/// The far terrain's texels per lattice step of its level (#158): a level `2^k` times coarser
/// takes a map `2^k` times coarser, so every level's map has the same texels. Two halve the
/// mesh's spacing (16 m beside the streamed ring) for about 15 ms a rebuilt far terrain
/// natively; four cost about 60 ms.
pub const FAR_NORMAL_TEXELS_PER_STEP: u32 = 2;

/// An object-space normal map over an axis-aligned rectangle of the ground.
#[derive(Debug, Clone, PartialEq)]
pub struct NormalMap {
    /// The world x and z of texel `(0, 0)`'s centre.
    pub origin: [f32; 2],
    /// Metres between neighbouring texel centres.
    pub texel: f32,
    /// Texels along x and z.
    pub size: [u32; 2],
    /// RGBA8 a texel, rows along x, then z: `n · 0.5 + 0.5` with the alpha 255. Glsl/WGSL's
    /// `rgb · 2 − 1` reads it back.
    pub rgba: Vec<u8>,
}

impl NormalMap {
    /// The map over `extent` metres (x, z) from `origin` at `texel` metres, from `height`, the
    /// ground's height at a world x and z. The extent is rounded up to whole texels.
    pub fn bake(
        origin: [f32; 2],
        extent: [f32; 2],
        texel: f32,
        mut height: impl FnMut(f32, f32) -> f32,
    ) -> Self {
        assert!(texel > 0.0, "a normal map's texel must be positive");
        let size = extent.map(|e| (e / texel).ceil().max(1.0) as u32 + 1);
        // Heights one texel beyond every side: `(w + 2) × (h + 2)`.
        let [w, h] = size.map(|s| s as usize + 2);
        let mut heights = Vec::with_capacity(w * h);
        for row in 0..h {
            let z = origin[1] + (row as f32 - 1.0) * texel;
            for column in 0..w {
                let x = origin[0] + (column as f32 - 1.0) * texel;
                heights.push(height(x, z));
            }
        }
        let mut rgba = Vec::with_capacity(size[0] as usize * size[1] as usize * 4);
        for row in 1..h - 1 {
            for column in 1..w - 1 {
                let at = |c: usize, r: usize| heights[r * w + c];
                let gx = (at(column + 1, row) - at(column - 1, row)) / (2.0 * texel);
                let gz = (at(column, row + 1) - at(column, row - 1)) / (2.0 * texel);
                rgba.extend_from_slice(&encode([-gx, 1.0, -gz]));
            }
        }
        Self {
            origin,
            texel,
            size,
            rgba,
        }
    }

    /// Where the map lies, as floats for a hand-over beside its bytes (to the page's
    /// composition): origin x and z, texel, width and height.
    pub fn frame(&self) -> [f32; 5] {
        [
            self.origin[0],
            self.origin[1],
            self.texel,
            self.size[0] as f32,
            self.size[1] as f32,
        ]
    }

    /// A map handed over as its [`Self::frame`] and its bytes; `None` for none (empty bytes) or
    /// for a frame the bytes do not fill.
    pub fn from_frame(frame: &[f32], rgba: Vec<u8>) -> Option<Self> {
        let &[x, z, texel, width, height] = frame else {
            return None;
        };
        let size = [width as u32, height as u32];
        let fits = size[0] > 0
            && size[1] > 0
            && texel > 0.0
            && rgba.len() == size[0] as usize * size[1] as usize * 4;
        fits.then_some(Self {
            origin: [x, z],
            texel,
            size,
            rgba,
        })
    }

    /// The map read at world `(x, z)`: texel centres on the lattice, so the extent's corners
    /// read the corner texels' centres.
    pub fn uv(&self, x: f32, z: f32) -> [f32; 2] {
        let axis = |value: f32, axis: usize| {
            let texels = self.size[axis] as f32;
            ((value - self.origin[axis]) / self.texel + 0.5) / texels
        };
        [axis(x, 0), axis(z, 1)]
    }

    /// The unit normal of texel `(column, row)`, decoded.
    pub fn normal(&self, column: u32, row: u32) -> [f32; 3] {
        let at = (row as usize * self.size[0] as usize + column as usize) * 4;
        let n = [0, 1, 2].map(|c| f32::from(self.rgba[at + c]) / 255.0 * 2.0 - 1.0);
        normalize(n)
    }

    /// Bytes of level 0.
    pub fn bytes(&self) -> usize {
        self.rgba.len()
    }

    /// The mip chain after level 0, each level half the previous one's size (rounded down, at
    /// least 1), each texel the renormalised mean of the up to four texels it covers: what a
    /// renderer that does not build mipmaps uploads beside [`Self::rgba`].
    pub fn mips(&self) -> Vec<Vec<u8>> {
        let mut levels = Vec::new();
        let mut size = self.size;
        let mut level = self.rgba.clone();
        while size[0] > 1 || size[1] > 1 {
            let next = size.map(|s| (s / 2).max(1));
            let mut down = Vec::with_capacity(next[0] as usize * next[1] as usize * 4);
            for row in 0..next[1] {
                for column in 0..next[0] {
                    let mut sum = [0.0f32; 3];
                    for (dc, dr) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                        let c = (column * 2 + dc).min(size[0] - 1);
                        let r = (row * 2 + dr).min(size[1] - 1);
                        let at = (r as usize * size[0] as usize + c as usize) * 4;
                        for (channel, total) in sum.iter_mut().enumerate() {
                            *total += f32::from(level[at + channel]) / 255.0 * 2.0 - 1.0;
                        }
                    }
                    down.extend_from_slice(&encode(sum));
                }
            }
            levels.push(down.clone());
            level = down;
            size = next;
        }
        levels
    }
}

fn normalize([x, y, z]: [f32; 3]) -> [f32; 3] {
    let length = (x * x + y * y + z * z).sqrt();
    if length > 0.0 {
        [x / length, y / length, z / length]
    } else {
        [0.0, 1.0, 0.0]
    }
}

/// A normal as RGBA8, normalised first.
fn encode(normal: [f32; 3]) -> [u8; 4] {
    let [x, y, z] = normalize(normal).map(|v| ((v * 0.5 + 0.5) * 255.0).round() as u8);
    [x, y, z, 255]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plane_bakes_its_normal_everywhere_and_in_every_mip() {
        // z = 0.5 x: normal (-0.5, 1, 0) normalised.
        let map = NormalMap::bake([10.0, -4.0], [8.0, 8.0], 1.0, |x, _| 0.5 * x);
        assert_eq!(map.size, [9, 9]);
        assert_eq!(map.bytes(), 9 * 9 * 4);
        let expected = normalize([-0.5, 1.0, 0.0]);
        for row in 0..9 {
            for column in 0..9 {
                let n = map.normal(column, row);
                for axis in 0..3 {
                    assert!((n[axis] - expected[axis]).abs() < 0.01, "{n:?}");
                }
            }
        }
        let mips = map.mips();
        assert_eq!(
            mips.iter().map(Vec::len).collect::<Vec<_>>(),
            [4 * 4 * 4, 2 * 2 * 4, 4]
        );
        for level in &mips {
            for texel in level.chunks_exact(4) {
                for (mip, base) in texel.iter().zip(&map.rgba[..4]) {
                    assert!(mip.abs_diff(*base) <= 1, "{texel:?}");
                }
            }
        }
    }

    #[test]
    fn neighbouring_maps_share_their_border_texels() {
        let ground = |x: f32, z: f32| (x * 0.3).sin() * 4.0 + (z * 0.2).cos() * 3.0;
        let west = NormalMap::bake([0.0, 0.0], [16.0, 16.0], 1.0, ground);
        let east = NormalMap::bake([16.0, 0.0], [16.0, 16.0], 1.0, ground);
        for row in 0..17 {
            assert_eq!(west.normal(16, row), east.normal(0, row));
        }
        // The border reads its texels' centres.
        assert_eq!(west.uv(0.0, 16.0), [0.5 / 17.0, 16.5 / 17.0]);
        assert_eq!(east.uv(16.0, 0.0), [0.5 / 17.0, 0.5 / 17.0]);
    }

    /// A coarse chunk's map carries the shading of the heights a 1 m lattice draws: at each of
    /// its texels the normal of that lattice's vertex, and neighbouring chunks meet without a
    /// seam. A chunk asked for none has none.
    #[test]
    fn a_coarse_chunks_map_shades_like_the_source_lattice() {
        use crate::{ChunkConfig, ChunkCoord, TerrainSurface, WorldConfig};
        let surface = TerrainSurface::new(WorldConfig::from_seed_text("green hills"));
        let coord = ChunkCoord::new(2, -1);
        let coarse = ChunkConfig::new(64.0, 8).unwrap();
        let chunk = surface
            .generate_chunk_mapped(coord, coarse, Some(CHUNK_NORMAL_TEXEL))
            .unwrap();
        let map = chunk.normal_map.as_ref().expect("a coarse chunk's map");
        assert_eq!(map.size, [65, 65]);
        assert_eq!(map.origin, [96.0, -96.0]);
        assert!(
            surface
                .generate_chunk(coord, coarse)
                .unwrap()
                .normal_map
                .is_none()
        );

        let fine = surface
            .generate_chunk(coord, ChunkConfig::new(64.0, 64).unwrap())
            .unwrap();
        let (mut worst, mut total) = (0.0f32, 0.0f32);
        for row in 0..65u32 {
            for column in 0..65u32 {
                let vertex = (row * 65 + column) as usize * 3;
                let source = &fine.normals[vertex..vertex + 3];
                let baked = map.normal(column, row);
                let cos = (0..3).map(|a| source[a] * baked[a]).sum::<f32>();
                let degrees = cos.clamp(-1.0, 1.0).acos().to_degrees();
                worst = worst.max(degrees);
                total += degrees;
            }
        }
        let mean = total / (65.0 * 65.0);
        assert!(mean < 1.5 && worst < 15.0, "mean {mean}°, worst {worst}°");

        let east = surface
            .generate_chunk_mapped(ChunkCoord::new(3, -1), coarse, Some(CHUNK_NORMAL_TEXEL))
            .unwrap()
            .normal_map
            .unwrap();
        for row in 0..65 {
            assert_eq!(map.normal(64, row), east.normal(0, row));
        }
    }

    #[test]
    fn handed_over_bytes_rebuild_the_map() {
        let map = NormalMap::bake([-32.0, 32.0], [64.0, 64.0], 1.0, |x, z| x * z * 0.01);
        let back = NormalMap::from_frame(&map.frame(), map.rgba.clone()).unwrap();
        assert_eq!(back, map);
        assert_eq!(NormalMap::from_frame(&map.frame(), vec![0; 12]), None);
        assert_eq!(NormalMap::from_frame(&map.frame(), Vec::new()), None);
        assert_eq!(NormalMap::from_frame(&[], Vec::new()), None);
    }
}
