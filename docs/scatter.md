# Ecological scattering

`worldgen-core` scatters vegetation and rocks offline over an imported
geography's final terrain (#90, campaign moenarch-games/mmorpg#1392). The
result is a reviewable candidate with stable world-space identities. It never
writes over accepted content, nothing is adopted automatically, and the
seed-only demo profile's chunk scatter (`generate_chunk`) is unchanged.

## One authority per profile

| Profile | Scatter |
| --- | --- |
| Seed demo (`TerrainSurface`) | `generate_chunk`'s trees, shrubs and rocks, unchanged |
| Imported (`AmplifiedTerrain`, `ErodedTerrain`) | `ScatterWorkbench`, this document |

The two never cover the same ground: no placement has two sources. The
contract follows asset-tooling's terrain-patch detail scatter (#134) and its
exclusion masks (`instances.filter.exclusion-mask@1`, #140). It uses the same
cell rule, the same raw-candidate spacing and the same `<layer>:<cellX>:<cellZ>`
IDs, and exclusions only remove. Masks use the same layout as asset-tooling's
masks: linear UNORM8, columns along +X, rows along +Z. Those contracts are
TypeScript asset recipes, so this is a Rust implementation of the contract,
not a second recipe engine. Grass stays a coverage mask that the renderer
expands, which keeps it compatible with Grass Lab (#78).

## Inputs

- **Ground**: `ScatterGround::from_eroded(&ErodedTerrain)`. It holds the
  `worldgen.eroded-terrain` v1 candidate's heights, its authored water and
  its drainage area. Without an erosion candidate,
  `ScatterGround::from_amplified` uses the amplified grid and the erosion
  workbench's water mask. That ground has no drainage moisture.
- **Guides**: `ScatterGuides::from_fixture` reads these parts of the same
  geography fixture:
  - `protection.scatter` and `protection.cosmetic`. Both are required;
    without them the exclusions are undecided and the import fails closed.
  - `rules` and `layers.rules`. Each sample's class must equal the strictest
    of its rules' classes, or the import fails closed.
  - hand placements (`edits`), gameplay `sites`, bridges and fords;
  - road and river profiles.

  The fixture is never edited.
- **Area seeds**: the amplified terrain's area seeds, as in
  `docs/amplification.md`.
- **Accepted placements**: placements accepted in an earlier review.
- **Settings**: `ScatterSettings`, version 1, camelCase JSON, partial allowed.

## Fields

The workbench computes these once over the whole window as shared context,
so no tile recomputes them:

- **Slope**: central differences of the final heights.
- **Water distance**: a chamfer (1, √2) transform from authored water, in
  metres.
- **Moisture**: the drainage area's fourth root, saturating at
  `moistureArea` (20,000 m²), combined with water proximity
  `1 / (1 + (d / moistureReach)²)`, then box-blurred over `moistureBlur`
  samples.
- **Blend weights and density-guide multipliers** per source sample.

A species' density is continuous:

```text
density · elevation(h) · slope(s) · moisture(m) · waterDistance(d) · Π guide factors
```

Each response is a smooth band (`rise`, `fall`). Biome labels never enter it.

## Generation

Each layer has its own square cell of side `cell`, addressed from world
(0, 0). The grid does not depend on the window, tile or chunk.

1. **Ecology.** The root is jittered inside the cell. The cell is occupied
   with probability `min(1, Σ density · cell²)`, and the species is drawn
   from the density shares. These are all hashes of the layer's ecology
   stream and the cell.
2. **Spacing.** A raw candidate is dropped when another raw candidate of its
   layer is closer than the larger of their spacings and has a higher
   priority. Ties break by cell. This reads only raw candidates within one
   spacing (`reach`). So a tile with `reach` of neighbouring context decides
   exactly as the whole window does: this is the explicit neighbour context.
3. **Guides.** These filters only ever remove a placement:
   - exact protection of an obeyed layer under the root, or, for a solid,
     anywhere under its footprint disc;
   - authored water;
   - blend survival (below);
   - road (centre line + `roadClearance`) and river
     (`halfWidth + riverClearance`) corridors, plus the footprint;
   - `pointClearance` round hand placements, sites and crossings;
   - accepted placements: the same ID, or within spacing or clearance;
   - `clearOf` earlier layers: the footprints plus `clearance`. That reads
     the earlier layer's final placements over the tile grown by the
     clearance.

A placement belongs to the tile that holds its root (half-open). Tiles
therefore partition the window with no gap and no duplicate. Yaw (65,536 per
turn), scale, asset variant and LOD come from the layer's scatter stream.
Cosmetic layers carry a nested LOD level: LOD *n* is every placement with
`lod ≤ n`, so coarser LODs are subsets with identical records. Solids have no
LOD.

Decisions use integers and `f64` `+ − × /`, `sqrt` and `floor`. No
transcendental function is used.

## Protection (owner decision Q2)

Scatter is its own layer, with the fixture's per-layer classes:

- **Exact** excludes generation. Solids are also excluded when their
  footprint touches an exact sample's square.
- **Blend**, the owner-approved default outside the exact set, is resolved
  per rule:
  - A rule that a species or the grass names as a density guide (`forest`,
    `rockfield`) multiplies density. Inside the authored influence, density is
    weighted towards the design: denser trees in forests, rocks in
    rockfields.
  - Any other blend rule (road banks, pad aprons, the heart's band, the
    region's trunks and boulders) gives a survival probability of
    `blendWeight` (0.35). This is the same constant as height and erosion,
    and it is drawn from the scatter stream after spacing.
- **Free** generates.

Layers obey `scatter`. Debris and grass also obey `cosmetic`, so terrain
patches stay clear.

Accepted placements win over generated candidates. An accepted placement on
exact protection or water, with a duplicate ID or an unknown layer, is a
hard-constraint conflict: `ScatterError::Conflicts` lists them all and nothing
is generated.

## Seeds

The streams follow `docs/seeds.md`. For area `a` with seed `S(a)`:

- ecology = `derive_seed(derive_seed(S(a), "layer", "ecology"), "scatter-layer", id)`
- scatter = `derive_seed(derive_seed(S(a), "layer", "scatter"), "scatter-layer", id)`

The area owning the cell centre picks the stream. Each per-cell value (position,
occupancy, species, priority, yaw, scale, asset, LOD, blend survival) is
`fmix64(cell_key2(stream, cx, cz, salt))` from rust-kernels' `hash-kernels`,
one salt stream per value. A layer `seed` pin re-roots
only that layer, as `derive_seed(pin, "area", a)` then the same layer split.
`ScatterSettings::seed` re-roots every area. The grass patch noise has its
own stream.

A seed change reaches its layer and the layers that declare it in `clearOf`,
and nothing else. With the default layers:

| Change | Reaches |
| --- | --- |
| tree | boulder, shrub, debris |
| boulder | shrub, debris |
| shrub | shrub |
| debris | debris |
| grass | grass |

The workbench and the tests check this per layer.

## Default layers

These defaults are engineering choices for owner review, not owner
decisions. They use Greyhaven's nature and kit assets:

| Layer | Kind | Cell / spacing | Species and assets | Guides |
| --- | --- | --- | --- | --- |
| `tree` | solid, trunk collision | 3 m / 3.5–4.5 m | conifer (higher, drier), broadleaf (lower, moister); `greyhaven.nature.tree.*` | forest ×14, rockfield ×0.4–0.6 |
| `boulder` | solid, rock collision | 6 m / 6 m | `limestone-rocks.kit.block-1..3` on moderate slopes | rockfield ×20 |
| `shrub` | cosmetic, 3 LODs | 2 m / 1.5 m | `greyhaven.nature.bush.1..3`, moist ground | forest ×6 |
| `debris` | cosmetic, 3 LODs | 1.5 m / 1 m | scree (limestone block 1, steep) and river stones (`river-stones.kit.bank-*`, near water) | rockfield ×8 |
| grass | coverage mask | ground lattice | slope, moisture and water bands, patch noise | forest ×0.4, rockfield ×0.5 |

Validation fails closed in these cases:

- a solid species without `collision`, or a cosmetic species with one;
- solid spacing below two footprints, where colliders would overlap;
- a solid with more than one LOD;
- `clearOf` naming a layer that is not earlier;
- unordered bands, or IDs that are invalid or repeated.

## Output and the MMORPG consumer

The `ScatterCandidate` holds:

- the `Placement`s;
- the `GrassCoverage`;
- `ScatterChecks`.

`ScatterHeader` (`worldgen.scatter-candidate` v1) carries:

- the source fingerprints: fixture, guides, amplified terrain and ground;
- the settings and every area/layer seed;
- the counts, the checks and the output digest.

A placement holds:

- its ID, layer, species, asset and kind;
- its origin: generated or accepted;
- `position` `[x, y, z]` in centimetres (y is the final surface at the root);
- `yaw` (65,536 per turn) and `scale` (thousandths per axis);
- `footprint` in centimetres, `collision` and `lod`.

The workbench writes MMORPG-shaped exports for the offline dressing and
collision consumer (moenarch-games/mmorpg#1395):

- `solids.dressing.json` and `cosmetic.dressing.json`: the dressing format v1
  of `content/greyhaven/dressing/*.json` (`id`, `asset`, `position`, `yaw`,
  `scale`, `cull`).
- `solids-collision.json`: every solid with the collision it needs (`trunk`
  or `rock`) and its footprint. The generator allocates no collider IDs and
  builds no collision. Adoption must give each solid collision through the
  MMORPG's art/collision authority (`content/greyhaven/authoring/collision.py`)
  before it can ship. `checks.solidsWithoutCollision` is always 0, so no
  collider can go missing silently.
- `grass.json`: the coverage mask in the fixture's `masks.json` layout.

## Checks

`ScatterWorkbench::check` counts every invariant by brute force over a
spatial hash, independently of the generator. `ScatterChecks::holds` requires
0 for each of these:

- duplicate IDs;
- spacing violations;
- clearance violations;
- protected intrusions;
- corridor intrusions;
- point intrusions;
- accepted placements changed;
- solids without collision;
- roots outside the window.

The tests (`tests/scatter.rs`) cover the synthetic valley. Set
`WORLDGEN_GEOGRAPHY_FIXTURE` to run the real fixture too. They check:

- tiles of 10, 23 and 64 m in reverse order, and an odd sub-window, against
  the whole window;
- LOD subsets;
- per-layer and grass seed isolation;
- an accepted set kept through a reroll;
- guides that only remove, and clearances round the site, the hand placement,
  the river and the road;
- fail-closed refusals;
- equal fingerprints and digests for equal inputs.

## Workbench

```sh
cargo run --release -p worldgen-core --example scatter_fixture -- \
    path/to/delving-heights/fixture.json --out DIR \
    [--current path/to/mmorpg/content/greyhaven/dressing/nature.json] \
    [--settings scatter.json] [--surface eroded|amplified] [--tile 64] [--no-images]
cargo run --release -p worldgen-core --example scatter_fixture -- --synthetic --out DIR
WORLDGEN_GEOGRAPHY_FIXTURE=path/to/fixture.json cargo test --release -p worldgen-core --test scatter
```

The example amplifies and erodes the fixture with default settings, builds
the candidate twice, and then compares:

- two shuffled tilings (64 m and 37 m) with the whole window;
- every LOD with the full set;
- a seed pin on each layer;
- a regeneration that accepts every other solid and rerolls both solid
  layers;
- refused inputs.

It writes the following into `--out`, and nowhere else:

- `scatter.json` (the header), `placements.json` and the exports above;
- `report.json`;
- maps at one pixel per metre: moisture, water distance, slope, scatter
  protection with forest and rockfield guides, tree, boulder and shrub
  densities, grass coverage, candidate and current placements, and the
  difference in solid density per 16 m block;
- game-scale crops, 120 m at 4 px/m, in three panels: current | candidate |
  candidate over protection with the 64 m tile seams. They cover a road, a
  river, a forest, a rockfield, a hand placement and a tile corner.

The report compares the candidate with the current scatter for each layer:

- count and density per km²;
- placements on exact or blend protection, on water and near corridors;
- placements in forest and rockfield guides;
- placements per area;
- nearest-neighbour distances.

## Delving Heights, 2026-12-02

The fixture comes from moenarch-games/mmorpg#1411 (fingerprint `6fee6bbe…`).
The ground is the default eroded candidate at 1 m, 1697 × 1421 samples,
2.42 km². The current scatter is mmorpg `content/greyhaven/dressing/nature.json`
cut to the window. Measured with the default settings on the development
machine; timings are a diagnostic, not a budget.

- **Invariants.**
  - All checks hold: 0 duplicate IDs, 0 spacing or clearance violations, 0
    protected, corridor or point intrusions.
  - The repeat build is identical.
  - 648 tiles of 64 m and 1,880 tiles of 37 m, each in a shuffled order,
    reproduce the whole window exactly, with 0 duplicates.
  - Each of the 3 LODs is the filtered full set and contains the coarser one.
    Every solid is present at every LOD.
- **Seeds.** Each layer's seed pin changes only the layers its row in the
  table above allows. The grass seed changes no placement.
- **Accepted set.** Accepting 1,253 solids and rerolling both solid layers
  keeps all 1,253 unchanged, and the invariants still hold.
- **Refusals.** Missing scatter protection, a solid without collision and an
  accepted tree moved onto exact protection are all refused.
- **Counts.**

  | Layer | Candidate | Current |
  | --- | --- | --- |
  | Trees | 2,453 (1,017/km²; 1,717 in forest guides) | 2,471 (1,025/km²; 2,195 in forest guides) |
  | Boulders | 53 | 29 |
  | Shrubs | 2,873 | 4,198 |
  | Debris (new) | 642 | — |

  Grass covers 98 % of the samples, at a mean coverage of 0.46.
- **Spacing.** Candidate trees keep at least 3.5 m apart, against a 1.65 m
  minimum in the current scatter. Shrubs keep at least 1.5 m apart, against
  0.02 m: the current bushes overlap.
- **Protection.** The current scatter has 3 trees and 83 bushes on
  exact-protected scatter samples. The candidate has none.
- **Beyond the walls.** The candidate also scatters there: area 0, 363 trees,
  whose scatter class is `free`. The current scatter has almost nothing
  there.
- **Cost.**
  - Shared context 0.23 s; whole-window generation 1.15 s, including the
    checks.
  - A 64 m tile takes 1.8 ms on average and 2.5 ms at p95, with its
    neighbouring context.
  - Peak heap 110 MB above the ground (context 67 MB).
  - The exports are 0.36 MB of solids, 0.49 MB of cosmetic detail and 8.5 MB
    of grass JSON (a 2.4 MB mask).
  - Instance matrices take 64 B each, 386 kB in total.

## Not in this slice

- Rendering at the game camera, and browser or native runtime memory in a
  real client. The workbench measures heap, bytes and instance sizes, and
  draws top-down crops at game scale with sizes from scale. A rendered view
  waits for the consumer (mmorpg#1394/#1395) or a viewer panel.
- Collision for generated solids. It belongs to the MMORPG's collision
  authority on adoption.
- Live Greyhaven changes and automatic adoption.
