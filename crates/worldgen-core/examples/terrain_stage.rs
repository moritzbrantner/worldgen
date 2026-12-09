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
    AmplifiedGrid, AmplifiedTerrain, AmplifySettings, AuthoredConstraints, ErosionSettings,
    ErosionWorkbench, GeographyFixture, ImportedGeography, InputSurface,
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
    let source: Source = read(source)?;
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
        _ => Err(Error::new(ErrorKind::InvalidInput,
            "terrain_stage amplify FIXTURE AMPLIFY_SETTINGS CONSTRAINTS NEW_DIR | erode FIXTURE AMPLIFY_SETTINGS CONSTRAINTS AMP_DIR EROSION_SETTINGS NEW_DIR; use - for defaults").into()),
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

    #[test]
    fn cached_amplification_is_bound_to_geography_grid_and_bytes() -> Result<()> {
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
        source["frame"]["y"] = json!("sea level");
        fs::write(&file, serde_json::to_vec(&source)?)?;
        assert!(context(path, "-", "-").is_err());
        fs::remove_dir_all(root)?;
        Ok(())
    }
}
