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

- **From plots** (#259). Houses come from the settlement rules
  ([settlements](settlements.md#first-look-259)): a village or hamlet house
  stands at the front of its house plot, its door to the street
  (`BuildingPlacement::yaw`, any angle), and may move up to 2 m along the
  frontage to flatter ground. A lone farm is a settlement of one plot: its
  house takes a spot in its 112 m farm cell where the land suits building,
  may move up to 8 m in 4 m steps and is turned in quarter turns from a drawn
  angle to the flattest footing, as the houses at the overhang arches' spots
  did before (#126). A footing that would stand in water is never taken.
  `fit_building` settles both on the ground; `chunk_buildings` lists the
  houses whose centre lies in a chunk.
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
- **On the ground.** The site search checks the approach and rejects wet or
  steep entrances. A 9 × 9 grid under the chosen plan sets the finished floor
  45 mm above the highest sample. Sites requiring a foundation over 1 m or
  a door drop over 60 cm are omitted. A street house facing rising ground
  lifts its floor to the ground before its door instead, up to a 1.3 m
  foundation and the kit's four treads (1 m) down; past that its plot is a
  garden.
- **Clearings** (#146). No tree, shrub, rock or meadow patch stands in a
  building: scenery keeps clear of its footprint, chimney and steps
  (`BuildingPlacement::clearing`) by 3 m for trees, 1.5 m for shrubs and
  1.2 m for rocks, and the meadow's patches and grass field by the clearing
  itself, whichever chunk owns the house: a chunk gathers the settlement
  plan of its ground and a 24 m margin (#259), and the snapshot's `bare`
  layer keeps the grass off the clearing in every chunk it reaches.
- **Garden** (#255, #259). A house's plot is its garden: the lawn rule tends
  it in full, fading into the wild over 2.5 m beyond (`worldgen-core`'s
  `land_use`); a lone farm's plot reaches 3.8 m beyond the clearing, where
  its hedge stood before. The snapshot carries the value per vertex
  (`ChunkSnapshot::tended`); the grass grows a mown lawn there
  ([grass lab](grass-lab.md#mown-lawns-in-house-gardens-255)).
- **Collision.** `building_solids` gives a house as convex solids: walls,
  lintel, gables, roof, chimney, open door leaf, partition, floor and
  furniture ([houses and furniture](terrain-collision.md#houses-and-furniture)).
  The 1.2 × 2.2 m entrance has a smooth ramp over the edges of the drawn
  steps. Nobody walks under a table. Hinged doors stay open.
- **Snapshot.** `ChunkSnapshot.buildings` lists the houses whose centre lies
  in the chunk (#259). It crosses to the browser with the trees in the chunk's
  header, and the solids as two arrays beside it. `cave_*` holds the same
  houses as one closed mesh (`building_massing`), which the physics probe and
  the digests read.

## Rooms and verification

`BuildingPlan::fixtures` in `worldgen-core/src/interiors.rs` lays out each
room in metres in the plan frame. Add a fixture with a base centre, size and
quarter turn. Asset Tooling compiles `collisionProxies` from Outpost and
measures the selected interior models. `Fixture::transform` applies the same
pivot, pose, fit and placement to both the baked proxy and drawn model. Keep the
entrance, central aisle and farmhouse passage free. The first two building
levels draw the floor and furnishings. The renderer loads one model per
asset and shares the meshes across all buildings.

Run `bash apps/web-three/scripts/fetch-outpost-kit.sh` again after updating
an older checkout. For a local kit that is already fetched, run
`bun apps/web-three/scripts/interior-kit.ts install apps/web-three/public/kits/outpost`.
This verifies the checked-in producer output and adds it to the same kit
manifest consumed by the native and browser lanes.

From `apps/web-three`, run `bun run build:wasm && bun scripts/walk-interiors.ts`.
It drives the page's own player with Rapier over the generated terrain and
into every house of an 11 × 11 chunk sample on `green hills`, or on the seeds
it is given: in and out at a stroll, a run and a sprint, along both jambs,
through the farmhouse's inner door, and against a wall and a table.
`bun scripts/check-solids.ts house farmhouse smithy` pushes, drops and starts
it all over each plan ([the push check](terrain-collision.md#the-push-check)). With the built app running, use
`heavy --gpu uv run --with playwright scripts/walk-smoke.py --house` for
a keyboard walk through the east entrance on WebGPU and WebGL 2. For a visual check,
build the native viewer and use `--view 90,0.1,161,-7,2.8` outside and
`--view 80.91,3.54,164,-14,2.1` inside the same house.

## Drawing

`worldgen-outpost` composes every building for every renderer. It reads the
descriptor's compositions and places each module on a building: plan
transform × composition item, with the roof modules swapped to the
building's variant, its socles reaching down a slope among them.
`worldgen-scene`'s building layer uploads the
kit's modules once (one mesh and one material per module primitive) and gives
each building its instances. The native viewer and the
browser's WebGPU lane share that layer, as they share the meadow's. The kit
comes from `apps/web-three/public/kits/outpost`, which
`apps/web-three/scripts/fetch-outpost-kit.sh` fills. The Pages build fetches
it too.

- **Every lane** (`worldgen-scene`'s `BuildingLayer::load`, #193).
  render-engine's kit reader reads every module and roof variant the
  compositions place, with node transforms baked in, and the kit's materials
  as the kit states them (KTX2 base colour, normal and metallic-roughness
  maps): natively from the fetched directory, in the browser in the wasm over
  the files the page fetched as it asked (`kitNeeds`). A chunk's buildings
  cross packed with it (`worldgen_outpost::pack`). A shown chunk retains its
  buildings' instances. In the last 8% before each switch, modules and room contents
  dissolve into the next level allowed by the active tier, using render-engine's
  complementary instance fades. On WebGL 2
  the same composition runs on a mirrored `World` in the page's composition
  worker and three-lighting draws it ([browser](browser-render-engine.md)).
- **Order; no fallback.** The kit loads after the first chunks; until then no
  building is drawn. Where it cannot be read, the viewer stops and the page
  shows an error naming `fetch-outpost-kit.sh` (#194): the plain plaster massing
  and the stone foundation for kits without socles are gone. When the kit arrives, both browser lanes redraw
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
  `foundation-*-<cm>` modules reach down a slope: the lowest height
  (0.5–4 m) that reaches through the foundation and 0.2 m into the ground.
  Uphill they run into the ground. The plain stone box drawn for a kit without
  socles is gone (#194).
- **Steps.** The kit's `steps-1` to `steps-4` at the door, one tread per
  0.25 m of door drop, on `lod0` and `lod1`.
- **Slate roofs at every level (#161).** A slate building's roof modules take
  the kit's `slate.lod1`–`slate.lod3` at the coarser levels (asset-tooling
  #1009). Where a kit has no slate level, the shingle level stands in, drawn
  in the slate material (`Part::slate`). `--building-shots` adds the slate
  building nearest the steepest one, seen from 150 and 250 m (`slate-150`,
  `slate-250`). Buildings are drawn only in the streamed ring, so a house
  300 m away is not drawn from most directions. Native stills, before (left)
  and after (right), seed `green hills`:

  ![Slate house at 150 m](acceptance/slate-roofs/slate-150.jpg)
  ![Slate house at 250 m](acceptance/slate-roofs/slate-250.jpg)

## Kit gaps (asset-tooling)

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
