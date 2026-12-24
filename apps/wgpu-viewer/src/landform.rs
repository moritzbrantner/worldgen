//! Map an authored height grid to the world's upland. The kit reader owns
//! transforms and decoding. The surface owns the taper, carving and normals.
use render_engine_kits::{Dir, Kit};
use std::path::PathBuf;
use worldgen_core::{TerrainSurface, WorldConfig};

#[derive(Debug)]
pub struct Placement {
    pub kit: PathBuf,
    pub center: [f32; 2],
    pub scale: f32,
}

impl Placement {
    pub fn surface(&self, world: WorldConfig) -> Result<TerrainSurface, String> {
        let kit = Kit::open(Dir(self.kit.clone())).map_err(|e| e.to_string())?;
        let variant = kit
            .lod_chain("terrain")
            .and_then(|chain| chain.levels.first().map(|l| l.variant.clone()))
            .unwrap_or_else(|| "mesh".into());
        let scene = kit.scene("terrain", &variant).map_err(|e| e.to_string())?;
        let (lo, hi) = scene.bounds().ok_or("empty terrain mesh")?;
        let span = hi - lo;
        if !span.is_finite() || span.min_element() <= 0. {
            return Err("expected terrain with nonzero relief".into());
        }
        let mut points: Vec<_> = scene
            .parts
            .iter()
            .flat_map(|part| part.mesh.positions.iter().copied())
            .collect();
        if !points.iter().all(|p| p.is_finite()) {
            return Err("non-finite terrain point".into());
        }
        points.sort_unstable_by(|a, b| a.z.total_cmp(&b.z).then(a.x.total_cmp(&b.x)));
        points.dedup();
        let columns = points.iter().take_while(|p| p.z == lo.z).count();
        if columns < 2 || points.len() / columns < 2 || !points.len().is_multiple_of(columns) {
            return Err("terrain must be a complete regular height grid".into());
        }
        let rows = points.len() / columns;
        let mut elevations = Vec::with_capacity(points.len());
        for (i, p) in points.iter().enumerate() {
            let x = (p.x - lo.x) / span.x * (columns - 1) as f32;
            let z = (p.z - lo.z) / span.z * (rows - 1) as f32;
            if (x - (i % columns) as f32).abs() > 0.001 || (z - (i / columns) as f32).abs() > 0.001
            {
                return Err("terrain must be a regular XZ height grid".into());
            }
            elevations.push((p.y - lo.y) * self.scale);
        }
        TerrainSurface::new(world)
            .with_landform(
                self.center,
                [span.x * self.scale, span.z * self.scale],
                columns,
                &elevations,
            )
            .map_err(str::to_owned)
    }
}

pub fn surface(world: WorldConfig, placement: Option<&Placement>) -> TerrainSurface {
    placement.map_or_else(
        || TerrainSurface::new(world),
        |p| {
            p.surface(world)
                .unwrap_or_else(|e| crate::options::usage(&format!("--landform: {e}")))
        },
    )
}
