# Configuration

Every environment variable worldgen reads, and the directory of the kits. Everything else is an
argument: the native viewer's `--help`, the usage text at the top of each script, and the page's
[URL switches](../README.md#rendering-and-fallback) and [settings](../README.md#settings).

No variable is needed for ordinary use. A new one gets a row here.

## Building and running

| Variable | Default | Read by | What it sets |
| --- | --- | --- | --- |
| `WORLDGEN_KIT_ROOT` | the fetched kits, below | the native viewer (`apps/wgpu-viewer/src/kits.rs`) | A complete directory of kits to draw instead, for [comparing unpublished kits](grass-lab.md#vegetation-acceptance-on-the-river-route). `scripts/render-bench.py` refuses to run while it is set. |
| `VITE_BASE_PATH` | `/` | `apps/web-three/vite.config.ts` | The path the page is served under. The Pages build sets `/worldgen/`. |
| `RENDER_ENGINE` | the sibling checkout `../render-engine` | `apps/web-three/scripts/time-tree-river.mjs` | The render-engine checkout whose time-tree rules the script loads. |
| `GPU_TIMING_IGNORE` | unset | render-engine's timing lease; `scripts/render-bench.py` records it | Which of the GPU's processes belong to the desktop ([benchmarks](render-bench.md)). |
| `XDG_CACHE_HOME` | `~/.cache` | the native viewer (`pipeline_cache.rs`) | Where the [pipeline cache](native-render-engine.md#pipeline-cache-render-engine-391) is kept. |
| `VIEWER`, `WORKERS`, `MODES`, `CUT_PIXELS` | `target/release/worldgen-wgpu-viewer`, `6`, `reference lod`, `1` | `apps/wgpu-viewer/scripts/valley-route.sh` | The [valley route](valley-route.md)'s binary, generation threads, modes and the cut's pixel error. |

`WORLDGEN_COMMIT` is not a setting: `crates/worldgen-plan/build.rs` puts the commit into the
[producer](studio-producer.md)'s manifest with it.

## Tests

Unset, the tests that need one of these inputs skip or stay ignored.

| Variable | Read by | What it sets |
| --- | --- | --- |
| `WORLDGEN_GEOGRAPHY_FIXTURE` | `worldgen-core`'s `amplify`, `erosion` and `scatter` tests | The imported geography fixture to run them on too ([amplification](amplification.md), [erosion](erosion.md), [scatter](scatter.md)). |
| `WORLDGEN_FIXTURE`, `WORLDGEN_AMPLIFY_SETTINGS`, `WORLDGEN_EROSION_SETTINGS`, `WORLDGEN_ERODED_DIR`, `WORLDGEN_ERODED_DIGEST`, `WORLDGEN_SCATTER_OUT` | the `terrain_stage` example's ignored test | The measured candidate to [replay scatter](scatter.md) on. |
| `WORLDGEN_STUDIO_HAMLET` | `worldgen-scene`'s `studio` tests | A Studio [hamlet bake](../README.md#inspect-a-procgen-studio-bake). |
| `WORLDGEN_STUDIO_LODS`, `WORLDGEN_FOCUS` | ignored tests of `worldgen-scene` and the native viewer | A kit with levels of detail, and the piece to look at ([LOD flights](native-render-engine.md#studio-lod-flights)). |
| `WORLDGEN_UPDATE_FIXTURES` | `worldgen-core`'s `acceptance` test | Rewrites the [view fixture](scene-acceptance.md) instead of comparing with it. |
| `WORLDGEN_WRITE_FIXTURES` | the fixture tests of `worldgen-forest`, `worldgen-rocks` and `worldgen-scene` (which writes `worldgen-meadow`'s) | Rewrites the fixtures the TypeScript tests share. |

The last two replace committed goldens. Set them only for an intended change of the generated
output, and review the difference.

## The fetched kits

The [required kits](ownership.md#rules-that-follow) are rolling releases of moenarch-games/kit-nature, kit-places and kit-characters.
The scripts `apps/web-three/scripts/fetch-*.sh` download them into
`apps/web-three/public/kits/<release>` (the `outpost-kit` release into `outpost`):

```sh
for script in apps/web-three/scripts/fetch-*.sh; do bash "$script"; done
```

They share `apps/web-three/scripts/kit-release.sh`, which alone holds the repository's address,
the target directory and the checksum test. In Rust the directory is
`worldgen_scene::kits::fetched_dir`, and `KitLayer` there names each layer's releases and script.
A new kit gets a release in `KitLayer::releases` and a line in the script of its layer.
