# Ecological scattering

`worldgen-core` scatters vegetation and rocks offline over an imported
geography's final terrain (#90, campaign moenarch-games/mmorpg#1392). The
result is a reviewable candidate with stable world-space identities. It never
writes over accepted content, nothing is adopted automatically, and the
seed-only demo profile's chunk scatter (`generate_chunk`) is unchanged.

## Run scatter from a saved erosion candidate

The `terrain_stage scatter` operation reads an amplified-surface erosion candidate and the geography fixture that supplied its terrain and authored ecology guides. Supply the expected upstream digest from the producing operation, the original amplification settings and constraints, scatter settings, an optional set of accepted placements and a fresh output directory. A dash selects defaults or an empty accepted set. For the 4 m Delving Heights example in [the erosion workbench](erosion.md#run-refinement-as-separate-offline-operations), run

```sh
cargo build --release --locked -p worldgen-core --example terrain_stage
target/release/examples/terrain_stage scatter fixture.json amplify-settings.json - candidate-erosion b762d0350805f100 - - candidate-scatter
```

The operation verifies the upstream raster digest, units, lattice, geography identity and amplification fingerprint. The saved drainage band contains rounded, potentially saturated square metres. Scatter restores the fractional areas by routing the final millimetre heights to the saved water and boundary outlets and applying the erosion model's multiple-flow-direction accumulation once. It checks the resulting directions and rounded areas against the saved bands. Amplification, incision, relaxation and drainage correction can all be reused through the saved candidate.

`scatter.json` contains the scatter workbench header and its canonical placements, including species, transforms, identities and collision references. `scatter.bin` contains one linear UNORM8 grass coverage byte per ground lattice sample in row-major order. Pass an array of accepted placement records in the accepted placements argument to retain authored choices during regeneration. The scatter workbench validates the resulting candidate before either output is published.

On Delving Heights, the in-memory and saved-surface paths agreed on every fractional area, all 8,470 placements (2,919 solids and 5,551 cosmetic instances), all 151,300 grass coverage bytes and the candidate header. The scatter digest was `3f8588f8e2ae0f26` for erosion digest `b762d0350805f100`. These checks concern reproducibility and placement constraints. Regional art and species suitability still need visual and ecological review.

Single local release runs of the complete scatter operation took 5.99 s and 50.5 MiB peak RSS for the 425 × 356 lattice at 4 m spacing, and 8.17 s and 166.0 MiB for 1,697 × 1,421 at 1 m spacing over the same region. The runs include JSON input and output, drainage recovery, scatter and validation. Both resolutions reproduced their files byte for byte on repeat. The finer terrain changes slope and moisture inputs and produced its own candidate.

To replay the comparison for another measured candidate, set `WORLDGEN_FIXTURE`, `WORLDGEN_AMPLIFY_SETTINGS`, `WORLDGEN_EROSION_SETTINGS`, `WORLDGEN_ERODED_DIR`, `WORLDGEN_ERODED_DIGEST` and `WORLDGEN_SCATTER_OUT` (a new directory), then run

```sh
cargo test --release --locked -p worldgen-core --example terrain_stage replay_persisted_scatter -- --ignored
```

### Clear a proposed settlement

To run scatter with a [roadside parcel proposal](erosion.md#allocate-roadside-building-footprints),
bundle the original route request, building demand and the parcel command's
JSON report. Pass the bundle after the accepted placements argument.

```sh
jq -n --slurpfile route site-route-request.json --slurpfile demand buildings.json \
  --slurpfile report site-parcels.json \
  '{routeRequest:$route[0], parcelRequest:$demand[0], parcelResult:$report[0]}' > site-guide.json
target/release/examples/terrain_stage scatter fixture.json amplify-settings.json - candidate-erosion b762d0350805f100 - - site-guide.json candidate-scatter-with-site
```

The operation verifies the erosion artifact, replays routing and parcel
allocation, and requires the report to equal the replay. It excludes the
sample squares occupied by the road centreline, bridge spans and building
footprints. Grass is zero at occupied samples, and generated placements whose
footprint intersects the occupied area are filtered. A conflict with an
authored edit's recorded position or an accepted placement's footprint aborts
publication. The geometry contributes to the guides digest and scatter
fingerprint. The terrain, fixture and artifact formats stay in place.

Cross-layer clearance and optional canopy shading can carry changes into
neighboring samples. Their existing local dependence determines the extent
of that effect. In a Delving Heights replay using `[117,220]` and
`[131,220]` as route endpoints, the three plots and the route occupied 31
samples. An independent rectangle/footprint scan found one overlapping
generated tree. It was removed, every other placement matched, and 26 grass
bytes changed to zero with every byte outside the site preserved. The
repeat on the second erosion export was byte-identical. Marking that tree
accepted refused the site, and a distant accepted record was retained.
The terrain digest stayed `b762d0350805f100`, and the scatter fingerprint
changed from `5d612292c172198c` to `2d906ab9a92a0a4a`.

## One authority per profile

| Profile | Scatter |
| --- | --- |
| Seed demo (`TerrainSurface`) | `generate_chunk`'s trees and shrubs (unchanged) and rocks (placed by geology since [the rocks](rocks.md)) |
| Imported (`AmplifiedTerrain`, `ErodedTerrain`) | `ScatterWorkbench`, this document |

The two never cover the same ground: no placement has two sources. The
contract follows asset-tooling's terrain-patch detail scatter (#134) and its
exclusion masks (`instances.filter.exclusion-mask@1`, #140): globally addressed
cells, hashed candidates, IDs from the generating cell, and exclusions that
only remove. Placement itself is rust-kernels' `point-process-kernels`
priority dart throwing, which packs more densely at the same spacing than one
candidate per cell; IDs gain the candidate index,
`<layer>:<cellX>:<cellZ>:<k>`. Masks use the same layout as asset-tooling's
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
- **Settings**: `ScatterSettings`, version 2 (version 1 had a per-layer `cell`;
  version 2 has `candidates` and `rounds`), camelCase JSON, partial allowed.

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
The context also samples each layer's summed density at every ground sample
(4 bytes per sample and layer): dart throwing evaluates a keep probability
for every candidate of its halo, and reads it bilinearly from that field.
The species of a kept candidate comes from the exact densities at its root.

### Sun, soil and canopy (#137)

Two more fields join the shared context when any band or grass species reads
them (otherwise nothing is computed and every output keeps its bits):

- **Sun**: direct-sun exposure relative to open flat ground, for the sun
  direction `sun` (a vector towards the sun with a positive y, default
  `[0.45, 0.75, −0.48]`; a vector rather than angles, so no trigonometry):
  the cosine between the surface normal and the sun over the flat ground's,
  0 where the ground faces away, and 0 where the terrain within `sunReach`
  metres (default 96) towards the sun rises above the sun's ray (a march in
  lattice steps, bilinear heights), blurred over one sample. Sun-facing slopes
  exceed 1.
- **Soil**: a depth and fertility proxy, 0 (bare rock) to 1 (deep):
  `0.5 + 6 m · curvature − 0.6 · min(slope, 1.5) + 0.35 · (moisture − 0.5)`,
  clamped, where the curvature is the heights' Laplacian with a stencil
  `soilScale` metres to each side (default 12; positive in hollows),
  box-blurred over three quarters of it: the landform, not single samples'
  roughness.

Species then also respond to `sun` and `soil` bands:

```text
… · sun(e) · soil(q)
```

The grass competes with the trees for light (`grass.canopy`): every final
placement of the named solid layers is a crown of `radius × scale` metres that
takes `shade` of the light at its centre, fading out over its outer `edge`
share; overlapping crowns multiply (`1 − Π (1 − shade · w)`). The coverage is
multiplied by the light left, and the grass's own `sun` band sees the sun
under the crowns. `grass.species` splits the coverage between grass species:
at every sample each takes its `weight` times its responses (elevation, slope,
moisture, water distance, the shaded sun and soil) over their sum
(`ScatterWorkbench::grass_species`), so a sun-loving meadow grass gives way
to a shade-tolerant woodland floor under the crowns and at forest edges. Both
are pointwise over the whole window's placements and fields, so every tile
sees the same bytes. The new settings are left out of the JSON and the
fingerprint while unset, so no existing digest changes.

### Scatter species through the grass (#173)

`grass.scatter` grows small plants and stones through the grass (flowers,
ferns, litter, pebbles) as coverage channels for render-engine's grass scatter
(render-engine#368, `GrassTile::scatter`). Each scatter species names a
`channel` (0 to 3) and grows by its `coverage` (0 to 1, default 1) times its
responses: `elevation`, `slope`, `moisture`, `waterDistance`, the shaded
`sun`, `soil` and `canopy` (the crowns' shade, 0 in the open to 1; 0
everywhere without `grass.canopy`). Naming a grass species in `grass`
multiplies it by that species' coverage, so meadow flowers grow only among
the meadow grass. Nothing grows where the grass is excluded (water,
settlements, exactly protected ground).

`ScatterWorkbench::scatter_species` yields each species' UNORM8 coverage per
ground sample; `scatter_channels` merges them into four bytes per sample, each
channel the largest of its species, so a channel's habitat may be the union of
several (stones on thin soil and along the water's edge). Which kit pieces
grow on which channel, and their shares of it, stays the consumer's
configuration (render-engine's `ScatterSpecies::channel` and `coverage`).
Pointwise like the grass, so tile-invariant; left out of the JSON and the
fingerprint while empty. render-engine's vegetation benchmark's channels as
settings:

```json
"scatter": [
  { "id": "flowers", "channel": 0, "grass": "meadow", "canopy": { "fall": [0.1, 0.6] } },
  { "id": "woodland-floor", "channel": 1, "canopy": { "rise": [0.1, 0.6] } },
  { "id": "thin-soil-stones", "channel": 2, "soil": { "fall": [0.12, 0.3] } },
  { "id": "bank-stones", "channel": 2, "coverage": 0.8, "waterDistance": { "fall": [1.0, 3.5] } }
]
```

## Generation

Each layer throws darts with rust-kernels' `priority_dart_throwing`
(`point-process-kernels`, Blelloch et al.'s bounded-rounds greedy maximal
independent set). Its radius `r` is the layer's smallest species spacing plus
2 cm: roots are floored to whole centimetres, which shortens a distance by
less than √2 cm. Cells of side `r / √2` are addressed from world (0, 0), so
the grid does not depend on the window, tile or chunk. Each cell holds
`candidates` hashed candidates `(cx, cz, k)` (default 4).

1. **Ecology.** The area owning a cell's centre throws its candidates with
   its own ecology stream. A candidate is kept with probability
   `min(1, Σ density · cell² / candidates)`, so the kept candidates have the
   ecological density, and its species is drawn from the density shares.
2. **Spacing.** Within an area, the kernel runs at most `rounds` rounds
   (default 8): an undecided candidate that beats every undecided candidate
   closer than `r` by hashed priority is accepted, and its neighbours are
   rejected. Candidates still undecided after the last round are dropped. A
   candidate's fate depends only on candidates within `2 · rounds · r`, and
   every call evaluates that halo, so any window is exactly its part of the
   global set. Then one Matérn II pass covers what the kernel does not: a
   candidate is dropped when another one of the layer (another area's, or a
   species with a wider spacing) is closer than the larger of their spacings
   and has the higher priority; ties break by address. That pass reads one
   spacing (`reach`) of context. Large rectangles are thrown in blocks of
   256 `r`, which keeps every call far below the kernel's candidate limit.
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

The area owning the cell centre picks the stream. The ecology stream is the
dart-throwing key: the kernel hashes each candidate's position, existence
and kernel priority from it. Every other per-candidate value (species,
spacing-pass priority, yaw, scale, asset, LOD, blend survival) is
`fmix64(cell_key2(stream, cx, cz, salt | k << 8))` from rust-kernels'
`hash-kernels`, one salt stream per value. A layer `seed` pin re-roots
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

| Layer | Kind | Spacing (radius `r`) | Species and assets | Guides |
| --- | --- | --- | --- | --- |
| `tree` | solid, trunk collision | 3.5–4.5 m (3.52 m) | conifer (higher, drier), broadleaf (lower, moister); `greyhaven.nature.tree.*` | forest ×14, rockfield ×0.4–0.6 |
| `boulder` | solid, rock collision | 6 m (6.02 m) | `limestone-rocks.kit.block-1..3` on moderate slopes | rockfield ×20 |
| `shrub` | cosmetic, 3 LODs | 1.5 m (1.52 m) | `greyhaven.nature.bush.1..3`, moist ground | forest ×6 |
| `debris` | cosmetic, 3 LODs | 1 m (1.02 m) | scree (limestone block 1, steep) and river stones (`river-stones.kit.bank-*`, near water) | rockfield ×8 |
| grass | coverage mask | ground lattice | slope, moisture and water bands, patch noise | forest ×0.4, rockfield ×0.5 |

Validation fails closed in these cases:

- a solid species without `collision`, or a cosmetic species with one;
- solid spacing below two footprints, where colliders would overlap;
- a solid with more than one LOD;
- `clearOf` naming a layer that is not earlier;
- `candidates` or `rounds` outside 1–64, or a spacing below 0.1 m;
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

## Dart throwing, 2026-12-07

Revision 3 replaced one candidate per cell and Matérn II spacing with
rust-kernels' dart throwing (worldgen#130). It was measured on the Delving
Heights fixture adopted by moenarch-games/mmorpg#1394 (fingerprint
`979dc7c8…`): the same 1697 × 1421 m window of default eroded ground,
against the current `nature.json`. Both builds ran once, with default
settings, on a loaded development machine. The timings are a diagnostic,
not a budget.

- **Invariants.** All checks hold. The repeat build is identical. 648 tiles
  of 64 m and 1,880 tiles of 37 m, each in a shuffled order, reproduce the
  whole window with 0 duplicates. Every LOD is the filtered full set and
  contains the coarser one. Every layer's seed pin stays isolated, and
  accepting 1,240 solids keeps them unchanged through a reroll. The three
  refusals still refuse.
- **Counts.** Matérn II, then dart throwing: trees 2,430 and 2,430, boulders
  35 and 50, shrubs 2,943 and 2,850, debris 661 and 638. The default
  densities are far below the hard-core limit, so ecology sets the count,
  not packing. Minimum spacings hold: trees 3.53 m, shrubs 1.53 m, debris
  1.15 m and boulders 7.4 m.
- **Packing.** On the synthetic valley, with shrub density saturated (10/m²),
  the same exclusions and checks, Matérn II places 0.121 shrubs/m² and dart
  throwing places 0.190/m² (×1.56) at the same 1.5 m spacing. rust-kernels
  measured 0.359 and 0.585 points per r² without exclusions.
- **Cost.** The whole window takes 5.7 s instead of 2.5 s, and a 64 m tile
  31 ms instead of 3 ms (p95 75 ms). Each call evaluates the kernel's halo
  of 2 · rounds · r, which for trees is 56 m per side. The context takes
  1.3 s. It measured 123 MB of heap instead of 67 MB, because the density
  fields grew by doubling. They now take their exact 38 MB (about 105 MB in
  all; not re-measured).
  Generation peaked at 146 MB, context included. The exports are unchanged
  in size
  (0.36 MB solids, 0.49 MB cosmetic).

![Forest crop: current, Matérn II and dart throwing](images/scatter-dart-forest.jpg)

## Not in this slice

- Rendering at the game camera, and browser or native runtime memory in a
  real client. The workbench measures heap, bytes and instance sizes, and
  draws top-down crops at game scale with sizes from scale. A rendered view
  waits for the consumer (mmorpg#1394/#1395) or a viewer panel.
- Collision for generated solids. It belongs to the MMORPG's collision
  authority on adoption.
- Live Greyhaven changes and automatic adoption.
- Canopy shade for later solid or cosmetic layers (an understory preferring
  partial shade): today only the grass sees the crowns; a layer's `sun` band
  reads the open terrain's exposure.

## Synthetic fixtures as API

`worldgen_core::synthetic` (feature `synthetic`) builds the synthetic valley,
flat, steep and locked fixtures the tests and demos use, so consumers can run
the real chain on them; render-engine's vegetation benchmark does:

```rust
use worldgen_core::{synthetic::{self, Synthetic}, *};
let fixture = synthetic::fixture(Synthetic::Valley);
let geography = synthetic::import(fixture.clone());
let guides = ScatterGuides::from_fixture(serde_json::from_value(fixture)?)?;
let terrain = AmplifiedTerrain::new(geography, AmplifySettings::default(), AuthoredConstraints::default())?;
let grid = terrain.generate(terrain.full_rect());
let eroded = ErosionWorkbench::new(&terrain, &grid, ErosionSettings::default())?.bake(InputSurface::Amplified)?;
let scatter = ScatterWorkbench::new(&terrain, ScatterGround::from_eroded(&eroded), guides, settings, vec![])?;
let (placements, grass) = (scatter.generate(scatter.window_rect(), u8::MAX), scatter.grass_species());
let scatter_cover = scatter.scatter_channels(); // render-engine's GrassTile::scatter (#173)
```
