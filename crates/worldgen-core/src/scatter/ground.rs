//! The final surface the scatter stands on, cut from the eroded candidate or the amplified grid.

use serde::{Deserialize, Serialize};

use crate::{AmplifiedGrid, EROSION_WATER, ErodedArtifact, ErodedTerrain, SampleLattice};

/// Which final surface the scatter stands on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GroundSource {
    /// The eroded candidate (`worldgen.eroded-terrain`) of the amplified terrain.
    ErodedAmplified,
    /// The eroded unamplified baseline.
    ErodedUnamplified,
    /// The amplified grid without erosion: no drainage moisture.
    Amplified,
}

/// The final surface: heights, authored water and (when eroded) drainage.
#[derive(Debug, Clone, PartialEq)]
pub struct ScatterGround {
    pub source: GroundSource,
    pub lattice: SampleLattice,
    /// Millimetres, row-major.
    pub heights: Vec<i32>,
    pub water: Vec<bool>,
    /// Drainage area, square metres.
    pub drainage: Option<Vec<f64>>,
    /// Digest of the surface it was cut from.
    pub digest: u64,
}

impl ScatterGround {
    /// The eroded candidate's final surface, water and drainage.
    pub fn from_eroded(eroded: &ErodedTerrain) -> Self {
        Self::from_final_surface(
            eroded.surface,
            eroded.lattice,
            eroded.heights.clone(),
            &eroded.class,
            eroded.area.clone(),
            eroded.digest(),
        )
    }

    /// Recover the same ground from a persisted erosion bake, including fractional drainage.
    pub fn from_eroded_artifact(artifact: &ErodedArtifact<'_>) -> Result<Self, String> {
        let heights = artifact
            .height_bytes()
            .chunks_exact(4)
            .map(|b| i32::from_le_bytes(b.try_into().unwrap()))
            .collect();
        Ok(Self::from_final_surface(
            artifact.surface(),
            artifact.lattice(),
            heights,
            artifact.classes(),
            artifact.drainage_area()?,
            artifact.digest(),
        ))
    }

    fn from_final_surface(
        surface: crate::InputSurface,
        lattice: SampleLattice,
        heights: Vec<i32>,
        class: &[u8],
        area: Vec<f64>,
        digest: u64,
    ) -> Self {
        Self {
            source: match surface {
                crate::InputSurface::Amplified => GroundSource::ErodedAmplified,
                crate::InputSurface::Unamplified => GroundSource::ErodedUnamplified,
            },
            lattice,
            heights,
            water: class.iter().map(|c| c & EROSION_WATER != 0).collect(),
            drainage: Some(area),
            digest,
        }
    }

    /// The amplified grid, with the water mask of the erosion workbench's
    /// shared context (`ErosionWorkbench::class`) or none.
    pub fn from_amplified(grid: &AmplifiedGrid, water_class: Option<&[u8]>) -> Self {
        let water = match water_class {
            Some(class) => class.iter().map(|c| c & EROSION_WATER != 0).collect(),
            None => vec![false; grid.heights.len()],
        };
        Self {
            source: GroundSource::Amplified,
            lattice: grid.lattice,
            heights: grid.heights.clone(),
            water,
            drainage: None,
            digest: grid.digest(),
        }
    }
}
