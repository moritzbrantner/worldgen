use std::{collections::BTreeMap, fmt};

use physics_engine::{
    BodyId,
    approximate::{
        Body as ProbeBody, Config as ProbeConfig, Error as ProbePhysicsError, Shape as ProbeShape,
        Vector as ProbeVector, World as ProbeWorld,
    },
};
use serde::Serialize;

const TERRAIN_COLUMNS_PER_SIDE: u32 = 8;
const COLUMN_HALF_HEIGHT: f64 = 4.0;
const DYNAMIC_BODY_COUNT: u32 = 48;
const DYNAMIC_BODY_ID_START: u64 = 1;
const FIXED_BODY_ID_START: u64 = 1_000_000;
const RESET_STEPS: u32 = 300;
const TIMESTEP_SECONDS: f64 = 1.0 / 60.0;

#[derive(Debug)]
pub enum ProbeError {
    InvalidResolution,
    InvalidPositionsLength { expected: usize, actual: usize },
    NonFinitePosition,
    InvalidColumnExtents,
    BodyIdExhausted,
    Physics(ProbePhysicsError),
}

impl fmt::Display for ProbeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidResolution => {
                formatter.write_str("physics probe resolution must be greater than zero")
            }
            Self::InvalidPositionsLength { expected, actual } => write!(
                formatter,
                "physics probe expected {expected} position scalars, got {actual}"
            ),
            Self::NonFinitePosition => {
                formatter.write_str("physics probe terrain positions must be finite")
            }
            Self::InvalidColumnExtents => {
                formatter.write_str("physics probe terrain column extents must be positive")
            }
            Self::BodyIdExhausted => {
                formatter.write_str("physics probe exhausted body identifiers")
            }
            Self::Physics(error) => write!(formatter, "{error}"),
        }
    }
}

impl std::error::Error for ProbeError {}

impl From<ProbePhysicsError> for ProbeError {
    fn from(error: ProbePhysicsError) -> Self {
        Self::Physics(error)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProbeDiagnostics {
    pub step_index: u32,
    pub active_chunks: u32,
    pub fixed_bodies: u32,
    pub dynamic_bodies: u32,
    pub sleeping_bodies: u32,
    pub pair_tests: u32,
    pub narrow_tests: u32,
    pub contact_points: u32,
    pub integrated_bodies: u32,
    pub swept_contacts: u32,
}

pub struct PhysicsProbe {
    world: ProbeWorld,
    chunks: BTreeMap<(i32, i32), Vec<BodyId>>,
    next_fixed_body_id: u64,
    focus: ProbeVector,
    step_index: u32,
    steps_since_reset: u32,
}

impl PhysicsProbe {
    pub fn new() -> Result<Self, ProbeError> {
        let mut config = ProbeConfig::default();
        config.gravity = ProbeVector(0.0, -24.0, 0.0);
        config.substeps = 2;
        config.velocity_iterations = 6;
        config.fixed_position_iterations = 1;
        config.sleep_speed = 0.15;
        config.sleep_seconds = 0.75;

        Ok(Self {
            world: ProbeWorld::new(config)?,
            chunks: BTreeMap::new(),
            next_fixed_body_id: FIXED_BODY_ID_START,
            focus: ProbeVector::ZERO,
            step_index: 0,
            steps_since_reset: 0,
        })
    }

    pub fn replace_chunk(
        &mut self,
        chunk_x: i32,
        chunk_z: i32,
        resolution: u32,
        positions: &[f32],
    ) -> Result<(), ProbeError> {
        let (bodies, next_body_id) =
            terrain_column_bodies(resolution, positions, self.next_fixed_body_id)?;

        self.remove_chunk(chunk_x, chunk_z);
        let ids = bodies.iter().map(|body| body.id).collect::<Vec<_>>();
        for body in bodies {
            self.world.add_body(body)?;
        }
        self.chunks.insert((chunk_x, chunk_z), ids);
        self.next_fixed_body_id = next_body_id;
        Ok(())
    }

    pub fn remove_chunk(&mut self, chunk_x: i32, chunk_z: i32) {
        if let Some(ids) = self.chunks.remove(&(chunk_x, chunk_z)) {
            for id in ids {
                self.world.remove_body(id);
            }
        }
    }

    pub fn recenter(&mut self, focus: [f64; 3]) -> Result<(), ProbeError> {
        if focus.iter().any(|value| !value.is_finite()) {
            return Err(ProbeError::NonFinitePosition);
        }
        self.focus = ProbeVector(focus[0], focus[1], focus[2]);
        self.reset_dynamic_bodies()?;
        Ok(())
    }

    pub fn step(&mut self) -> Result<ProbeDiagnostics, ProbeError> {
        if self.steps_since_reset >= RESET_STEPS {
            self.reset_dynamic_bodies()?;
        }

        let report = self.world.step(TIMESTEP_SECONDS)?;
        self.step_index = self.step_index.saturating_add(1);
        self.steps_since_reset = self.steps_since_reset.saturating_add(1);

        let fixed_bodies = self.chunks.values().map(Vec::len).sum::<usize>();
        let dynamic_bodies = self.world.bodies().filter(|body| body.mass > 0.0).count();
        let sleeping_bodies = self
            .world
            .bodies()
            .filter(|body| body.mass > 0.0 && body.is_sleeping())
            .count();

        Ok(ProbeDiagnostics {
            step_index: self.step_index,
            active_chunks: usize_to_u32(self.chunks.len()),
            fixed_bodies: usize_to_u32(fixed_bodies),
            dynamic_bodies: usize_to_u32(dynamic_bodies),
            sleeping_bodies: usize_to_u32(sleeping_bodies),
            pair_tests: u64_to_u32(report.pair_tests),
            narrow_tests: u64_to_u32(report.narrow_tests),
            contact_points: u64_to_u32(report.contact_points),
            integrated_bodies: u64_to_u32(report.integrated_bodies),
            swept_contacts: u64_to_u32(report.swept_contacts),
        })
    }

    fn reset_dynamic_bodies(&mut self) -> Result<(), ProbePhysicsError> {
        for offset in 0..DYNAMIC_BODY_COUNT {
            self.world
                .remove_body(BodyId(DYNAMIC_BODY_ID_START + u64::from(offset)));
        }

        for offset in 0..DYNAMIC_BODY_COUNT {
            let id = BodyId(DYNAMIC_BODY_ID_START + u64::from(offset));
            let column = f64::from(offset % 8);
            let row = f64::from(offset / 8);
            let shape = match offset % 4 {
                0 => ProbeShape::Box(ProbeVector(0.45, 0.45, 0.45)),
                1 => ProbeShape::Sphere(0.45),
                2 => ProbeShape::capsule(0.35, 0.35),
                _ => ProbeShape::wedge(ProbeVector(0.5, 0.4, 0.5)),
            };
            let mut body = ProbeBody::new(
                id,
                shape,
                ProbeVector(
                    self.focus.0 + (column - 3.5) * 1.35,
                    self.focus.1 + 6.0 + f64::from(offset % 3) * 1.1,
                    self.focus.2 + (row - 2.5) * 1.35,
                ),
                1.0,
            );
            body.velocity = ProbeVector(
                match offset % 4 {
                    0 => 3.5,
                    1 => -3.5,
                    _ => 0.0,
                },
                0.0,
                match offset % 4 {
                    2 => 2.5,
                    3 => -2.5,
                    _ => 0.0,
                },
            );
            body.rotation_locked = matches!(shape, ProbeShape::Wedge(_));
            body.friction = 0.7;
            body.restitution = 0.08;
            body.ccd = true;
            self.world.add_body(body)?;
        }
        self.steps_since_reset = 0;
        Ok(())
    }
}

fn terrain_column_bodies(
    resolution: u32,
    positions: &[f32],
    start_body_id: u64,
) -> Result<(Vec<ProbeBody>, u64), ProbeError> {
    if resolution == 0 {
        return Err(ProbeError::InvalidResolution);
    }

    let vertices_per_side = resolution as usize + 1;
    let expected = vertices_per_side
        .checked_mul(vertices_per_side)
        .and_then(|value| value.checked_mul(3))
        .ok_or(ProbeError::InvalidResolution)?;
    if positions.len() != expected {
        return Err(ProbeError::InvalidPositionsLength {
            expected,
            actual: positions.len(),
        });
    }
    if positions.iter().any(|value| !value.is_finite()) {
        return Err(ProbeError::NonFinitePosition);
    }

    let stride = resolution.div_ceil(TERRAIN_COLUMNS_PER_SIDE).max(1);
    let mut bodies = Vec::new();
    let mut next_body_id = start_body_id;
    let mut row = 0;
    while row < resolution {
        let end_row = row.saturating_add(stride).min(resolution);
        let mut column = 0;
        while column < resolution {
            let end_column = column.saturating_add(stride).min(resolution);
            let p00 = terrain_vertex(positions, vertices_per_side, row, column);
            let p10 = terrain_vertex(positions, vertices_per_side, row, end_column);
            let p01 = terrain_vertex(positions, vertices_per_side, end_row, column);
            let p11 = terrain_vertex(positions, vertices_per_side, end_row, end_column);
            let half_x = (p11.0 - p00.0).abs() * 0.5;
            let half_z = (p11.2 - p00.2).abs() * 0.5;
            if half_x <= 1.0e-6 || half_z <= 1.0e-6 {
                return Err(ProbeError::InvalidColumnExtents);
            }
            let surface_y = (p00.1 + p10.1 + p01.1 + p11.1) * 0.25;
            let id = BodyId(next_body_id);
            next_body_id = next_body_id
                .checked_add(1)
                .ok_or(ProbeError::BodyIdExhausted)?;
            let mut body = ProbeBody::new(
                id,
                ProbeShape::Box(ProbeVector(half_x, COLUMN_HALF_HEIGHT, half_z)),
                ProbeVector(
                    (p00.0 + p11.0) * 0.5,
                    surface_y - COLUMN_HALF_HEIGHT,
                    (p00.2 + p11.2) * 0.5,
                ),
                0.0,
            );
            body.rotation_locked = true;
            body.friction = 0.9;
            bodies.push(body);
            column = end_column;
        }
        row = end_row;
    }

    Ok((bodies, next_body_id))
}

fn terrain_vertex(
    positions: &[f32],
    vertices_per_side: usize,
    row: u32,
    column: u32,
) -> (f64, f64, f64) {
    let index = (row as usize * vertices_per_side + column as usize) * 3;
    (
        f64::from(positions[index]),
        f64::from(positions[index + 1]),
        f64::from(positions[index + 2]),
    )
}

fn usize_to_u32(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

fn u64_to_u32(value: u64) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn generated_chunk() -> worldgen_core::ChunkSnapshot {
        worldgen_core::generate_chunk(
            worldgen_core::WorldConfig::new(42),
            worldgen_core::ChunkCoord::ORIGIN,
            worldgen_core::ChunkConfig::new(64.0, 32).expect("valid test chunk"),
        )
        .expect("generated test chunk")
    }

    #[test]
    fn terrain_probe_builds_bounded_column_count() {
        let chunk = generated_chunk();
        let (bodies, next_id) =
            terrain_column_bodies(chunk.config.resolution, &chunk.positions, 10)
                .expect("valid probe terrain");

        assert_eq!(bodies.len(), 64);
        assert_eq!(next_id, 74);
        assert!(bodies.iter().all(|body| body.mass == 0.0));
    }

    #[test]
    fn terrain_probe_caps_columns_for_non_multiple_resolutions() {
        for resolution in [1, 7, 9, 15, 17, 33] {
            let chunk = worldgen_core::generate_chunk(
                worldgen_core::WorldConfig::new(42),
                worldgen_core::ChunkCoord::ORIGIN,
                worldgen_core::ChunkConfig::new(64.0, resolution).expect("valid test chunk"),
            )
            .expect("generated test chunk");
            let (bodies, _) = terrain_column_bodies(resolution, &chunk.positions, 1)
                .expect("valid terrain columns");
            let per_side = TERRAIN_COLUMNS_PER_SIDE.min(resolution) as usize;
            assert!(
                bodies.len() <= per_side * per_side,
                "resolution {resolution} produced {} columns",
                bodies.len()
            );
        }
    }

    #[test]
    fn terrain_probe_geometry_is_deterministic() {
        let chunk = generated_chunk();
        let left = terrain_column_bodies(chunk.config.resolution, &chunk.positions, 100)
            .expect("valid probe terrain");
        let right = terrain_column_bodies(chunk.config.resolution, &chunk.positions, 100)
            .expect("valid probe terrain");

        assert_eq!(left, right);
    }

    #[test]
    fn probe_runs_bounded_generated_world_workload() {
        let chunk = generated_chunk();
        let mut probe = PhysicsProbe::new().expect("valid probe");
        probe
            .replace_chunk(
                chunk.coord.x,
                chunk.coord.z,
                chunk.config.resolution,
                &chunk.positions,
            )
            .expect("valid chunk");
        probe.recenter([0.0, 24.0, 0.0]).expect("valid probe focus");

        let report = probe.step().expect("probe step");

        assert_eq!(report.active_chunks, 1);
        assert_eq!(report.fixed_bodies, 64);
        assert_eq!(report.dynamic_bodies, 48);
        assert!(report.pair_tests > 0);
    }
}
