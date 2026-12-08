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

**Native** (`apps/wgpu-viewer`, `outpost_kit.rs`):

- The viewer loads the kit from
  `apps/web-three/public/kits/outpost`, which
  `apps/web-three/scripts/fetch-outpost-kit.sh` fills. It reads:
  - the descriptor's compositions;
  - every module and roof variant they place, with node transforms baked in;
  - the kit's materials, with base colour, normal and metallic-roughness maps
    (KTX2, transcoded by `basisu`, shared across modules by resource).
- Each module primitive is one mesh and one material, uploaded once. A
  building is one instance per module primitive: plan transform ×
  composition item, with the roof modules swapped to the building's variant.
- The foundation is a per-building box of the kit's stone, in world-space UVs.
- The instances follow the chunk's lifecycle like the trees.
- Without the kit, the viewer warns and draws the collision massing in plain
  plaster instead.

**Browser:** both lanes draw the collision massing in plaster until they
load the kit, the follow-up PR of #126. `buildings` already crosses to the
page.

## Kit gaps (asset-tooling)

- **LOD chains.** The kit has one level of detail: about 10.5k triangles a
  house and 9.5k a smithy, at every distance. Coarser levels, down to a
  massing impostor, would serve far chunks and the low and medium tiers.
- **Foundations and steps for slopes.** The kit's plinth is 0.5 m, and
  `green hills` needs up to 3.6 m. The foundation here is a plain box of the
  kit's stone. Plinth-extension or socle modules on the kit's grid, and door
  steps, would make hillside buildings read as built.
- **Wear.** The kit's wear masks are not used natively (mmorpg's native
  client does not use them either).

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
