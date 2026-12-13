//! A persistent pipeline cache (render-engine #391): the bytes of the compiled pipelines,
//! stored under the user's cache directory and keyed by adapter, driver and wgpu version, so a
//! second launch builds its pipelines from them instead of compiling every one again. Vulkan
//! only (`Features::PIPELINE_CACHE`); elsewhere the viewer compiles as without it.
//!
//! The NVIDIA driver's own disk cache does not stand in for it on the development machine: it is
//! shared by everything that runs there and full at its 1 GB limit (render-engine #396).

// `create_pipeline_cache` is unsafe: the bytes must be ones `get_data` returned. They are only
// ever read from the file this module writes, under the user's own cache directory; wgpu's
// header check turns a truncated, foreign or outdated file into an empty cache.
#![allow(unsafe_code)]

use std::path::{Path, PathBuf};

use render_engine::renderer::create_pipeline_cache;

/// The feature the device must ask for so the cache can be made.
pub const FEATURE: wgpu::Features = wgpu::Features::PIPELINE_CACHE;

/// Where the cache of `adapter` lives: `$XDG_CACHE_HOME/worldgen/` (else `~/.cache/worldgen/`),
/// one file per [`wgpu::util::pipeline_cache_key`]. `None` where the adapter has no key (no
/// pipeline cache on its backend) or there is no cache directory.
pub fn path(adapter: &wgpu::AdapterInfo) -> Option<PathBuf> {
    let key = wgpu::util::pipeline_cache_key(adapter)?;
    let base = std::env::var_os("XDG_CACHE_HOME")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))?;
    Some(base.join("worldgen").join(key))
}

/// The cache on `device` from the bytes at `path` (an empty one when there are none). `None`
/// when the device lacks [`FEATURE`].
pub fn open(device: &wgpu::Device, path: &Path) -> Option<wgpu::PipelineCache> {
    let data = std::fs::read(path).ok();
    // SAFETY: the bytes are this module's own file (module comment).
    unsafe { create_pipeline_cache(device, data.as_deref()) }
}

/// A headless renderer whose pipelines go through a cache from the bytes at `path` (an empty
/// one when there are none), for the route's `--pipeline-cache FILE`; and whether bytes were
/// read.
pub fn headless(path: &Path) -> (render_engine::headless::Headless, bool) {
    let data = std::fs::read(path).ok();
    // SAFETY: the bytes are a file the route's `--pipeline-cache` wrote ([`store`]).
    let gpu = unsafe { render_engine::headless::Headless::with_pipeline_cache(data.as_deref()) }
        .expect("a wgpu adapter for render-engine");
    (gpu, data.is_some())
}

/// Writes `cache`'s bytes to `path`, through a temporary file so a reader never sees half of
/// them. Returns the bytes written; a failure is reported, not fatal.
pub fn store(cache: &wgpu::PipelineCache, path: &Path) -> Option<usize> {
    let data = cache.get_data()?;
    let written = (|| {
        std::fs::create_dir_all(path.parent()?).ok()?;
        let temporary = path.with_extension("partial");
        std::fs::write(&temporary, &data).ok()?;
        std::fs::rename(&temporary, path).ok()
    })();
    match written {
        Some(()) => Some(data.len()),
        None => {
            eprintln!(
                "worldgen: could not store the pipeline cache at {}",
                path.display()
            );
            None
        }
    }
}
