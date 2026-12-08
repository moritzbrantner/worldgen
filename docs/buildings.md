# Buildings

The ordinary world's overhang arches are now buildings from asset-tooling's
modular `outpost-kit` (#126, owner decision 2026-12-08). Each arch had two
pillars under a lintel, drawn as dark rock.

Generation owns:

- where each building stands;
- which plan it follows;
- how it is turned;
- its roof covering;
- its collision.

The renderers own the kit and fit its compositions to the placement.

## Placement (`worldgen-core`, `buildings.rs`)

- **Same spots.** A building takes the arch's cell hash and the same share
  of chunks: the `present ≥ 0.78` test and the spot's position in the middle
  36 % of the chunk. It may move up to 8 m in 4 m steps, and be turned in
  quarter turns, to find the flattest footing. Ties go to the spot itself,
  then to the hashed turn. A footing that would stand in water is never
  taken. A chunk where every footing would has no building.
- **Plans.** The kit's compositions:

  | Plan | Footprint | Ridge | Share |
  | --- | --- | --- | --- |
  | `house` | 8 × 6 m | along its width | 45 % |
  | `farmhouse` (with a hearth wall) | 8 × 7 m | along its width | 30 % |
  | `smithy` | 6 × 7 m | along its depth | 25 % |

  Walls are 3.6 m, and the roof is a 30° gable with its ridge at the kit's
  `ridgeTop`. A second hash picks the roof: shingle (60 %) or slate.
  `BuildingPlan` holds these numbers. A test checks them against the fetched
  kit's descriptor.
- **On the ground.** The base sits `PLINTH_BURY` (0.4 m) under the highest
  ground under the footprint, so the uphill side hides at most that much of
  the kit's 0.5 m plinth. Where the ground falls further, a stone foundation
  fills down to the lowest ground (`foundation`). Nothing floats, and nothing
  is buried past its plinth.
- **Collision.** The `cave_*` trimesh channels, near-field collision as the
  arch was, now hold the building's massing: a closed box over the footprint,
  from the bottom of the foundation to the wall top, under the roof's prism
  up to the ridge. That is 16 triangles, against the arch's 36. Rapier and the
  physics probe take it unchanged.
- **Snapshot.** `ChunkSnapshot.buildings` lists the chunk's placement (zero
  or one). It crosses to the browser with the trees in the chunk's header.

On `green hills`, 60 buildings stand within ±8 chunks of the origin. Their
ground rises 0.23–3.6 m under the footprint, with a median of 0.5 m. Over 90 %
need a foundation under 1 m.

## Drawing

`worldgen-outpost` composes every building for every renderer. It reads the
descriptor's compositions and places each module on a building: plan
transform × composition item, with the roof modules swapped to the
building's variant. It also builds the stone foundation's sides (world-space
UVs, metres / 2). Behind its `render` feature, a building layer uploads the
kit's modules once (one mesh and one material per module primitive) and gives
each building its instances and foundation mesh. The native viewer and the
browser's WebGPU lane share that layer, as they share the meadow's. The kit
comes from `apps/web-three/public/kits/outpost`, which
`apps/web-three/scripts/fetch-outpost-kit.sh` fills. The Pages build fetches
it too.

- **Native** (`apps/wgpu-viewer/src/outpost_kit.rs`). The viewer reads every
  module and roof variant the compositions place, with node transforms baked
  in, and the kit's materials (KTX2 base colour, normal and
  metallic-roughness maps, transcoded by `basisu`). Its chunks retain the
  buildings' instances like the trees.
- **Browser** (`apps/web-three/src/render/outpostKit.ts`). The page fetches the
  same files once. It asks `worldgen-wasm` (`outpost_modules`) which scenes to
  load, bakes their node transforms and transcodes the textures to RGBA8 with
  three's KTX2 loader. The WebGPU lane hands the kit to `apps/web-render`
  (`setOutpostDescriptor`, `addOutpostTexture`, `addOutpostMaterial`,
  `addOutpostPrimitive`, `finishOutpostKit`). A chunk's buildings cross packed
  with it (`worldgen_outpost::pack`). The WebGL 2 lane composes through
  `worldgen-wasm`'s `OutpostCompositions`, the same code. It draws one
  `InstancedMesh` per module primitive per chunk with three-lighting's
  `LitMaterial` (base colour, normal and metallic-roughness maps, the kit's
  tangents) and the foundations as meshes.
- **Order and fallback.** The kit loads after the first chunks. Until then,
  and wherever it cannot be read, a lane draws each building's collision
  massing in plain plaster. When the kit arrives, both browser lanes redraw
  the chunks already shown with their buildings.

## Kit gaps (asset-tooling #992)

- **LOD chains.** The kit has one level of detail: about 10.5k triangles a
  house and 9.5k a smithy, at every distance. Coarser levels, down to a
  massing impostor, would serve far chunks and the low and medium tiers.
- **Foundations and steps for slopes.** The kit's plinth is 0.5 m, and
  `green hills` needs up to 3.6 m. The foundation here is a plain box of the
  kit's stone. Plinth-extension or socle modules on the kit's grid, and door
  steps, would make hillside buildings read as built.
- **Wear.** No lane uses the kit's wear masks yet (mmorpg's native client
  does not use them either).

## Evidence

The candidate on the [scene acceptance route](scene-acceptance.md) is in
[`docs/acceptance/buildings/`](acceptance/buildings/), next to the
[river surfaces candidate](acceptance/river-surfaces/) it follows. Same seed,
poses, preset and machine (RTX 3060 Ti, 1920 × 1080, quality high,
2026-12-08). The house view shows a house across the river: it stands in a
meander with no dry way up to it.

| Native, river route | Before (river surfaces) | After (buildings) |
| --- | --- | --- |
| GPU ms per frame (median / p95) | 3.29 / 6.20 | 1.49 / 3.38 (shared GPU: medians move by 1–2 ms between runs) |
| CPU ms per frame (median / p95) | 2.02 / 5.77 | 2.29 / 10.42 |
| Draws per frame (median / p95) | 47 / 59 | 88 / 113 |
| Visible instances (median) | 1 441 | 1 641 |
| Main-view triangles (median) | 208 942 | 234 122 |
| Collision: overhang triangles along the route | 612 (17 arches) | 272 (17 buildings) |
| Collision digest | `496b3bed3e071f87` | `7af2700d36a7c89f` (by design: massing replaces arches) |
| Snapshot digest | `8abb6649ff2f657b` | `8418bca79ab272e6` |
| Heightfield cells | 87 040 | 87 040 |

The ground, its normals, climate, water and scenery are unchanged. The
heightfield cells match, and `ground_channels_match_main_before_the_shores`
still passes, as its golden chunks have no building. Only the collision
trimesh and the new `buildings` channel move.

### Both browser lanes (#126, PR B)

The candidate with the browser lanes drawing the kit is in
[`docs/acceptance/buildings-browser/`](acceptance/buildings-browser/), on the
same route and machine. Neither lane had page errors.

| Per route frame (p50 / p95) | Massing (PR A) | Kit (PR B) |
| --- | --- | --- |
| WebGPU draws | 153 / 176 | 304 / 367 |
| WebGL 2 draws | 440 / 536 | 949 / 1 190 |

GPU milliseconds at the house view: WebGPU 1.72, native 1.61. WebGL 2 takes
5.7 ms of wall time over 120 frames, with a 1-pixel read-back. The draws
double because each kit material is its own draw per chunk. LOD chains
(asset-tooling #992) and merged module meshes per material would bring them
down.
