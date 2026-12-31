# Final terrain surface

`worldgen_core::TerrainSurface` (#86) is the one sampler of the ground for the current seed-based profile. Chunk meshes, normals, slope, colours, water depth and every ground-rooted object read it. The contract (layers, coordinates, triangulation, quantization) is documented on the `surface` module in `crates/worldgen-core/src/surface.rs`.

| Entry point | Returns |
| --- | --- |
| `natural_height(x, z)` | pre-carve noise terrain |
| `water(x, z)` | nearest lake/river surface level and channel depth |
| `height(x, z)` | final height: natural, carved under water |
| `sample(x, z)` | every channel at once (the reference sampler) |
| `gradient(x, z)` | normal and slope of the final height (central differences over 1 unit) |
| `mesh_height(config, x, z)` | the triangulated lattice of `config` at a point |

`generate_chunk` is a consumer: its vertices, normals, colours and water depths are `sample` and `gradient` at the lattice points `lattice_coordinate(config, i)`. Platform workers, GPU resources and physics handles stay outside the core.

`FinalSurface` is the trait form of this contract. `TerrainSurface` implements it as `SurfaceSource::SeedDemo`, with unchanged values. The imported profile, `AmplifiedTerrain` (`docs/amplification.md`), implements it as `SurfaceSource::Imported`, with the same gradient and mesh interpolation. `TerrainSurface::geological_valley` turns the sampler into the opt-in `SurfaceSource::GeologicalValley` (`docs/geological-valley.md`): only the natural relief and water change; climate, carving, gradients, mesh lowering and instances stay this shared path. `TerrainSurface::regional` does the same for the opt-in `SurfaceSource::Regional` (`docs/regional-context.md`), whose regional context `TerrainSurface::region` exposes at any point.

## Deliberate corrections

Before #86, normals and slope came from the natural height while vertices used the carved height, and instances, overhangs and the spawn point stood on the natural height. Now all of them use the final surface. Outside water nothing changes: positions, climate, biomes, water and topology are bit-identical everywhere, and chunks without water within reach are bit-identical in every channel (pinned by `unaffected_reference_samples_match_the_pre_sampler_output`). Inside lakes and river corridors and one unit around them:

- normals and slope follow the carved banks and beds (1,047 of 16,641 vertices in the `finite demo` origin chunk); colours that depend on slope follow;
- trees, shrubs and rocks stand on the carved ground instead of floating at the natural height, and their near-water test uses it;
- overhangs and the spawn point rest on the final surface.

## Precision

Samples are bit-reproducible, also between native and `wasm32` builds: the core takes its sines, angles, powers and lengths from `math.rs` (#298), and CI compares the two over the [Studio producer](studio-producer.md)'s maps and routes. Offline gameplay artifacts store lattice indices and millimetre heights (`quantize_height`, exact round trip within ±8,192 units) instead of resampling.

`cargo run --release -p worldgen-core --example surface_bench` prints per-call costs, the demo chunk time and the largest mesh-vs-field difference. On the 2026-12-01 development machine: `height` about 0.55 µs, `sample` 1.0 µs, `gradient` 2.2 µs, demo chunk 56 ms (main before #86: 56 ms). Between lattice points the mesh departs from the field by up to 0.62 units at the demo step (240/128) and 0.34 at half that step on smooth ground; at carved banks and biome borders the field itself has steps, so the difference stays near 1.4 units at any step.

### Generation cost (#29)

A chunk vertex costs one `sample` and one `gradient`: six terrain heights on dry ground (the natural height, the four central differences, and the water level), more where the differences land in water. The river follows a shared downhill grade between level basins. A regional lake takes its level from the natural height at its centre. The river's depends on `z` alone and a lake's on its 512-unit region, so `generate_chunk` keeps the last few river rows and lakes in a `WaterMemo` (a fixed ring on the stack) and computes each level once instead of per sample. The river's centre line and the lake's position and radius are reused the same way. The expressions and inputs are unchanged, so every channel is bit-identical: the golden output hash and `water_memo_matches_the_reference_sampler` (lake, river and dry ground; row order and scattered order) check it. The public `sample`, `height`, `gradient` and `water` stay the uncached reference.

`surface_bench`'s demo chunk, interleaved with `main` on the shared machine, 2026-12-07, five rounds each, one of them contended: 81.4–82.4 ms on `main`, 62.3–64.5 ms with the memo (about 23 % less); the contended round gave 87.4 and 92.8 ms. Per-call costs of the public entry points are unchanged (`height` 0.79 µs, `sample` 1.4 µs, `gradient` 3.2 µs on this machine today). What remains per vertex is the five natural heights of `sample` and `gradient` (climate, warp and relief noise at distinct points); the central differences are one unit apart and the lattice step is 1.875, so neighbours share none of them.
