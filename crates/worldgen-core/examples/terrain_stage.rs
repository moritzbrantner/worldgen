//! Run one offline refinement operation. See docs/erosion.md for the file ports.
use std::{
    env, fs,
    io::{BufReader, Error, ErrorKind},
    path::Path,
};

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use worldgen_core::{
    AmplifiedGrid, AmplifiedTerrain, AmplifySettings, AuthoredConstraints, ErodedArtifact,
    ErosionSettings, ErosionWorkbench, GeographyFixture, ImportedGeography, InputSurface,
    ScatterGround, ScatterGuideSource, ScatterGuides, ScatterWorkbench,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn read<T: DeserializeOwned>(path: &str) -> Result<T> {
    Ok(serde_json::from_reader(BufReader::new(fs::File::open(
        path,
    )?))?)
}

fn settings<T: Default + DeserializeOwned>(path: &str) -> Result<T> {
    if path == "-" {
        Ok(T::default())
    } else {
        read(path)
    }
}

#[derive(Deserialize)]
struct Source {
    frame: Frame,
    #[serde(flatten)]
    fixture: GeographyFixture,
}

#[derive(Deserialize)]
struct Frame {
    units: String,
    x: String,
    y: String,
    z: String,
}

fn context(source: &str, amplify: &str, constraints: &str) -> Result<AmplifiedTerrain> {
    build_terrain(read(source)?, amplify, constraints)
}

fn build_terrain(source: Source, amplify: &str, constraints: &str) -> Result<AmplifiedTerrain> {
    let f = source.frame;
    if f.units != "cm (simulation units)"
        || f.x != "east"
        || f.z != "south; -z is north"
        || f.y != "up, relative to Greyhaven's reference elevation (content/world/anchors.json)"
    {
        return Err("unsupported geography coordinate frame or height datum".into());
    }
    Ok(AmplifiedTerrain::new(
        ImportedGeography::from_fixture(source.fixture)?,
        settings::<AmplifySettings>(amplify)?,
        settings::<AuthoredConstraints>(constraints)?,
    )?)
}

fn load_grid(terrain: &AmplifiedTerrain, directory: &Path) -> Result<AmplifiedGrid> {
    let header: Value = serde_json::from_reader(BufReader::new(fs::File::open(
        directory.join("amplified.json"),
    )?))?;
    let lattice = terrain.lattice();
    let count = lattice.len();
    let bytes = count.checked_mul(5).ok_or("amplified grid too large")?;
    let path = directory.join("amplified.bin");
    if fs::metadata(&path)?.len() != bytes as u64 {
        return Err("unexpected amplified body length".into());
    }
    let body = fs::read(path)?;
    if body.len() != bytes {
        return Err("amplified body changed during read".into());
    }
    let (heights, mask) = body.split_at(count * 4);
    if mask.iter().any(|b| b >> 2 > 2) {
        return Err("unknown amplified protection class".into());
    }
    let grid = AmplifiedGrid {
        lattice,
        heights: heights
            .chunks_exact(4)
            .map(|p| i32::from_le_bytes(p.try_into().unwrap()))
            .collect(),
        constraint: mask.to_vec(),
    };
    // Reconstruct metadata from this invocation's inputs, and the digest from the
    // stored bytes. This does not evaluate the amplification field again.
    if header != serde_json::to_value(terrain.header(&grid))? {
        return Err(
            "amplified artifact does not match the requested inputs, lattice, units or body digest"
                .into(),
        );
    }
    Ok(grid)
}

fn publish(out: &Path, name: &str, header: Vec<u8>, body: Vec<u8>) -> Result<()> {
    // Reserving a fresh candidate directory protects existing candidates and concurrent writers.
    fs::create_dir(out)?;
    let result = (|| {
        fs::write(out.join(format!("{name}.bin")), body)?;
        let pending = out.join("header.tmp");
        fs::write(&pending, header)?;
        fs::rename(pending, out.join(format!("{name}.json")))
    })();
    if let Err(e) = result {
        fs::remove_dir_all(out)?;
        return Err(e.into());
    }
    Ok(())
}

fn scatter(
    source: &str,
    amplify: &str,
    constraints: &str,
    input: &Path,
    expected: &str,
    scatter_settings: &str,
    accepted: &str,
    out: &Path,
) -> Result<()> {
    // Read one fixture snapshot for both the terrain context and the authored ecology guides.
    let fixture = fs::read(source)?;
    let terrain = build_terrain(serde_json::from_slice(&fixture)?, amplify, constraints)?;
    let guides =
        ScatterGuides::from_fixture(serde_json::from_slice::<ScatterGuideSource>(&fixture)?)?;
    let header =
        serde_json::from_reader(BufReader::new(fs::File::open(input.join("eroded.json"))?))?;
    let body = fs::read(input.join("eroded.bin"))?;
    let artifact = ErodedArtifact::open(&header, &body, expected)?;
    if artifact.surface() != InputSurface::Amplified || !artifact.matches_terrain(&terrain) {
        return Err("eroded artifact does not match the requested amplified terrain".into());
    }
    let workbench = ScatterWorkbench::new(
        &terrain,
        ScatterGround::from_eroded_artifact(&artifact)?,
        guides,
        settings(scatter_settings)?,
        settings(accepted)?,
    )?;
    let candidate = workbench.candidate();
    if !candidate.checks.holds() {
        return Err(format!("scatter invariant failure: {:?}", candidate.checks).into());
    }
    let header = workbench.header(&candidate);
    #[derive(serde::Serialize)]
    struct Output<'a> {
        #[serde(flatten)]
        header: worldgen_core::ScatterHeader,
        placements: &'a [worldgen_core::Placement],
    }
    publish(
        out,
        "scatter",
        serde_json::to_vec_pretty(&Output {
            header,
            placements: &candidate.placements,
        })?,
        candidate.grass.coverage,
    )
}

fn run(args: &[String]) -> Result<()> {
    match args {
        [op, source, amplify, constraints, out] if op == "amplify" => {
            let terrain = context(source, amplify, constraints)?;
            let grid = terrain.generate(terrain.full_rect());
            publish(Path::new(out), "amplified", serde_json::to_vec_pretty(&terrain.header(&grid))?, grid.body_bytes())
        }
        [op, source, amplify, constraints, input, erosion, out] if op == "erode" => {
            let terrain = context(source, amplify, constraints)?;
            let grid = load_grid(&terrain, Path::new(input))?;
            let workbench = ErosionWorkbench::new(&terrain, &grid, settings::<ErosionSettings>(erosion)?)?;
            let result = workbench.bake(InputSurface::Amplified)?;
            publish(Path::new(out), "eroded", serde_json::to_vec_pretty(&workbench.header(&result))?, result.body_bytes())
        }
        [op, source, amplify, constraints, input, expected, config, accepted, out] if op == "scatter" =>
            scatter(source, amplify, constraints, Path::new(input), expected, config, accepted, Path::new(out)),
        _ => Err(Error::new(ErrorKind::InvalidInput,
            "terrain_stage amplify FIXTURE AMPLIFY_SETTINGS CONSTRAINTS NEW_DIR | erode FIXTURE AMPLIFY_SETTINGS CONSTRAINTS AMP_DIR EROSION_SETTINGS NEW_DIR | scatter FIXTURE AMPLIFY_SETTINGS CONSTRAINTS ERODED_DIR EXPECTED_ERODED_DIGEST SCATTER_SETTINGS ACCEPTED_PLACEMENTS NEW_DIR; use - for defaults").into()),
    }
}

fn main() -> Result<()> {
    run(&env::args().skip(1).collect::<Vec<_>>())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use worldgen_core::synthetic::{Synthetic, fixture};

    // A fresh in-memory bake is an independent execution path for the file handoff.
    // The hydrology model itself has separate analytical and RichDEM reference tests.
    fn compare_scatter(
        source: &str,
        amplify: &str,
        erosion: &str,
        input: &Path,
        expected: &str,
        out: &Path,
    ) -> Result<()> {
        let terrain = context(source, amplify, "-")?;
        let grid = terrain.generate(terrain.full_rect());
        let erosion = ErosionWorkbench::new(&terrain, &grid, settings(erosion)?)?;
        let clean = erosion.bake(InputSurface::Amplified)?;
        let header = serde_json::from_slice(&fs::read(input.join("eroded.json"))?)?;
        let body = fs::read(input.join("eroded.bin"))?;
        let artifact = ErodedArtifact::open(&header, &body, expected)?;
        let ground = ScatterGround::from_eroded(&clean);
        assert_eq!(ScatterGround::from_eroded_artifact(&artifact)?, ground);
        let guides = ScatterGuides::from_fixture(read(source)?)?;
        let workbench =
            ScatterWorkbench::new(&terrain, ground, guides, Default::default(), vec![])?;
        let candidate = workbench.candidate();
        scatter(source, amplify, "-", input, expected, "-", "-", out)?;
        let mut result: Value = serde_json::from_slice(&fs::read(out.join("scatter.json"))?)?;
        let placements = result
            .as_object_mut()
            .unwrap()
            .remove("placements")
            .unwrap();
        assert_eq!(placements, serde_json::to_value(&candidate.placements)?);
        assert_eq!(fs::read(out.join("scatter.bin"))?, candidate.grass.coverage);
        assert_eq!(result, serde_json::to_value(workbench.header(&candidate))?);
        Ok(())
    }

    /// Replay a caller-provided fixture and its pinned erosion artifact against a full bake.
    #[test]
    #[ignore = "requires a geography fixture and its persisted amplified-surface erosion candidate"]
    fn replay_persisted_scatter() -> Result<()> {
        compare_scatter(
            &env::var("WORLDGEN_FIXTURE")?,
            &env::var("WORLDGEN_AMPLIFY_SETTINGS")?,
            &env::var("WORLDGEN_EROSION_SETTINGS")?,
            Path::new(&env::var("WORLDGEN_ERODED_DIR")?),
            &env::var("WORLDGEN_ERODED_DIGEST")?,
            Path::new(&env::var("WORLDGEN_SCATTER_OUT")?),
        )
    }

    fn valley_fixture() -> Result<(std::path::PathBuf, std::path::PathBuf)> {
        let root = env::temp_dir().join(format!(
            "terrain-stage-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        fs::create_dir(&root)?;
        let mut source = fixture(Synthetic::Valley);
        source["frame"] = json!({"units":"cm (simulation units)", "x":"east", "z":"south; -z is north",
            "y":"up, relative to Greyhaven's reference elevation (content/world/anchors.json)"});
        let file = root.join("fixture.json");
        fs::write(&file, serde_json::to_vec(&source)?)?;
        Ok((root, file))
    }

    #[test]
    fn cached_amplification_is_bound_to_geography_grid_and_bytes() -> Result<()> {
        let (root, file) = valley_fixture()?;
        let path = file.to_str().unwrap();
        let terrain = context(path, "-", "-")?;
        let grid = terrain.generate(terrain.full_rect());
        let header = serde_json::to_value(terrain.header(&grid))?;
        let dir = root.join("amplified");
        publish(
            &dir,
            "amplified",
            serde_json::to_vec(&header)?,
            grid.body_bytes(),
        )?;
        let persisted = load_grid(&terrain, &dir)?;
        assert_eq!(persisted, grid);
        let first = ErosionSettings::default();
        for erosion in [
            first.clone(),
            ErosionSettings {
                thermal_iterations: 0,
                ..first
            },
        ] {
            let from_artifact = ErosionWorkbench::new(&terrain, &persisted, erosion.clone())?
                .bake(InputSurface::Amplified)?;
            let clean =
                ErosionWorkbench::new(&terrain, &grid, erosion)?.bake(InputSurface::Amplified)?;
            assert_eq!(from_artifact, clean);
            assert_eq!(from_artifact.checks.protected_changed, 0);
        }
        assert!(publish(&dir, "amplified", vec![], vec![]).is_err());
        let settings_path = root.join("amp.json");
        fs::write(
            &settings_path,
            serde_json::to_vec(&AmplifySettings {
                seed: Some(7),
                ..Default::default()
            })?,
        )?;
        let changed = context(path, settings_path.to_str().unwrap(), "-")?;
        assert!(load_grid(&changed, &dir).is_err());
        for (field, invalid) in [
            ("heightUnit", json!("cm")),
            ("format", json!("unknown")),
            ("lattice", json!({})),
        ] {
            let mut bad = header.clone();
            bad[field] = invalid;
            fs::write(dir.join("amplified.json"), serde_json::to_vec(&bad)?)?;
            assert!(load_grid(&terrain, &dir).is_err(), "{field}");
        }
        fs::write(dir.join("amplified.json"), serde_json::to_vec(&header)?)?;
        let mut body = grid.body_bytes();
        body[0] ^= 1;
        fs::write(dir.join("amplified.bin"), &body)?;
        assert!(load_grid(&terrain, &dir).is_err());
        fs::write(dir.join("amplified.bin"), [])?;
        assert!(load_grid(&terrain, &dir).is_err());
        let mut source: Value = read(path)?;
        source["frame"]["y"] = json!("sea level");
        fs::write(&file, serde_json::to_vec(&source)?)?;
        assert!(context(path, "-", "-").is_err());
        fs::remove_dir_all(root)?;
        Ok(())
    }
    #[test]
    fn persisted_scatter_replays_exactly_and_rejects_stale_or_inconsistent_inputs() -> Result<()> {
        let (root, file) = valley_fixture()?;
        let path = file.to_str().unwrap();
        let terrain = context(path, "-", "-")?;
        let grid = terrain.generate(terrain.full_rect());
        let eroded_dir = root.join("eroded");
        let erosion = ErosionWorkbench::new(&terrain, &grid, ErosionSettings::default())?;
        let baked = erosion.bake(InputSurface::Amplified)?;
        // A rounded-only reload loses information on this valley even if no placement crosses a threshold.
        assert!(baked.area.iter().any(|a| (a - a.round()).abs() > 0.1));
        let eroded_header = serde_json::to_value(erosion.header(&baked))?;
        let digest = eroded_header["digest"].as_str().unwrap();
        publish(
            &eroded_dir,
            "eroded",
            serde_json::to_vec(&eroded_header)?,
            baked.body_bytes(),
        )?;
        compare_scatter(path, "-", "-", &eroded_dir, digest, &root.join("scatter"))?;
        let rejected = root.join("rejected");
        let try_scatter = |amplify: &str, pin: &str| {
            scatter(path, amplify, "-", &eroded_dir, pin, "-", "-", &rejected)
        };
        assert!(try_scatter("-", "stale").is_err());
        for (field, invalid) in [
            ("heightUnit", json!("cm")),
            ("surface", json!("unamplified")),
        ] {
            let mut bad = eroded_header.clone();
            bad[field] = invalid;
            fs::write(eroded_dir.join("eroded.json"), serde_json::to_vec(&bad)?)?;
            assert!(try_scatter("-", digest).is_err(), "{field}");
        }
        // A self-consistent checksum alone cannot establish hydrological consistency.
        for band in [5, 6] {
            let mut corrupt = baked.body_bytes();
            corrupt[baked.lattice.len() * band] ^= 1;
            let mut bad = eroded_header.clone();
            let corrupt_digest = format!(
                "{:016x}",
                worldgen_core::ErodedTerrain::artifact_digest(baked.lattice, &corrupt)
            );
            bad["digest"] = json!(corrupt_digest);
            fs::write(eroded_dir.join("eroded.bin"), corrupt)?;
            fs::write(eroded_dir.join("eroded.json"), serde_json::to_vec(&bad)?)?;
            assert!(
                try_scatter("-", &corrupt_digest)
                    .unwrap_err()
                    .to_string()
                    .contains("stored drainage")
            );
        }
        fs::write(eroded_dir.join("eroded.bin"), baked.body_bytes())?;
        fs::write(
            eroded_dir.join("eroded.json"),
            serde_json::to_vec(&eroded_header)?,
        )?;
        let settings_path = root.join("reseeded.json");
        fs::write(
            &settings_path,
            serde_json::to_vec(&AmplifySettings {
                seed: Some(7),
                ..Default::default()
            })?,
        )?;
        assert!(try_scatter(settings_path.to_str().unwrap(), digest).is_err());
        let mut source: Value = read(path)?;
        source["frame"]["y"] = json!("sea level");
        fs::write(&file, serde_json::to_vec(&source)?)?;
        assert!(try_scatter("-", digest).is_err());
        assert!(!rejected.exists());
        fs::remove_dir_all(root)?;
        Ok(())
    }
}
