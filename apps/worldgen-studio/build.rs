//! Puts the commit the producer is built from into it (`WORLDGEN_COMMIT`), with
//! `-dirty` after it where the generation sources differ from that commit. Unset
//! outside a git checkout.

use std::process::Command;

/// What decides the output's bytes besides the request.
const SOURCES: [&str; 3] = ["../../crates/worldgen-core/src", "../../Cargo.lock", "src"];

fn git(args: &[&str]) -> Option<String> {
    let output = Command::new("git").args(args).output().ok()?;
    let text = String::from_utf8(output.stdout).ok()?;
    output.status.success().then(|| text.trim().to_string())
}

fn main() {
    for source in SOURCES {
        println!("cargo::rerun-if-changed={source}");
    }
    // Every commit and checkout appends to it.
    if let Some(log) = git(&["rev-parse", "--git-path", "logs/HEAD"]) {
        println!("cargo::rerun-if-changed={log}");
    }
    let Some(commit) = git(&["rev-parse", "HEAD"]) else {
        return;
    };
    let status = git(&[&["status", "--porcelain", "--"], &SOURCES[..]].concat());
    let dirty = if status.is_some_and(|status| status.is_empty()) {
        ""
    } else {
        "-dirty"
    };
    println!("cargo::rustc-env=WORLDGEN_COMMIT={commit}{dirty}");
}
