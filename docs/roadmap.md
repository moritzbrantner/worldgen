# Procedural world roadmap

All planned vertical capabilities are implemented and locally verified:

- [x] A1 — deterministic chunk generation contracts (#2, PR #14)
- [x] A2 — bounded chunk streaming (#3, PR #15)
- [x] A3 — Rust/WASM worker generation (#4, PR #16)
- [x] A4 — crack-free terrain LOD (#5, PR #17)
- [x] A5 — diagnostics and traversal benchmarking (#6, PR #18)
- [x] A6 — climate fields and biome terrain (#7, PR #19)
- [x] A7 — regional hydrology (#8, PR #20)
- [x] A8 — biome-aware ecosystems (#9, PR #21)
- [x] A9 — TSL materials and atmosphere (#10, PR #22)
- [x] A10 — hybrid cave-capable terrain (#11, PR #23)
- [x] A11 — optional WebGPU compute ground cover (#12, PR #24); replaced by the Grass Lab meadow (#78)
- [ ] A12 — streamed `physics-engine` open-world probe with structural diagnostics (PR #34; implementation complete, local CI-equivalent verification pending)

In progress:

- [x] #76 — geological valley for virtual geometry experiments. The valley
  surface source, its visual detail meshes and density tiers are in place
  (see [geological valley](geological-valley.md)); the native-viewer fly-through in
  conventional LOD and full-source modes with GPU metrics is reported in
  [valley route](valley-route.md), and the route through render-engine's virtual
  geometry cut (`--cut`) halves the GPU time of the same 100M source while
  holding 3.7× the viewer's compact residency.
- [x] #78 — Grass Lab. First slice: a deterministic terrain-following meadow
  with nested density and near/mid/far fields, live settings and presets
  ([grass lab](grass-lab.md)). Second slice: tufts built in a worker, one
  shared material. Third slice: walking, reversal and turning routes and GPU
  timestamps; the meadow costs about 0.1–1.2 ms of GPU, so GPU-driven expansion
  and culling are not justified.

Next:

- [ ] Settlements: medieval villages to modern towns, linked by roads, generated
  top-down on one rule system that also takes over hedges, gardens and houses
  ([settlements](settlements.md)). First milestone: the region plan and a
  village layout, seen on the minimap and in 3D.

The intended architecture remains: deterministic browser-agnostic Rust generation;
a thin WASM adapter; R3F/Three.js rendering; Rapier as authoritative interactive
physics; an optional non-authoritative `physics-engine` stress probe; and a
WebGPU-first renderer with a WebGL 2 fallback. Mining/crafting, persistence,
multiplayer, generic engine frameworks, and general voxel terrain remain out of
scope.
