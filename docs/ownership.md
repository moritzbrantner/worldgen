# Ownership: assets, rendering, placement

Where each part of a visible thing in the tech demo lives, across asset-tooling, render-engine
and worldgen. `AGENTS.md` keeps the short rules; this page has the reasons and the plan for what
does not follow them yet.

## Who owns what

| What | Owner | Where |
| --- | --- | --- |
| Models: meshes, textures, levels of detail, crowns, collision proxies | asset-tooling | its Blender recipes, published as kits (rolling releases, `docs/kit-standard.md` there) |
| Blender geometry-node workflows | asset-tooling | `adapters/blender/` and its node-group library; Blender authors, asset-tooling prepares, reviews and exports |
| An asset's look: colours, card density, the crown core, switch distances, attach points | asset-tooling | the recipe's parameters and the kit descriptor |
| Reading a kit: glTF, KTX2 and the descriptor into meshes, materials and level chains | render-engine | `render-engine-kits` (Rust) and three-lighting's `kits` module (WebGL 2), checked against the same fixtures (render-engine#347) |
| Drawing: materials and their treatments (foliage, bark, layered ground, water), wind in the shader, skinning, level cross-fades, instancing, culling, quality profiles | render-engine | the engine, `render-engine-kits`' presets, three-lighting for WebGL 2 |
| Animation data: `_WIND` weights, skeletal clips | asset-tooling | the kit |
| Animation playback | render-engine | wind, skinning, cross-fades |
| Animation state: wind strength, which clip plays when | worldgen | the consumer |
| Placement: what grows or stands where, and how big | worldgen | deterministic Rust in `crates/` (`worldgen-core`, `worldgen-forest`, `worldgen-meadow`), from the world's fields and the kits' declared fit (attach, crown, footprint) |
| How the world uses an asset: species mix, density, biome tint | worldgen | generation settings |
| Scene composition: which kit, material and layer each generated thing draws with, the chunk lifecycle | worldgen | once, in Rust (below) |
| Quality choices: shadow range, level scale, tiers | worldgen picks, render-engine offers | the quality profile over render-engine's API |

## Rules that follow

- worldgen never parses glTF or KTX2 and never repairs geometry. A wrong asset is fixed in
  asset-tooling and republished (the inside-out old-growth roots, 2026-12-12); a kit convention
  worldgen needs is added to render-engine's reader, not beside it.
- A material treatment that needs kit data is a `render-engine-kits` preset; one that needs none
  is a `StandardMaterial` constructor in render-engine. worldgen passes values, it does not
  write shading.
- Placement reads what a kit declares (attach points, crowns, footprints, maximum distances)
  instead of hard-coding asset sizes.
- Scene composition is written once. A change to what a layer draws with is one change in Rust,
  not one per viewer and lane.
- Kits are required (#194). worldgen draws no stand-in for a kit asset: a missing kit is an error
  naming its fetch script (the native viewer stops, the page shows it), and a generated thing
  with no kit asset gets an asset-tooling issue, not a placeholder shape. Asset Tooling supplies collision
  geometry. Worldgen selects and places the matching shapes. Rapier owns
  runtime contacts, the player capsule and the procedural terrain heightfield.

## Where the code does not follow this yet (2026-12-13)

Since #193 part 3 every lane reads every kit through `render-engine-kits` and draws one
composition, `crates/worldgen-scene`: natively and on WebGPU in a `World` on the device, on
WebGL 2 in a mirrored `World` that three-lighting's `WorldMirror` draws (render-engine#551). The
TypeScript kit readers and the WebGL 2 lane's own layers are gone. What is left beside it:

- **Bridges beside the reader.** Things `worldgen-scene` does around the reader until
  render-engine offers them: the rocks' 2048 px texture budget (render-engine#553), the terrain
  set's layers and their texture arrays (render-engine#554), and one material per kit material
  across scenes (render-engine#555). The ivy and moss kits' `attach` and `fit` are read beside
  the reader in `worldgen-scene`'s kit tests (render-engine#568).
  The terrain set's per-layer `sampling` (hex tiling, render-engine#550) is read there too
  (`ground_stochastic`), until the reader reads the set's layers.
- **Measured until declared.** No tree kit declares its trunk's radius and no rock kit where moss
  may lie, so `worldgen-scene`'s `sites` measures them on the meshes through the reader into
  `worldgen_forest::overgrowth`'s `TRUNKS` and `ROCK_TOPS` (asset-tooling#1135,
  [ivy and moss](ivy-and-moss.md)).
- **Bridges beside the mirror.** The WebGL 2 lane batches by mesh and material alone instead of
  the mirror's 64 m cells (render-engine#560). Holding a batch until its programs have linked and
  its resources are up is the mirror's own since render-engine#558 (`new WorldMirror({ renderer,
  uploadBudget })`).
- **The page's ground tint.** The terrain the page hands both lanes is tinted under the grass
  field and the forests' litter in TypeScript (`GroundTint`, `tintGround`, `tintLitter`), checked
  against `worldgen-meadow`'s and `worldgen-forest`'s fixtures; natively `worldgen-scene` tints it
  (`tint_ground`). Moving the page's tint into the composition would leave one copy.
- **KTX2 on the WebGPU lane's main thread.** The WebGL 2 lane runs its whole composition in a
  worker, so its kits are read and transcoded off the main thread; the WebGPU lane's `World` lives
  with its device on the main thread, and the reader transcodes there until it takes maps
  transcoded elsewhere (render-engine#559).

## Compose once in Rust (#193, done 2026-12-13)

1. **One composition crate.** The layers, materials, tints, kit loading (through
   `render-engine-kits`) and the per-chunk handles move into one Rust crate under `crates/`, used
   by the native viewer and, compiled to wasm, by the page. Generation crates still do not depend
   on render-engine; only this crate and the applications do.
2. **One `World` for both browser lanes.** On WebGPU the wasm composition drives render-engine's
   `World` as natively. On WebGL 2 the same `World` calls are replayed by three-lighting
   (render-engine's job: a `World` whose meshes, textures, materials and instances three-lighting
   draws). The page then keeps the frame loop, camera, input, Rapier and the UI, and no
   per-layer rendering code.
3. **Order.** The engine half (the WebGL 2 `World`, render-engine#551) and the worldgen half
   (adopting `render-engine-kits` and moving the native and WebGPU composition into the shared
   crate, #196–#198) ran in parallel; the WebGL 2 lane switched over when the engine half landed,
   and the TypeScript loaders and lane composition were deleted (#193 part 3).

New content (ivy, moss and the rest) is written once, in `worldgen-scene`, and every lane draws
it.
