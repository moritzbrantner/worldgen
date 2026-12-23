//! The producer as an adapter runs it: a request file in, files and a manifest
//! out.

use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    process::{Command, Output},
};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// The checked-in example over less ground, so a debug build is quick.
fn example() -> Value {
    let mut request: Value =
        serde_json::from_str(include_str!("../examples/green-hills.json")).unwrap();
    // The village at (289, -464) (docs/settlements.md).
    request["area"] = json!({ "centre": [289, -464], "halfExtent": 100 });
    request["metresPerPixel"] = json!(4);
    request
}

fn directory(name: &str) -> PathBuf {
    let directory = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&directory);
    fs::create_dir_all(&directory).unwrap();
    directory
}

fn run(name: &str, request: &Value) -> (PathBuf, Output) {
    let directory = directory(name);
    let path = directory.join("request.json");
    fs::write(&path, request.to_string()).unwrap();
    let out = directory.join("out");
    let output = Command::new(env!("CARGO_BIN_EXE_worldgen-studio"))
        .args([&path, &out])
        .output()
        .unwrap();
    (out, output)
}

/// The manifest and each file's bytes by key, checked against its entry.
fn produce(name: &str, request: &Value) -> (Value, BTreeMap<String, Vec<u8>>) {
    let (out, output) = run(name, request);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    let manifest: Value = serde_json::from_slice(&output.stdout).unwrap();
    let mut files = BTreeMap::new();
    for (key, entry) in manifest["files"].as_object().unwrap() {
        let bytes = fs::read(out.join(entry["path"].as_str().unwrap())).unwrap();
        assert_eq!(entry["byteLength"], bytes.len(), "{key}");
        let digest: String = Sha256::digest(&bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        assert_eq!(entry["sha256"], digest, "{key}");
        files.insert(key.clone(), bytes);
    }
    assert_eq!(fs::read_dir(out).unwrap().count(), files.len());
    (manifest, files)
}

fn decode(bytes: &[u8]) -> (png::OutputInfo, Vec<u8>) {
    let mut reader = png::Decoder::new(std::io::Cursor::new(bytes))
        .read_info()
        .unwrap();
    let mut data = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut data).unwrap();
    (info, data)
}

#[test]
fn a_request_gives_the_same_files_every_time_and_another_seed_another_ground() {
    let request = example();
    let (manifest, files) = produce("same-a", &request);
    assert_eq!(
        files.keys().collect::<Vec<_>>(),
        ["heightfield", "minimap", "routes"]
    );
    assert_eq!(
        (manifest.clone(), files.clone()),
        produce("same-b", &request)
    );

    let mut other = request;
    other["seed"] = json!("other");
    other["settlements"]["density"] = json!(0.3);
    let (echoed, others) = produce("other-seed", &other);
    assert_eq!(echoed["request"], other);
    assert_ne!(files["heightfield"], others["heightfield"]);
    assert_ne!(files["minimap"], others["minimap"]);
}

#[test]
fn the_heightfield_reads_back_as_the_grounds_heights() {
    let (manifest, files) = produce("heights", &example());
    let grid = &manifest["grid"];
    let (info, data) = decode(&files["heightfield"]);
    assert_eq!(info.color_type, png::ColorType::Grayscale);
    assert_eq!(info.bit_depth, png::BitDepth::Sixteen);
    let (map, _) = decode(&files["minimap"]);
    for info in [&info, &map] {
        assert_eq!(grid["width"], info.width);
        assert_eq!(grid["height"], info.height);
    }
    let number = |value: &Value| value.as_f64().unwrap();
    let entry = &manifest["files"]["heightfield"];
    let (lowest, highest) = (number(&entry["minMetres"]), number(&entry["maxMetres"]));
    let step = (highest - lowest) / 65535.0;
    let surface = worldgen_core::TerrainSurface::new(worldgen_core::WorldConfig::from_seed_text(
        "green hills",
    ));
    for (index, sample) in data.as_chunks::<2>().0.iter().enumerate() {
        let (row, column) = (index as u32 / info.width, index as u32 % info.width);
        let at = |axis: usize, pixel: u32| {
            (number(&grid["origin"][axis]) + f64::from(pixel) * number(&grid["spacing"])) as f32
        };
        let read = lowest + f64::from(u16::from_be_bytes(*sample)) * step;
        let ground = f64::from(surface.height(at(0, column), at(1, row)));
        assert!((read - ground).abs() <= step, "{read} for {ground}");
    }
}

#[test]
fn the_density_setting_reaches_the_routes_and_the_minimap() {
    let mut request = example();
    // Left out, it is the world's own.
    let (_, stated) = produce("density-one", &request);
    request.as_object_mut().unwrap().remove("settlements");
    let (_, settled) = produce("density-default", &request);
    assert_eq!(stated, settled);
    request["settlements"] = json!({ "density": 0 });
    let (_, empty) = produce("density-zero", &request);

    let read = |files: &BTreeMap<String, Vec<u8>>| -> Value {
        serde_json::from_slice(&files["routes"]).unwrap()
    };
    let (with, without) = (read(&settled), read(&empty));
    assert!(
        with["settlements"]
            .as_array()
            .unwrap()
            .iter()
            .any(|site| site["kind"] == "village")
    );
    let street = with["ways"]
        .as_array()
        .unwrap()
        .iter()
        .find(|way| way["kind"] == "street")
        .unwrap();
    assert!(street["points"].as_array().unwrap().len() > 1);
    assert!(street["surfaces"][0]["surface"].is_string());
    assert_eq!(without["settlements"], json!([]));
    assert_eq!(without["ways"], json!([]));
    // The ground and the river do not follow the settlements; the picture does.
    assert_eq!(with["riverRoute"], without["riverRoute"]);
    assert_eq!(with["riverRoute"]["poses"].as_array().unwrap().len(), 1800);
    assert_eq!(settled["heightfield"], empty["heightfield"]);
    assert_ne!(settled["minimap"], empty["minimap"]);
}

#[test]
fn a_seed_spec_of_the_text_seeds_world_gives_its_files() {
    let mut request = example();
    let (_, text) = produce("seed-text", &request);
    let world = worldgen_core::WorldConfig::from_seed_text("green hills");
    let spec = worldgen_core::SeedSpec::from_world_config(world);
    request["seed"] = serde_json::to_value(spec).unwrap();
    let (manifest, files) = produce("seed-spec", &request);
    assert_eq!(manifest["request"]["seed"], request["seed"]);
    assert_eq!(files, text);
}

#[test]
fn a_request_it_cannot_serve_is_refused_by_name() {
    let refused = |field: &str, value: Value, expected: &str| {
        let mut request = example();
        request[field] = value;
        let (out, output) = run("refused", &request);
        assert!(!output.status.success(), "{field}");
        assert!(output.stdout.is_empty());
        assert!(!out.exists());
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(stderr.contains(expected), "{stderr}");
    };
    refused("version", json!(2), "version 2 is not supported");
    refused("seeds", json!("typo"), "unknown field `seeds`");
    refused("seed", json!(7), "seed is neither");
    refused("seed", json!({ "version": 1 }), "missing field `world`");
    refused("metresPerPixel", json!(3), "metresPerPixel");
    refused("metresPerPixel", json!(0), "metresPerPixel");
    refused(
        "area",
        json!({ "centre": [0, 0], "halfExtent": 0 }),
        "area.halfExtent",
    );
    refused(
        "area",
        json!({ "centre": [1e9, 0], "halfExtent": 100 }),
        "area.centre",
    );
    refused(
        "settlements",
        json!({ "density": -1 }),
        "settlements.density",
    );
}
