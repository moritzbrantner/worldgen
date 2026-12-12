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
  is buried past its plinth. In front of the door, `door_drop` records how far
  the ground lies under the base (#146): the door steps go down that far, in
  the kit's 0.25 m treads, at most four.
- **Clearings** (#146). No tree, shrub, rock or meadow patch stands in a
  building: scenery keeps clear of its footprint, chimney and steps
  (`BuildingPlacement::clearing`) by 3 m for trees, 1.5 m for shrubs and
  1.2 m for rocks, and the meadow's patches and grass field by the clearing
  itself. A building's clearing lies within its own chunk.
- **Collision.** The `cave_*` trimesh channels, near-field collision as the
  arch was, now hold the building's massing: a closed box over the footprint,
  from the bottom of the foundation to the wall top, under the roof's prism
  up to the ridge (16 triangles). Since #146 it also holds the chimney with
  its socle (a box out of its wall, from under the socle to the chimney top,
  12 triangles) and, where there are steps, a ramp from the threshold down to
  the ground in front (8 triangles). Rapier and the physics probe take it
  unchanged.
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
UVs, metres / 2). `worldgen-scene`'s building layer uploads the
kit's modules once (one mesh and one material per module primitive) and gives
each building its instances and foundation mesh. The native viewer and the
browser's WebGPU lane share that layer, as they share the meadow's. The kit
comes from `apps/web-three/public/kits/outpost`, which
`apps/web-three/scripts/fetch-outpost-kit.sh` fills. The Pages build fetches
it too.

- **Native and WebGPU** (`worldgen-scene`'s `BuildingLayer::load`, #193).
  render-engine's kit reader reads every module and roof variant the
  compositions place, with node transforms baked in, and the kit's materials
  as the kit states them (KTX2 base colour, normal and metallic-roughness
  maps): natively from the fetched directory, on WebGPU in the wasm over the
  files the page fetched as it asked (`kitNeeds`). A shown chunk retains its
  buildings' instances at their level of detail, like the meadow's.
- **WebGL 2** (`apps/web-three/src/render/outpostKit.ts`). The page fetches the
  same files once. It asks `worldgen-wasm` (`outpost_modules`) which scenes to
  load, bakes their node transforms and transcodes the textures to RGBA8 with
  three's KTX2 loader, until the lane draws `worldgen-scene`'s composition
  (#193 part 3). A chunk's buildings cross packed with it
  (`worldgen_outpost::pack`). The WebGL 2 lane composes through
  `worldgen-wasm`'s `OutpostCompositions`, the same code. It draws one
  `InstancedMesh` per module primitive per chunk with three-lighting's
  `LitMaterial` (base colour, normal and metallic-roughness maps, the kit's
  tangents) and the foundations as meshes.
- **Order and fallback.** The kit loads after the first chunks. Until then,
  and wherever it cannot be read, a lane draws each building's collision
  massing in plain plaster. When the kit arrives, both browser lanes redraw
  the chunks already shown with their buildings.

## Levels, socles and steps (#146)

The kit's descriptor v2 (asset-tooling #992) gives every plan a level-of-detail
chain, socles and door steps, which `worldgen-outpost` reads:

- **Levels.** `lod0` (the modules) to `lod3` (each item's coarser variant,
  `itemLevels`) and a 32-triangle impostor. A building takes the kit's rule:
  the finest of its tier's levels whose minimum screen size (times the
  tier's scale) its bounding sphere still covers from the camera. The quality
  profile picks the tier (high, medium → mid, low); the low tier never draws
  `lod0`. The native viewer and the WebGPU lane swap a building's retained
  instances when its level changes (`ShownBuildings`, each frame like the
  meadow); the WebGL 2 lane builds each level's group once and shows one.
- **Socles.** Under the walls, corners and chimney, the kit's
  `foundation-*-<cm>` modules replace the plain stone box: the lowest height
  (0.5–4 m) that reaches through the foundation and 0.2 m into the ground.
  Uphill they run into the ground. A kit without socles keeps the box.
- **Steps.** The kit's `steps-1` to `steps-4` at the door, one tread per
  0.25 m of door drop, on `lod0` and `lod1`.

## Kit gaps (asset-tooling)

- **Coarse roofs are shingle only.** The roofs' `lod1`–`lod3` exist in
  shingle; slate buildings draw them in the slate material instead.
- **Seams at module joints.** Adjacent wall modules each end in a post, so
  joints show paired posts with a sliver of plaster between them that runs
  through the beams. On the hearth gable thin vertical lines show beside the
  corner posts (owner report, 2026-12-08). Both are in the modules' meshes:
  worldgen places them on the kit's 2 m grid as its compositions say.
- **Wear.** This release has no wear masks; no lane ages the kit.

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

### Levels, socles and steps (#146)

The candidate is in [`docs/acceptance/buildings-lod/`](acceptance/buildings-lod/),
on main with #144 and #145 (the native meadow is render-engine's grass field).
The route ran with `--building-shots` natively, which adds slope, chimney and
steps close-ups and the steepest building from 40, 100 and 200 m
([`closeups.jpg`](acceptance/buildings-lod/closeups.jpg)).

![Slope, chimney, steps; 40, 100 and 200 m (native)](acceptance/buildings-lod/closeups.jpg)

Native, one build, back-to-back timed runs, with every building at `lod0`
against the kit's levels:

| Native, river route | All at `lod0` | Levels |
| --- | --- | --- |
| Draws per frame (median) | 80 | 80 |
| Main-view triangles (median) | 67 612 | 46 810 (−31 %) |
| Shadow triangles (median) | 302 598 | 217 852 (−28 %) |
| GPU ms per frame (median) | 3.68 | 3.82 |
| CPU ms per frame (median) | 1.57 | 1.85 |
| Views' main-view triangles | 58–126 k | 46–77 k |
| Views' draws | 68–101 | 53–129 |

- **Triangles, not draws.** render-engine draws each module mesh once for all its
  instances, so a view with buildings at three levels draws three sets of
  modules: draws fall at some views and rise at others. On this GPU the frame
  is not bound by triangles there, and GPU time stays within noise.
- **WebGL 2** draws one `InstancedMesh` per module primitive per chunk, so its
  coarser levels do cut draws: 949 → 681 per route frame (p50); the views'
  wall times are 5.0–6.5 ms (5.6–7.1 before).
- **WebGPU** draws went from 304 to 364 per route frame (p50), for the same
  reason as natively; its views take 2.2–4.0 GPU ms (1.7–2.8 before, on a
  different run). Water reflections keep every plane here as in #147:
  render-engine's hidden-water skip (#307) invalidated WebGPU command buffers
  and blacked out stills.
- **Generation and collision** move by design: trees 8 578 → 8 338, shrubs
  1 769 → 1 758 and rocks 4 372 → 4 322 along the route, as they clear the
  buildings; building collision 272 → 484 triangles (chimneys and steps).
  Snapshot digest `2b7cfe147375b82b`, collision digest `e4e6cc76bacd6833`.
