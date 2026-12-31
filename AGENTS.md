# Agent rules

A procedural-world generation tech demo, not a general game engine. One line per rule; the linked page has the reasons and the detail.

## Product boundary

- `worldgen-core` owns deterministic world generation and stays browser-agnostic and usable natively.
- `worldgen-runtime` owns the deterministic chunk/LOD streaming policy and its logical state (desired, in flight, cache, revision, priority, eviction). Platform workers, renderers, GPU resources and physics handles stay outside it.
- `worldgen-wasm` is an adapter only: no generation rules there.
- Reusable Rust goes under `crates/` and never depends on application code; Rust applications go under `apps/` as explicit workspace members.
- `apps/web-three` consumes generated snapshots: do not duplicate the Rust generation in TypeScript.
- `crates/worldgen-plan` only encodes what `worldgen-core` generates, for the `apps/worldgen-studio` command and, through `worldgen-plan-wasm`, for procgen-studio's page; its request and manifest are a contract with procgen-studio's adapter ([Studio producer](docs/studio-producer.md)).
- Generation and runtime code must not depend on three.js or render-engine types.
- Rapier owns the authoritative physics of the player and the generated terrain; do not replace collisions with terrain-height snapping.
- `worldgen-physics-probe` is a non-authoritative diagnostic: its state must not drive player movement, generation or collision truth ([physics probe](docs/physics-probe.md)).

## Ownership ([who owns what](docs/ownership.md))

- Models, Blender geometry-node workflows, an asset's look and its animation data belong to asset-tooling. worldgen never parses glTF or KTX2 and never repairs geometry: fix the asset there and refetch its release.
- Reading kits, materials and their treatments, wind, skinning and level cross-fades belong to render-engine. A kit convention worldgen needs goes into its reader, not beside it.
- Placement, how the world uses an asset, animation state and scene composition belong to worldgen. Compose the scene once, in Rust: no per-lane or per-viewer copy of a layer, material or tint.
- Streamed terrain, roads, settlement ways and scatter belong to worldgen; bounded hero assets belong to procgen-studio and Blender through asset-tooling ([overlaps](docs/ownership.md#overlaps-with-procgen-studio)).
- Kits are required: a missing one is an error naming its fetch script, never a stand-in shape, and a thing with no kit asset gets an asset-tooling issue. Collision shapes are never drawn. Tests that need a kit skip with a message where it is absent ([rules](docs/ownership.md#rules-that-follow)).

## Techniques and reuse

- Do not reinvent the wheel: build each feature from a proven technique or tool, name the reference in the issue, brief and PR, and add new ones to [techniques](docs/techniques.md). Look there first; research when it has nothing.
- Prefer CC0 assets and existing open-source generators in asset-tooling over new generators; no paid tools ([tools per asset type](docs/techniques.md#golden-standard-tools-per-asset-type)).
- Design for reuse from the start, for the request and a materially different next use case; a one-off or prototype only when the owner explicitly asks for one ([design for reuse](docs/techniques.md#design-for-reuse)).

## Rendering ([native viewer](docs/native-render-engine.md), [browser](docs/browser-render-engine.md))

- render-engine owns GPU resources, materials, pipelines, lighting, culling and drawing in every application; the consumer owns scene composition, asset loading, camera, day clock and the chunk lifecycle.
- `apps/wgpu-viewer` draws through one `World` per device: no second native pipeline beside it.
- `crates/worldgen-scene` is the one composition and chunk lifecycle of the viewer and both browser lanes. Keep [one material per layer and per-chunk handles](docs/native-render-engine.md#materials-and-handles) there; material and visual work changes a layer, not the lifecycle.
- The far terrain never feeds collision ([far terrain](docs/far-terrain.md)).
- In `apps/web-three`, React Three Fiber keeps the frame loop, camera, input, Rapier and the UI, and draws nothing. Do not add per-lane scene code in TypeScript; what the WebGL 2 mirror cannot draw yet goes to render-engine as an issue, with the smallest marked bridge.
- Preserve the WebGL 2 lane, and do not add a three.js `WebGPURenderer` or node-material (TSL) path.
- No WebGPU-only rendering or compute feature without a compatible fallback or an explicit [capability boundary](docs/browser-render-engine.md#capability-boundaries).
- Prefer instancing for repeated scenery.
- Do not introduce a generic renderer abstraction merely because several applications may exist.

## Code

- Keep generation deterministic for a given seed and configuration, on every target, and test its invariants and determinism. In `worldgen-core` take sines, angles, powers and lengths from `math.rs`, never from the standard library, whose rounding differs between native and `wasm32`.
- Every environment variable and the kits' directory are in [configuration](docs/configuration.md): add a new one there, and keep a value in one place.
- In `apps/web-three` use Bun for scripts and dependencies, TypeScript, React, React Three Fiber and Tailwind CSS, and `oxfmt` for formatting.
- Keep simulation and frame state out of React state where possible.

## Checks

- Run the formatter and the focused tests of what you changed, then push. The CI workflow (`.github/workflows/ci.yml`) is the full gate: `merge-ready` must pass before a merge.
- Every GPU timing takes the machine-wide lease, and is reported as contaminated if another compute app ran ([GPU timing on a shared machine](docs/render-bench.md#gpu-timing-on-a-shared-machine)). Renders, builds and tests take no lease.
