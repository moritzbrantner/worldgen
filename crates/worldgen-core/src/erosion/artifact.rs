//! Read a whole-window eroded surface without evaluating the erosion passes.
use serde::Deserialize;

use super::{
    ERODED_FORMAT, ERODED_VERSION, EROSION_REVISION, ErodedTerrain, ErosionSource, InputSurface,
    Shape, accumulate, area_u32, outlet_mask, route,
};
use crate::{AmplifiedTerrain, SampleLattice};

/// The part of an erosion header required to consume its raster bands.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ErodedArtifactHeader {
    format: String,
    version: u32,
    revision: u32,
    surface: InputSurface,
    source: ErosionSource,
    height_unit: String,
    lattice: SampleLattice,
    digest: String,
    body_bytes: usize,
}

/// A length- and digest-checked view of the existing eroded candidate format.
pub struct ErodedArtifact<'a> {
    header: &'a ErodedArtifactHeader,
    body: &'a [u8],
    digest: u64,
    step_mm: u64,
}

impl<'a> ErodedArtifact<'a> {
    /// The caller pins the body digest of the upstream candidate it requested.
    pub fn open(
        header: &'a ErodedArtifactHeader,
        body: &'a [u8],
        expected: &str,
    ) -> Result<Self, String> {
        let lattice = header.lattice;
        let size = (lattice.columns as usize)
            .checked_mul(lattice.rows as usize)
            .filter(|&n| n <= u32::MAX as usize)
            .and_then(|n| n.checked_mul(10));
        let step_mm = u64::try_from(lattice.step)
            .ok()
            .and_then(|cm| cm.checked_mul(10))
            .filter(|&mm| mm > 0)
            .ok_or("invalid terrain spacing")?;
        if header.format != ERODED_FORMAT
            || header.version != ERODED_VERSION
            || header.revision != EROSION_REVISION
            || header.height_unit != "mm"
            || lattice.columns < 3
            || lattice.rows < 3
            || size != Some(body.len())
            || header.body_bytes != body.len()
            || header.digest != expected
        {
            return Err("stale or incompatible eroded terrain".into());
        }
        let digest = ErodedTerrain::artifact_digest(lattice, body);
        if format!("{digest:016x}") != expected {
            return Err("eroded terrain body digest mismatch".into());
        }
        Ok(Self {
            header,
            body,
            digest,
            step_mm,
        })
    }

    pub fn lattice(&self) -> SampleLattice {
        self.header.lattice
    }
    pub fn step_mm(&self) -> u64 {
        self.step_mm
    }

    /// Row-major signed millimetres, little endian.
    pub fn height_bytes(&self) -> &[u8] {
        &self.body[..4 * self.lattice().len()]
    }
    pub fn classes(&self) -> &[u8] {
        let n = self.lattice().len();
        &self.body[4 * n..5 * n]
    }
    pub fn surface(&self) -> InputSurface {
        self.header.surface
    }
    pub fn digest(&self) -> u64 {
        self.digest
    }

    /// Check the model inputs separately from the downstream caller's pin on the output bytes.
    pub fn matches_terrain(&self, terrain: &AmplifiedTerrain) -> bool {
        let source = &self.header.source;
        self.lattice() == terrain.lattice()
            && source.fixture_fingerprint == terrain.geography().source_fingerprint()
            && source.content_revision == terrain.geography().content_revision()
            && source.amplified_fingerprint == format!("{:016x}", terrain.fingerprint())
    }

    /// The stored square-metre band rounds and saturates. Repeat only final routing
    /// and accumulation to recover the exact continuous field used by ecology.
    pub fn drainage_area(&self) -> Result<Vec<f64>, String> {
        let lattice = self.lattice();
        let shape = Shape::from(lattice);
        let metres = self
            .height_bytes()
            .chunks_exact(4)
            .map(|b| f64::from(i32::from_le_bytes(b.try_into().unwrap())) / 1000.0)
            .collect::<Vec<_>>();
        let outlets = outlet_mask(self.classes());
        let routing = route(&metres, &outlets, shape);
        let area = accumulate(&routing, shape.step * shape.step);
        let n = lattice.len();
        if routing.direction != self.body[5 * n..6 * n]
            || area
                .iter()
                .zip(self.body[6 * n..].chunks_exact(4))
                .any(|(&a, b)| area_u32(a).to_le_bytes() != b)
        {
            return Err("stored drainage disagrees with the final surface and outlet mask".into());
        }
        Ok(area)
    }
}
