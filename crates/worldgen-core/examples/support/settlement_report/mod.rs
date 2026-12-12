//! Register finished artifacts and embed their spatial data in an offline map.
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, OpenOptions},
    io::Write,
    path::Path,
};

use serde::Deserialize;
use serde_json::{Value, json};
use worldgen_core::{
    AmplifiedTerrain, EROSION_PROTECTED, EROSION_WATER, ErodedArtifact, GrassCoverage,
    GroundSource, InputSurface, Placement, SCATTER_FORMAT, SCATTER_REVISION, SCATTER_UNITS,
    SCATTER_VERSION, SampleLattice, ScatterCandidate, ScatterChecks, ScatterGuideSource,
    ScatterGuides, ScatterSource,
};

use super::{Result, Site, build_terrain, occupancy, read};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ScatterOutput {
    format: String,
    version: u32,
    revision: u32,
    source: ScatterSource,
    ground_lattice: SampleLattice,
    units: String,
    counts: BTreeMap<String, BTreeMap<String, usize>>,
    checks: ScatterChecks,
    digest: String,
    placements: Vec<Placement>,
}

impl ScatterOutput {
    fn verify(
        self,
        coverage: Vec<u8>,
        artifact: &ErodedArtifact<'_>,
        terrain: &AmplifiedTerrain,
        guides: &ScatterGuides,
    ) -> Result<ScatterCandidate> {
        let lattice = artifact.lattice();
        let source = &self.source;
        if self.format != SCATTER_FORMAT
            || self.version != SCATTER_VERSION
            || self.revision != SCATTER_REVISION
            || self.units != SCATTER_UNITS
            || self.ground_lattice != lattice
            || coverage.len() != lattice.len()
            || source.ground != GroundSource::ErodedAmplified
            || source.ground_digest != format!("{:016x}", artifact.digest())
            || source.fixture_fingerprint != guides.fingerprint()
            || source.guides_digest != format!("{:016x}", guides.digest())
            || source.amplified_fingerprint != format!("{:016x}", terrain.fingerprint())
        {
            return Err(
                "scatter format, lattice or source does not match the verified site".into(),
            );
        }
        let candidate = ScatterCandidate {
            placements: self.placements,
            grass: GrassCoverage { lattice, coverage },
            checks: self.checks,
        };
        if !candidate.checks.holds()
            || candidate.checks.placements != candidate.placements.len()
            || self.digest != format!("{:016x}", candidate.digest())
        {
            return Err("scatter digest or invariant checks failed".into());
        }
        let mut ids = BTreeSet::new();
        let mut counts = BTreeMap::<_, BTreeMap<_, usize>>::new();
        for p in &candidate.placements {
            let [x, _, z] = p.position;
            if !ids.insert(&p.id)
                || !(lattice.x(0)..lattice.x(i64::from(lattice.columns))).contains(&x)
                || !(lattice.z(0)..lattice.z(i64::from(lattice.rows))).contains(&z)
                || guides.on_settlement(x, z, i64::from(p.footprint))
            {
                return Err(format!("invalid scatter position or duplicate ID: {}", p.id).into());
            }
            *counts
                .entry(p.layer.clone())
                .or_default()
                .entry(p.species.clone())
                .or_default() += 1;
        }
        if counts != self.counts {
            return Err("scatter counts disagree with placements".into());
        }
        for (index, &value) in candidate.grass.coverage.iter().enumerate() {
            if value == 0 {
                continue;
            }
            let columns = lattice.columns as usize;
            if guides.on_settlement(
                lattice.x((index % columns) as i64),
                lattice.z((index / columns) as i64),
                0,
            ) {
                return Err("grass coverage intrudes into the verified site".into());
            }
        }
        Ok(candidate)
    }
}

pub(super) fn write(args: &super::InspectPaths<'_>) -> Result<()> {
    let fixture = fs::read(args.source)?;
    let terrain = build_terrain(
        serde_json::from_slice(&fixture)?,
        args.amplify,
        args.constraints,
    )?;
    let site: Site = read(args.guide)?;
    let parcels: Value = read(args.parcels)?;
    if site.parcel_result != parcels {
        return Err("parcel result differs from the site guide".into());
    }
    let directory = Path::new(args.input);
    let header = serde_json::from_slice(&fs::read(directory.join("eroded.json"))?)?;
    let body = fs::read(directory.join("eroded.bin"))?;
    let artifact = ErodedArtifact::open(&header, &body, &site.route_request.terrain_digest)?;
    if artifact.surface() != InputSurface::Amplified || !artifact.matches_terrain(&terrain) {
        return Err("eroded terrain does not match the requested amplified terrain".into());
    }
    let (route, plots) = site.verify(&artifact, Some(&read(args.route)?))?;
    let occupied = occupancy(&artifact, &route, &plots);
    let guides =
        ScatterGuides::from_fixture(serde_json::from_slice::<ScatterGuideSource>(&fixture)?)?
            .with_settlement(occupied.clone())?;

    let directory = Path::new(args.scatter);
    let scatter: ScatterOutput =
        serde_json::from_slice(&fs::read(directory.join("scatter.json"))?)?;
    let candidate = scatter.verify(
        fs::read(directory.join("scatter.bin"))?,
        &artifact,
        &terrain,
        &guides,
    )?;
    let heights: Vec<_> = artifact
        .height_bytes()
        .chunks_exact(4)
        .map(|band| i32::from_le_bytes(band.try_into().unwrap()))
        .collect();
    let plots: Vec<_> = plots
        .into_iter()
        .zip(occupied)
        .map(|(p, bounds)| json!({"building":p.building,"plot":p.plot,"bounds":bounds}))
        .collect();
    let points: Vec<_> = candidate
        .placements
        .iter()
        .map(|p| json!([p.position[0], p.position[2], p.layer, p.footprint]))
        .collect();
    let data = json!({
        "lattice":artifact.lattice(), "elevation": heights, "classes":artifact.classes(),
        "waterFlag":EROSION_WATER, "protectedClass":EROSION_PROTECTED,
        "grass":candidate.grass.coverage, "points":points, "plots":plots,
        "route":route.cells, "bridges":route.bridge_banks, "routeCostMm":route.cost_mm,
        "terrainDigest":site.route_request.terrain_digest, "scatterDigest":format!("{:016x}",candidate.digest()),
        "parcelStatus":parcels["status"], "parcelUpperBound":parcels["upperBound"],
    });
    let encoded = serde_json::to_string(&data)?.replace('<', "\\u003c");
    let page = include_str!("map.html").replacen("/* REPORT_DATA */", &encoded, 1);
    let mut output = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(args.out)?;
    if let Err(error) = output.write_all(page.as_bytes()) {
        drop(output);
        fs::remove_file(args.out)?;
        return Err(error.into());
    }
    Ok(())
}
