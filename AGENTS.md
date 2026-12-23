# Agent rules

## Product boundary

This repository is a procedural-world generation tech demo, not a general game engine.

- `worldgen-core` owns deterministic world generation and must remain browser-agnostic.
- `worldgen-runtime` owns deterministic chunk/LOD streaming policy and logical desired, in-flight, cache, revision, priority, and eviction state. Platform workers, renderers, GPU resources, and physics handles stay outside it.
- `worldgen-wasm` is an adapter only. Do not put generation rules there.
- Applications under `apps/` are consumers of shared Rust behavior; reusable crates must not depend on application code.
- `apps/web-three` consumes generated snapshots. Do not duplicate the Rust generation algorithm in TypeScript.
- `apps/worldgen-studio` is the headless producer procgen-studio spawns: it reads a request and encodes what `worldgen-core` generates ([Studio producer](docs/studio-producer.md)). Its request and manifest are a contract with that repository's adapter.
- Rapier owns authoritative interactive runtime physics for the player and generated terrain in the current web application.
- `worldgen-physics-probe` may run `physics-engine` as an explicitly non-authoritative diagnostic workload over the same near-field terrain Rapier uses (prepared heightfields on the drawn triangulation and overhang meshes, `docs/physics-probe.md`). Probe state must not drive player movement, generation, or collision truth.
- Do not replace collisions with ad-hoc terrain-height snapping.
- render-engine owns rendering in `apps/web-three`: on WebGPU through `apps/web-render` (render-engine-web), on WebGL 2 through its three-lighting port on three.js. React Three Fiber keeps the frame loop, camera, input, Rapier and the UI, and draws nothing. Generation code must not depend on three.js or render-engine types.
- render-engine owns rendering in `apps/wgpu-viewer`. Generation and runtime code must not depend on render-engine types.

## Ownership

What lives where across asset-tooling, render-engine and worldgen, and what does not follow it yet: [ownership](docs/ownership.md).

- Models, Blender geometry-node workflows, an asset's look and its animation data (`_WIND`, clips) belong to asset-tooling. worldgen never parses glTF or KTX2 and never repairs geometry: fix the asset in asset-tooling and refetch its rolling release.
- Reading kits, materials and their treatments, wind, skinning and level cross-fades belong to render-engine (`render-engine-kits`, three-lighting's `kits`). A kit convention worldgen needs goes into render-engine's reader, not beside it.
- Placement, how the world uses an asset, animation state and scene composition belong to worldgen. Compose the scene once, in Rust; do not add per-lane or per-viewer copies of a layer, material or tint.
- Streamed terrain, roads and settlement ways, and scatter belong to worldgen; bounded hero assets belong to procgen-studio and Blender through asset-tooling: [overlaps with procgen-studio](docs/ownership.md#overlaps-with-procgen-studio).
- Kits are required (#194). A kit a drawn layer reads that is missing is an error naming its `apps/web-three/scripts/fetch-*.sh` (the native viewer stops, the page shows it), never a stand-in shape. A generated thing with no kit asset gets an asset-tooling issue, not a placeholder. Collision massing and proxies stay collision only; they are not drawn. Tests that need a kit skip with a message where it is absent.

## Proven techniques

- Do not reinvent the wheel. Build each feature from a technique or tool others have shown to work (talks, papers, open-source tools, well-known tutorials); novelty is not a goal. Check [techniques](docs/techniques.md) first, research when it has nothing, name the reference you follow in the issue, brief and PR, and add new references there.
- Prefer CC0 assets (Poly Haven, ambientCG) and existing open-source generators in asset-tooling over writing new generators: the golden-standard tool per asset type in [techniques](docs/techniques.md) is the baseline, and our own tooling improves on it later instead of starting from zero (MTree for trees). No paid tools; an asset library we cannot ship serves only as a golden test to compare against.

## Rendering

- The engine owns GPU resources and drawing; the consumer owns scene composition, asset loading, the camera and day clock, and the chunk lifecycle ([native viewer](docs/native-render-engine.md), [browser](docs/browser-render-engine.md)).
- In `apps/wgpu-viewer`, render-engine owns meshes, materials, pipelines, lighting, culling and passes through one `World` per device. Do not add a second native pipeline beside it. The valley's virtual-geometry cut (`cut.rs`) is a render-engine path too.
- The viewer owns the window, surface and device, input, camera, day clock, sky colour, quality profile and the chunk streaming. `crates/worldgen-scene`'s `chunks` keeps each chunk's mesh handles from acceptance to eviction and its retained instances while it is the LOD shown, for the viewer and both browser lanes alike. Keep one material per layer (terrain, water, far, except that a coarse level's terrain and each far part take their own over their object-space normal map, #158; the meadow one per tint, `worldgen-scene`'s meadow layer; the forests one per kit material and model height, its forest layer; the rocks and buildings one per kit material) and per-chunk handles there. The far terrain beyond the ring is one mesh `worldgen-core` builds (`FarTerrain`, #150); it never feeds collision. Material and visual work changes a layer, not the chunk lifecycle.
- In `apps/web-three`, render-engine's `selectBackend` picks the lane: WebGPU (`apps/web-render`'s `WorldRenderer`), else WebGL 2 (`apps/web-render`'s `MirroredWorld`, a mirrored `World` in the composition worker, drawn by three-lighting's `WorldMirror` and `Lighting`). Both lanes draw one composition, `crates/worldgen-scene` compiled to wasm: the same chunk lifecycle, layers, materials, kits and light (`src/render/composition.ts`, `src/render/sceneLighting.ts`); a change to what a layer draws is one change in Rust. Do not add per-lane scene code in TypeScript; what the mirror cannot draw yet goes to render-engine as an issue, with the smallest marked bridge ([browser](docs/browser-render-engine.md)).
- Preserve the WebGL 2 lane. Do not add a three.js `WebGPURenderer` or node-material (TSL) path beside render-engine.
- Do not add WebGPU-only rendering/compute features without either a compatible fallback or an explicit capability boundary.
- Prefer instancing for repeated scenery.
- Do not introduce a generic renderer abstraction merely because multiple applications may exist.

## Frontend

- Use Bun for JavaScript/TypeScript scripts and dependencies.
- Use TypeScript, React, React Three Fiber, and Tailwind CSS in `apps/web-three`.
- Use `oxfmt` for JS/TS formatting.
- Keep simulation/frame state out of React state where possible.

## Rust

- Keep generation deterministic for a given seed and configuration.
- Add tests for generation invariants and determinism.
- Keep the core crate usable natively even though the initial consumer is WASM.
- Put reusable Rust behavior under `crates/`; Rust applications belong under `apps/` and should be explicit workspace members when added.

## Pull requests

- Before considering a pull request green, run every job defined in the repository CI workflow locally.

## GPU timing on the shared machine

Several agents in different repositories share the development machine's GPU, and timings taken while another session renders are not comparable (runs swung by up to 60 % on 2026-12-08). Every GPU timing (frame times, route timings, benchmark A/B runs) takes the machine-wide lease that render-engine's `scripts/gpu-timing.sh` takes (moritzbrantner/render-engine#349): wrap the measured command in `flock "$HOME/.cache/gpu-timing.lock" <command>`, after building. Renders, builds and tests take no lease. Before and after, list the GPU's other compute apps (`nvidia-smi --query-compute-apps=pid,process_name --format=csv,noheader`). If any besides the desktop's ran, report the numbers as contaminated. Alternate before and after runs, and quote the fastest of each side with the spread.

## Design for reuse from the start

Build reusable solutions by default, even when the request names only one example. Before implementing, identify the underlying problem and a materially different next use case. Design the first implementation so both use the same entry point, core logic and validation. Reuse existing tools and contracts. Keep case-specific choices in data, configuration or small, replaceable strategies. Adding a related case should not require copying the workflow or rebuilding its foundations.

Exercise the shared path on both cases where feasible, document how to extend it and state any unverified limits. Avoid speculative frameworks. Only deliver a one-off, proof of concept or minimal prototype when the owner explicitly requests that scope.
