# Ownership: assets, rendering, placement

Where each part of a visible thing in the tech demo lives, across asset-tooling, render-engine
and worldgen. `AGENTS.md` keeps the short rules; this page has the reasons and the plan for what
does not follow them yet.

## Who owns what

| What | Owner | Where |
| --- | --- | --- |
| Models: meshes, textures, levels of detail, crowns, collision proxies | asset-tooling | its Blender recipes, published as the kits of moenarch-games/kit-nature, kit-places and kit-characters (rolling releases, `docs/kit-standard.md` there) |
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

## Overlaps with procgen-studio

Terrain, streets and scatter can be made both here and in
[procgen-studio's geometry graphs](https://github.com/moritzbrantner/procgen-studio/blob/main/projects/geometry/README.md)
(`landforms`, `street`, `hamlet`, `groundcover`). procgen-studio and Blender, through
asset-tooling, own bounded hero assets: the things published as kits. worldgen owns streamed
terrain, roads and settlement ways, and the placement of everything it streams (owner-approved
plan, asset-tooling#1290 L4.4).

| Content | Owner | Where |
| --- | --- | --- |
| Streamed terrain and far terrain | worldgen | `worldgen-core`'s `surface.rs` and `far.rs` ([far terrain](far-terrain.md)) |
| Rivers and lakes | worldgen | `worldgen-core`'s `surface.rs` ([river surfaces](river-surfaces.md)) |
| Roads, streets, lanes and paths on the ground | worldgen | `worldgen-core`'s `settlements/ways.rs`, drawn by `worldgen-scene`'s `ways.rs` ([settlements](settlements.md)) |
| Settlement plans: sites, streets, blocks, plots and what fills them | worldgen | `worldgen-core`'s `settlements/` ([settlements](settlements.md)) |
| Scatter and placement: trees, meadow, rocks, buildings | worldgen | `worldgen-core`, `worldgen-forest` and `worldgen-meadow` ([forests](forests.md), [rocks](rocks.md), [buildings](buildings.md)); `scatter.rs` for an imported geography ([scatter](scatter.md)) |
| A bounded landform or cliff piece | procgen-studio and asset-tooling | the graph in procgen-studio's `projects/geometry` (`landforms`, `limestone-cliffs`), its generator in asset-tooling's `adapters/blender/` |
| A hero building or prop | procgen-studio and asset-tooling | the graph under procgen-studio's `projects/` (`geometry`, `outpost`, `settlement`), its generator in asset-tooling |
| A street or path tile used as a kit piece | procgen-studio and asset-tooling | the graph in procgen-studio's `projects/geometry` (`street`) or `projects/field-path`, its generator in asset-tooling |

- A Studio graph that produces terrain, roads or scatter for a streamed world is a preview or a
  kit input, not a second generator for the world. worldgen reads only kits from it. The native
  viewer's [`--studio`](../README.md#inspect-a-procgen-studio-bake) is such a preview, and its
  [`--landform`](../README.md#grow-a-world-around-a-studio-landform) such an input: one kit's
  height grid, blended into the terrain worldgen generates.
- To decide a new case, ask whether the result has to continue across a chunk border. If it
  does, it belongs here. If it is one piece with its own origin, it belongs in asset-tooling with
  a Studio graph, and worldgen places it.

procgen-studio's
[world building field guide](https://github.com/moritzbrantner/procgen-studio/blob/main/docs/domain/world-building.md#find-the-one-owner-of-terrain-roads-scatter-trees-and-rocks)
states the same split from the Studio side, with the generators for trees and rocks. The opposite
direction, procgen-studio running worldgen for a minimap, heightfield and routes, is the
[Studio producer](studio-producer.md): the generation stays here.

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
- **Measured until declared.** Not every rock kit declares where moss may lie, so
  `worldgen-scene`'s `sites` measures it on the meshes through the reader into
  `worldgen_forest::overgrowth`'s `ROCK_TOPS` (asset-tooling#1135,
  [ivy and moss](ivy-and-moss.md)).
- **Bridges beside the mirror.** The WebGL 2 lane batches by mesh and material alone instead of
  the mirror's 64 m cells (render-engine#560). Holding a batch until its programs have linked and
  its resources are up is the mirror's own since render-engine#558 (`new WorldMirror({ renderer,
  uploadBudget })`).
- **The page's ground tint.** The terrain the page hands both lanes is tinted under the grass
  field and the forests' litter in TypeScript (`GroundTint`, `tintGround`, `tintLitter`), checked
  against `worldgen-meadow`'s and `worldgen-forest`'s fixtures; natively `worldgen-scene` tints it
  (`tint_ground`). Moving the page's tint into the composition would leave one copy.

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
