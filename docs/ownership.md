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

## Where the code does not follow this yet (2026-12-12)

- **The WebGL 2 lane's own kit readers.** The native viewer and the WebGPU lane read every kit
  through `render-engine-kits` (`crates/worldgen-scene`'s `kits`, #193). The WebGL 2 lane still
  has a TypeScript reader of each (`forestKit.ts`, `rockKit.ts`, `meadowKit.ts`,
  `outpostKit.ts`, `terrainKit.ts`, `surfaceDetail.ts`), which skips conventions the kits use
  (the trees' normal maps, their object-space normal maps and baked occlusion on `TEXCOORD_1`).
  They go with #193 part 3.
- **Bridges beside the reader.** Three things `worldgen-scene` does around the reader until
  render-engine offers them: the rocks' 2048 px texture budget (render-engine#553), the terrain
  set's layers (render-engine#554), and one material per kit material across scenes
  (render-engine#555).
- **Composition twice.** The native viewer and the WebGPU lane compose through
  `crates/worldgen-scene` (layers, materials, tints, the kits' layers and the chunk lifecycle);
  the WebGL 2 lane (`webgl2Lane.ts` and the `*Layer.ts` files) still composes the same layers,
  materials and tints in TypeScript, until render-engine draws a wasm consumer's `World` on
  WebGL 2 (render-engine#551).

## Target: compose once in Rust

1. **One composition crate.** The layers, materials, tints, kit loading (through
   `render-engine-kits`) and the per-chunk handles move into one Rust crate under `crates/`, used
   by the native viewer and, compiled to wasm, by the page. Generation crates still do not depend
   on render-engine; only this crate and the applications do.
2. **One `World` for both browser lanes.** On WebGPU the wasm composition drives render-engine's
   `World` as natively. On WebGL 2 the same `World` calls are replayed by three-lighting
   (render-engine's job: a `World` whose meshes, textures, materials and instances three-lighting
   draws). The page then keeps the frame loop, camera, input, Rapier and the UI, and no
   per-layer rendering code.
3. **Order.** The engine half (the WebGL 2 `World`) and the worldgen half (adopting
   `render-engine-kits` and moving the native and WebGPU composition into the shared crate) run in
   parallel; the WebGL 2 lane switches over when the engine half lands, and the TypeScript
   loaders and lane composition are deleted.

New content (ivy, moss and the rest) waits for the shared reader and composition, so it is
written once.
