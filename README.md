# worldgen

A static-first procedural 3D world-generation tech demo: deterministic Rust generation compiled to WebAssembly, drawn by [render-engine](https://github.com/moritzbrantner/render-engine) in the browser (WebGPU, with its three.js port on WebGL 2), with a player that walks it as an animated person on Rapier-authoritative physics and an optional `physics-engine` open-world stress probe.

## MVP

- Seeded smooth terrain generated in Rust.
- Rust runs in-browser through WASM; no backend is required for the static build.
- WebGPU-first rendering through render-engine (`apps/web-render` on render-engine-web).
- Automatic WebGL 2 fallback through render-engine's three-lighting port, chosen by render-engine's `selectBackend`, plus `?renderer=webgl2|webgpu|auto` overrides.
- Rapier rigid-body physics remains authoritative for player and terrain collision.
- Optional `physics-engine` shadow workload over streamed near-field terrain for open-world scaling diagnostics.
- [A player seen as an animated person](docs/player.md): WASD movement, mouse look, stroll, sprint, jump, own eyes or from behind, and automatic respawn after falling out of the world.
- Deterministic instanced trees, and rocks from asset-tooling's rock kits placed by geology ([rocks](docs/rocks.md)).
- Optional geological valley surface source with high-density visual detail meshes and 1M/10M/100M source-triangle benchmark tiers ([docs](docs/geological-valley.md)).
- Optional regional landscape profile: lazily streamed, bounded regional context with ridges, basins, uplift, dipping strata and fracture orientation for the streamed-landscape campaign ([docs](docs/regional-context.md)).
- Static GitHub Pages deployment.

## Repository layout

`worldgen` is a monorepo whose applications consume reusable Rust crates rather than defining the shared architecture themselves.

```text
worldgen/
├── apps/
│   ├── web-three/         # React / R3F browser application (input, Rapier, UI)
│   ├── web-render/        # the browser's composition: render-engine through wasm, for both lanes
│   ├── wgpu-viewer/       # native Rust winit + render-engine world viewer
│   └── worldgen-studio/   # headless producer for procgen-studio
├── crates/
│   ├── worldgen-core/     # deterministic, browser-agnostic world generation
│   ├── worldgen-runtime/  # renderer-independent streaming/LOD lifecycle policy
│   ├── worldgen-forest/   # the kits' trees, shrubs and undergrowth on the core's placements
│   ├── worldgen-meadow/   # Grass Lab's meadow over a chunk snapshot
│   ├── worldgen-plan/     # an area's minimap, heightfield and routes for a JSON request
│   ├── worldgen-plan-wasm/ # its wasm-bindgen adapter, for procgen-studio's page
│   ├── worldgen-rocks/    # the core's rocks as rock-kit pieces
│   ├── worldgen-outpost/  # the core's buildings as outpost-kit compositions
│   ├── worldgen-light/    # the outdoor light presets
│   ├── worldgen-scene/    # the one scene composition both viewers and all lanes draw
│   ├── worldgen-wasm/     # thin wasm-bindgen adapter for browser consumers
│   ├── worldgen-physics-probe/       # physics-engine as a diagnostic workload
│   └── worldgen-physics-probe-wasm/  # its wasm-bindgen adapter
├── docs/
└── Cargo.toml
```

Additional applications may be added under `apps/` while reusable Rust behavior remains under `crates/`. The current browser application is one consumer of the generated world, not the architectural center of the repository.

## Architecture

```text
worldgen-core (pure Rust, deterministic)
        |
worldgen-runtime (desired/in-flight/cache/LOD policy)
        |
worldgen-wasm (thin wasm-bindgen adapter)
        |
apps/web-three (React / R3F viewer)
        |
        +-- render-engine selectBackend, both lanes over apps/web-render (wasm) -> worldgen-scene
        |       +-- WebGPU: render-engine-web -> render-engine
        |       +-- WebGL 2: a mirrored World -> three-lighting on three.js WebGLRenderer
        +-- Rapier authoritative player/terrain physics
        |
        +-- optional worldgen-physics-probe-wasm (lazy)
                    |
                    +-- worldgen-physics-probe
                              |
                              +-- physics-engine diagnostic workload

worldgen-core + worldgen-runtime (direct Rust dependency, no WASM)
        |
apps/wgpu-viewer (winit window, background generation threads) -> worldgen-scene -> render-engine
```

The generation boundary is intentional: applications visualize a generated `WorldSnapshot` / `ChunkSnapshot`; they do not contain a second terrain-generation implementation. `worldgen-runtime` decides which chunk/LOD keys are desired, retained, requested, reprioritized, cancelled, cached, or evicted while application adapters execute that work. Application-specific rendering, input, platform execution, worker handles, physics handles, and GPU-resource ownership remain outside the reusable Rust crates. `worldgen-physics-probe` consumes generated snapshots as a diagnostic client and never feeds probe state back into generation or authoritative player collision.

Use `worldgen_core::ChunkCoord::axis_index(position, size)` for chunk ownership on either horizontal axis. A chunk includes its lower edge and excludes its upper edge. For 64 m chunks, the origin owns `[-32, 32)`. Pass the streaming profile's chunk size for other grids. The planner, scenery and settlement placement all use this rule.

## Local development

Requirements: stable Rust, `wasm-pack`, and Bun.

```bash
cd apps/web-three
bun install
bun run dev
```

`bun run dev` builds the Rust WASM package before starting Vite.

The trees, rocks, buildings, meadow and ground are drawn from asset-tooling's kits, and the kits are required (#194): fetch them once before running the page or the native viewer.

```bash
for script in apps/web-three/scripts/fetch-*.sh; do bash "$script"; done
```

A kit that is missing is an error naming its script (the native viewer stops, the page shows a "Kits are missing" alert); nothing stands in for it. Tests that need a kit skip with a message where it is absent.

The directory they go to and every environment variable are in [configuration](docs/configuration.md).

Useful checks:

```bash
cargo test --workspace --all-targets
cargo fmt --all -- --check
cd apps/web-three
bun run test
bun run typecheck
bun run format:check
bun run build
```

### Native wgpu viewer

```bash
cargo run --release -p worldgen-wgpu-viewer -- "green hills"
```

The optional argument is the seed text (default `green hills`, matching the browser default). The viewer generates chunks with `worldgen-core` on background threads, follows `worldgen-runtime` for desired/LOD/cache/eviction decisions, and draws every chunk resource through render-engine: terrain, water through its `WaterMaterial`, and the kits' trees, shrubs, rocks and buildings, under one `World`. Each chunk's meshes are uploaded on acceptance and removed on eviction; its retained instances exist while it is the LOD shown. The viewer owns the camera, the day clock (`--hour`) and render-engine's quality profile (`--quality low|medium|high`); the light is one of three physically based [outdoor light presets](docs/outdoor-light.md) (`--light daylight|golden-hour|overcast`, #128) shared with the browser. There is no physics in the native viewer. See [native viewer](docs/native-render-engine.md).

Controls: hold a mouse button and drag to look, `WASD` to move, `E`/`Space` up, `Q`/`Ctrl` down, `Shift` for fast flight, `Esc` to quit. The window title shows FPS/frame time, the current chunk, runtime desired/cached/in-flight counts, resident GPU chunks and submitted triangles.

`--route OUT_DIR --river [--capture]` renders the ordinary world's fixed river route headless and writes a report with CPU and GPU frame times, uploads, device memory and a same-seed digest of every snapshot and collision input along it ([native viewer](docs/native-render-engine.md#river-route)). After the flight it times and captures five close views (water, grass, rock, house, landscape): the [scene acceptance route](docs/scene-acceptance.md) every visual slice is compared on, natively and in both browser lanes, with committed baseline captures and a pinned manifest. `--valley 1m|10m|100m` flies the [geological valley](docs/geological-valley.md)'s detail meshes in the runtime's conventional LOD (`--reference` draws every scene chunk at full density). `--route OUT_DIR --valley TIER` renders the fixed benchmark route headless and writes a report; `--cut-source` and `--cut PIXELS` render it through render-engine's virtual geometry cut instead; `apps/wgpu-viewer/scripts/valley-route.sh` runs every mode and tier ([valley route](docs/valley-route.md)). Generation runs on a small worker pool over one priority queue; `--pool-model OUT_DIR` compares worker counts and queue policies on that route deterministically ([worker pool](docs/worker-pool.md)). The valley profile shows a coarse preview first for chunks with nothing on screen; other chunk resources stay one payload ([staged readiness](docs/staged-readiness.md)).

## Controls

- Click the scene to capture the mouse.
- `WASD`: move
- Mouse: look
- `Shift`: sprint
- `C`: stroll
- `Space`: jump
- `V`: own eyes or from behind
- `B`: the collision shapes round the player ([player](docs/player.md#finding-where-the-player-gets-stuck))
- `Esc`: free the mouse; the seed, menu and settings buttons come back with it

There are no touch controls: a device without a mouse is told so, and its view turns by itself.

## Rendering and fallback

render-engine draws the browser's world (#123). render-engine's `selectBackend` starts the WebGPU lane, render-engine itself compiled to wasm (`apps/web-render` on render-engine-web), and falls back to the WebGL 2 lane, render-engine's three-lighting port on three.js's `WebGLRenderer`, when the browser has no WebGPU adapter or the device cannot start. Both lanes draw one composition: terrain, rock overhangs, water through `WaterMaterial`, and instanced trees, shrubs and rocks, one material per layer, under the page's [outdoor light](docs/outdoor-light.md) (#128) and quality profile. React Three Fiber keeps the frame loop, camera, input, Rapier and the UI, and draws nothing. A lost WebGPU device is recreated and the shown chunks uploaded again; a device that cannot come back falls back to WebGL 2. Rivers and lakes meet their banks along the true waterline, with flow, foam, caustics and, on WebGPU, local reflections ([river surfaces](docs/river-surfaces.md), #124). Houses, farmhouses and smithies from asset-tooling's modular outpost kit stand where overhang arches stood, natively and in both browser lanes; generation owns their placement and collision ([buildings](docs/buildings.md), #126).

`?renderer=webgl2` forces WebGL 2, `?renderer=webgpu` WebGPU or an error, and `?renderer=auto` (the default) prefers WebGPU. `?light=daylight|golden-hour|overcast` (or the settings menu's Outdoor light) picks the [outdoor light preset](docs/outdoor-light.md), `?hour=H` or `?time=0.0…1.0` sets the clock. The linear canvas modes (`?color=`) were a three.js node-material path and are not drawn under render-engine; Grass Lab's meadow is (its grass as render-engine's grass field, `?grassSource=kit` for the kit's patches). See [docs/browser-render-engine.md](docs/browser-render-engine.md) for who owns what, the fallback smoke and the river route measured in Chromium.

## Map

A north-up minimap in the corner shows the terrain the player has explored, and `M` opens a large map to pan and zoom (`M` or `Esc` closes it). Rust draws its tiles from the same generation the world streams: ground by biome and rock, water, tree crowns, buildings and hillshade. The page remembers the explored chunks per seed in `localStorage`. See [docs/minimap.md](docs/minimap.md).

## Main menu

The page opens at a menu (`apps/web-three/src/menu/`) with the world seed, Outdoor light, Grass quality and the way to all settings and the seed workbench. The world loads behind it from the first moment and becomes its backdrop once the land is drawn. **Play** pressed too soon waits until at most 5 % of the picture is missing (`readiness.ts`, from the lane's `leftOut` draws, whose shaders are still compiling) and then enters by itself; pressed again, it enters at once. **Menu** comes back to it; its keys do not reach the player.

Until the script arrives, `index.html` says what the page is, and says so if the script fails. When the graphics, the generator or the kits cannot start, `PageFailure.tsx` covers the page with what happened, what to try and the errors.

A page opened with any URL switch is a capture, a test or a benchmark and goes straight in; `?menu=on` and `?menu=off` decide. `apps/web-three/scripts/menu-smoke.py` plays through it as a first visit does.

## Settings

The **Settings** button opens the ordinary settings menu, built on the shared settings foundation (`@moritzbrantner/settings-browser`, followed from its `browser-dist` branch; `bun.lock` records the exact commit). The foundation validates values and owns provenance, overlays and the persisted snapshot; `src/settings/` only declares Worldgen's definitions and maps the effective values to the renderer and world.

- **Graphics → Renderer**: Automatic (WebGPU with the WebGL 2 fallback), WebGPU only, or WebGL 2. A device preference saved in `localStorage`; applying it restarts the renderer. The menu shows the requested and the active backend.
- **Developer**: the diagnostics overlay. It lasts for the session and is never saved.
- **Grass**: the meadow's settings and presets ([docs/grass-lab.md](docs/grass-lab.md)): Show grass and flowers, and Grass quality, which also picks the grass field's view. They last for the session and are never saved.

The URL switches below still apply. They are command-line overlays, so they win over saved and session values for that page load and the menu marks those controls "Set by URL". Section and global resets remove saved and session values but keep URL switches. A benchmark route (`?benchmark=1`, `square`, `walk`, `reverse`, `orbit` or `roam`) neither loads nor saves preferences. Without usable storage, or with an unreadable saved snapshot, the menu says so and uses defaults.

## Diagnostics and traversal benchmark

Run the [rendering and gameplay benchmarks](docs/render-bench.md) for a repeatable comparison across native, WebGPU and WebGL 2. The collector records both rounds, checks coverage and distinguishes streaming delays from renderer work. Start with `python3 scripts/render-bench.py --help`.

Use `?diagnostics=1` to show the active and requested backend, each backend that did not start and why, the device (WebGPU adapter, canvas format and timestamp support, or the WebGL 2 renderer string) and the quality profile with what the device could not give it, the lane's CPU time, draws and triangles, chunk uploads, frame time, player chunk, visible/desired/cache/queue counts, worker generation and main-thread integration time, triangle approximation, and terrain collider count. `apps/web-three/scripts/backend-smoke.py` checks the fallback in Chromium.

Chunks become visible independently as their generation completes; overlapping active chunks keep their existing renderer resources while new edge chunks are still pending. Use `?benchmark=1&diagnostics=1` (or `benchmark=square`) to run the repeatable square traversal route at sprint speed for the current seed; `benchmark=walk` runs it at walking speed, `benchmark=reverse` sprints back and forth over one line, `benchmark=orbit` stands still while the camera turns, and `benchmark=roam` sends a bot to find where the player [gets stuck](docs/player.md#finding-where-the-player-gets-stuck). `?route=river` flies the native viewer's river route instead, paced at 60 frames per second, then times its four stills; `apps/web-three/scripts/river-route.py` runs it on both lanes. The reference budget is a bounded 7×7 active ring, no more than 96 cached mesh snapshots, 9 near-field terrain colliders, and no sustained generation queue growth. Compare frame time and worker/integration timings on the same browser, seed, and renderer backend; this is a development diagnostic, not a hardware-independent FPS promise. How chunk buffers cross from WASM to the worker and the scene, and which copies remain, is in [docs/browser-transfer.md](docs/browser-transfer.md). What #29 measured and removed across generation, transfer, collision and rendering is summarised in [docs/hot-paths.md](docs/hot-paths.md).

Add `?physics=probe` to run the same streamed near-field chunks through `physics-engine` as a non-authoritative diagnostic workload. Each of the 9 near-field chunks is admitted as the geometry Rapier collides with: its generated lattice as a prepared heightfield split along the same triangle diagonal as the drawn mesh, and its overhang as a prepared triangle mesh, under stable per-chunk keys, with preparations reused while a chunk is unchanged. The probe runs 48 sphere and box bodies and 4 capsule characters walking through the engine's character controller, and reports heightfield/overhang/triangle counts, dynamic/sleeping bodies, grounded characters, pair and narrow-phase tests, contact points, swept contacts, preparations and reuses, and advisory step time. Use `?benchmark=1&physics=probe` for the repeatable traversal comparison. Rays agree with Rapier's terrain within 1 mm, capsule sweeps within 2 cm and character traversal within 5 cm; see [docs/physics-probe.md](docs/physics-probe.md) for the comparison, measurements and remaining gaps. Rapier stays authoritative.

Use `?debug=biome`, `?debug=temperature`, `?debug=moisture`, or `?debug=continentalness` to visualize the authoritative fields emitted from Rust for the active chunks.

## Far terrain

Beyond the streamed ring (about 288 m), the native viewer and both browser lanes draw simplified far terrain out to 10.24 km (#150): `worldgen-core`'s `FarTerrain`, a world-aligned clipmap of the same surface in six levels from 32 m to 1 km steps, about 4 600 triangles, with a coarse biome tint, woods as a raised darker canopy (#152) and no scenery or collision. Its finest level fills every cell no shown chunk covers and meets the shown chunks on their own edge vertices, so there is no seam. Natively its own thread builds it; in the browser the generation worker does. Lanes upload only the parts that changed, as compact meshes. `--no-far` and `?far=off` draw the ring alone. See [docs/far-terrain.md](docs/far-terrain.md).

## Ground and rock dressing

The ground, the rocks and the trunks take asset-tooling's tiling detail normals (soil and litter, rough stone, conifer bark) world-mapped and triplanar, the banks a wet sheen from a per-vertex wetness `worldgen-core` gives each chunk, and the rocks damp moss on their tops: render-engine's surface effects, natively and in both browser lanes (#127). Fetch the maps with `apps/web-three/scripts/fetch-surface-detail.sh`; they are required, like every kit. See [docs/ground-dressing.md](docs/ground-dressing.md).

The trees and shrubs are asset-tooling's Greyhaven tree, pine and nature kits with render-engine's foliage treatment, natively and in both browser lanes (#155): a species per tree from the ground's ecology (`worldgen_core::tree_species`: conifers on thin, steep, cold or dry ground, broadleaves on deeper soil), one of three individuals and a tint per placement, the kits' levels of detail with dithered cross-fades, alpha-to-coverage leaf cards with translucency and the edge-on fade, wind from the kits' `_WIND` weights, and bark detail normals with moss. Fetch the kits with `apps/web-three/scripts/fetch-forest-kits.sh`; they are required, like every kit. `--no-forest` and `?forest=off` draw no trees or shrubs. See [docs/forests.md](docs/forests.md).

## Final terrain surface

`worldgen-core`'s `TerrainSurface` is the one sampler of the final, carved ground: chunk vertices, normals, slope, water depth and ground-rooted scenery all read it, at any world-space point and independent of mesh resolution. See [docs/terrain-surface.md](docs/terrain-surface.md) for the contract and the corrections it made.

## Hierarchical seeds

A saved `SeedSpec` sets explicit seeds per world, continent, region and subregion, with derived seeds for the rest and independent terrain, erosion, ecology and scatter layers. Area borders and the river network stay continuous across different seeds. Seed edits produce fingerprinted candidates and an impact report; accepted (and locked) output is never replaced until it is reviewed. In the browser, the seed workbench (Seeds, or Settings → World) edits saved specs, previews an edit's impact and regenerates only the chunks it changes. See [docs/seeds.md](docs/seeds.md).

## Imported terrain amplification

`AmplifiedTerrain` refines an imported, authored coarse geography (the MMORPG's geography fixture) to a finer lattice offline. It keeps every source sample, every exact-protected sample and every road and river profile unchanged, and adds slope-driven, multi-scale residual detail with seeds per area that blend without steps. Conflicting hard constraints fail closed with a conflict report. Tiles, areas and the whole region give identical output, and the quantized artifact carries input and output hashes. See [docs/amplification.md](docs/amplification.md).

## Erosion and drainage workbench

`ErosionWorkbench` bakes an amplified terrain offline over its whole window: priority-flood drainage, coarse-then-fine stream-power incision with capped deposition, hardness from per-area geology, strata and slope, and a thermal stage that tiles with a documented halo. Protected, boundary and water samples never change, no sample drains worse than before, and a bake that would break that fails closed. The `erode_fixture` example writes the reviewable candidate, an eroded unamplified baseline, matched maps, game-scale crops and a report. See [docs/erosion.md](docs/erosion.md).

## Ecological scatter workbench

`ScatterWorkbench` scatters trees, boulders, shrubs, debris and a runtime grass coverage mask offline over the eroded candidate's final surface (slope, elevation, moisture from drainage, water distance) and the imported fixture's authored guides. Candidates come from rust-kernels' bounded-rounds priority dart throwing on a globally addressed cell grid with independent seed streams per area and layer, so any tiling, chunk order or LOD gives the same `<layer>:<cx>:<cz>:<k>` identities and positions. Each call evaluates the kernel's halo of 2 · rounds · spacing, plus one spacing of context across areas and species; exact protection, corridors, hand placements, sites, crossings and accepted placements only remove. Solids name the collision the consumer must supply. The `scatter_fixture` example writes the candidate, MMORPG dressing-shaped exports, a comparison with the current scatter and diagnostic maps. See [docs/scatter.md](docs/scatter.md).

## Hydrology

Hydrology is generated in `worldgen-core` from world-space coordinates. A deterministic 512-unit region chooses at most one lake center and level; a continuous meandering river corridor uses the same seed and world-space samples on either side of every chunk edge. The core carves banks below each water surface and emits water mesh indices as part of the chunk snapshot. The frontend only renders that mesh, so chunk order and streaming cannot change water topology.

The [river](docs/river-surfaces.md) descends towards increasing z through pools and faster drops. Bluffs alternate with low banks. Groves share the distant canopy's ecology field, with alders and shrubs along dry banks.

## Enterable buildings

On the browser's default `green hills` seed, open `?view=-2.126,67.999,180,0` and press W to enter the house. Press S to back out. Follow the [river survey](docs/river-surfaces.md) from the headwater pool to the receiving lake. Try `?view=99,89,61,-15,14` for the cliff and `?view=-10,1193,83,-31,51` for the mouth. Existing checkouts should refresh the Outpost kit once with `bash apps/web-three/scripts/fetch-outpost-kit.sh`.

[Houses, farmhouses and smithies](docs/buildings.md) share the same room and placement system. Asset Tooling supplies collision from the building modules, floor and furniture. The page uses the actual [tree and rock collision meshes](docs/terrain-collision.md) at the transforms used for drawing. Rapier still handles character motion and the generated terrain heightfield.

## Grass Lab

A deterministic, terrain-following meadow of asset-tooling's `greyhaven-meadow` kit (#78, #125), drawn through render-engine in the native viewer and in both browser lanes. Its grass is render-engine's procedural grass field (#142 natively, #156 in both browser lanes, from the same per-chunk cover), the kit drawing its flowers; `--grass-source kit` and `?grassSource=kit` draw the kit's grass patches instead. `worldgen-meadow` places the kit's grass, dry grass, tall grass and flower patches over each streamed chunk snapshot: world-space cells with stable identities, coverage from biome, moisture, water and slope, coherent stands and flower drifts, tall grass on the banks, roots on the drawn triangles. Tiles of 16 m show a nested prefix of their patches through near, mid and far fields measured from the camera, and switch to the kit's `lod1` meshes past the detail distance. A quality ladder (low, medium, high: asset-tooling #960's 680M, GTX 1660 and RTX 3060 Ti tiers) sets density, reach and grass shadows. The grass has no colliders. Fetch the kit with `apps/web-three/scripts/fetch-meadow-kit.sh`; it is required, like every kit. The settings menu has Grass and Grass quality, `?grass=off|low|medium|high` pins them for a page load, and the native viewer takes `--grass off|low|medium|high`. See [docs/grass-lab.md](docs/grass-lab.md) for the design, the measured cost per quality and render-engine's capability gaps.

## Deliberately out of scope

Water simulation, mining and crafting, persistence, NPCs, multiplayer and WebGPU-only compute generation. [The roadmap](docs/roadmap.md) lists what has been built and what is in progress.

## Run worldgen from ProcGen Studio

`cargo run --release -p worldgen-studio -- REQUEST.json OUT_DIR` writes an area's minimap, 16-bit heightfield and routes for a JSON request and prints a manifest with their digests, without a GPU, browser or kits. ProcGen Studio's page runs the same request in the browser. See [docs/studio-producer.md](docs/studio-producer.md) for the fields and how to add an output.

## Grow a world around a Studio landform

Build with `cargo build --release -p worldgen-wgpu-viewer`. Use a Studio limestone-cliffs or mesa-scree kit with a regular `terrain` grid. Set `KIT` to the kit directory and choose the centre X, Z in metres and a positive uniform scale with `--at` (default `0,0,4`).

```sh
heavy --gpu target/release/worldgen-wgpu-viewer --landform "$KIT" --at 0,0,4
heavy --gpu target/release/worldgen-wgpu-viewer --landform "$KIT" --at 0,0,4 --river --route /tmp/landform-flight --capture --quality high --size 1920x1080
```

The native viewer takes relative heights from the most detailed terrain mesh and blends them into the upland with a tapered elliptical boundary before river grading and carving. The streamed ground, distant terrain, ground queries and planting use that surface. Worldgen supplies its own materials, rocks and vegetation. This mode handles one height grid per world. Use inspection mode below for individual baked rock meshes or overhangs.

[View limestone](docs/images/landform-cliff.jpg) · [View mesa](docs/images/landform-mesa.jpg)

## Inspect a ProcGen Studio bake

With the ordinary world kits fetched, build with `cargo build -p worldgen-wgpu-viewer`. Pass the run directory printed by Studio's Geometry bake to `heavy --gpu target/debug/worldgen-wgpu-viewer --studio RUN_DIR --no-forest`. On an unshared machine without heavy, invoke the binary directly. The [source generators](docs/techniques.md#local-studio-previews) run offline in asset-tooling. Use the hamlet or landforms workflow in the sibling procgen-studio checkout.

The viewer frames the baked meshes side by side at metre scale on the generated surface. Fly with the usual controls. This native inspection mode keeps the meshes resident and adds no collision, streaming rules or browser features. The placements are for visual review. Use `WORLDGEN_STUDIO_HAMLET=RUN_DIR cargo test -p worldgen-scene studio::` with a hamlet bake to exercise render-engine's kit reader and scene composition without a GPU.

For distance-dependent detail, run `bun scripts/studio-lods.ts RUN_DIR NEW_KIT_DIR` in the sibling asset-tooling checkout with absolute paths and its Blender toolchain. Pass the resulting directory to the same `--studio` option. The viewer loads eligible levels once. Low quality skips full detail on multi-level pieces. Moving the camera blends adjacent levels at the kit's projected-size thresholds. Verify the three hamlet pieces and their live mesh handles with `WORLDGEN_STUDIO_LODS=NEW_KIT_DIR cargo test -p worldgen-scene optimized_hamlet -- --ignored`.

[Measure and record LOD transitions](docs/native-render-engine.md#studio-lod-flights) with the native viewer.

Measure kit loading with `cargo build --release -p worldgen-scene --example studio_load` followed by `target/release/examples/studio_load RUN_DIR KIT_DIR [MORE_DIRS...]`. Each directory is loaded into a fresh CPU mirror at high and low quality, alternating order for seven runs after a warm-up. Compare bytes read and median microseconds. The measurement includes opening the kit, decoding and composing instances. It excludes cold disk startup, terrain generation, shader compilation, GPU upload and frame time.
