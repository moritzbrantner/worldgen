# Constraint-preserving erosion and drainage

`worldgen-core` can refine an amplified terrain (`docs/amplification.md`, #88)
with an offline erosion bake that keeps imported drainage and authored
geography (#91, campaign moenarch-games/mmorpg#1392). The result is a
reviewable candidate. It never writes over accepted content, nothing erodes at
runtime, and nothing adopts a candidate automatically. The seed-only demo
profile is unchanged.

## Pipeline

`ErosionWorkbench::new(&terrain, &grid, settings)` takes the amplified terrain
and its whole-window grid. Erosion and drainage are nonlocal, so a partial
window is refused. The window is the bounded catchment: water leaving it
through the boundary ring is gone.

| Stage | Scope | What it does |
| --- | --- | --- |
| Shared context | whole window, once | permission, water mask, boundary ring, geology fields, erosion seed |
| Catchment stage | whole window (nonlocal) | stream-power incision and deposition, coarse lattice first, then the target lattice; persists heights, drainage area and talus (`CatchmentStage`) |
| Local stage | tile + halo | thermal relaxation (`ErosionWorkbench::relax`) |
| Finish | whole window (nonlocal) | caps, permission, millimetre quantization, drainage correction, checks; fails closed |

`bake(surface)` runs all of them. `surface` is `Amplified` (the candidate) or
`Unamplified` (the authored bilinear ground, the baseline).

### Drainage

Routing uses priority-flood with an epsilon across flats (Barnes et al. 2014).
Outlets are the boundary ring and authored water:

- river corridors within `halfWidth` of the profile;
- lake ellipses.

Drainage area uses multiple flow directions, weighted by the squared gradient
(after Freeman 1991). Planar slopes therefore spread flow instead of drawing
grid-aligned lines. Incision follows the steepest receiver, and the persisted
flow direction is D8.

This is reference drainage over the imported surface. It is not a second
hydrology authority: the MMORPG's rivers, lakes and water levels stay as
authored and only act as outlets.

### Catchment stage

The catchment stage is stream-power incision `E = k · √A · S` (n = 1, m = ½).
It is solved implicitly downstream first (after Braun & Willett 2013), so a
sample never drops below its receiver.

Sediment is routed upstream first along the same flow shares. Sediment is
deposited at `deposition · Qs / A` (after Yuan et al. 2019). Deposition is
always at least 1 mm below the sample's lowest donor, so it never builds a dam
or an uphill link.

Drainage is rerouted every iteration. The pass runs twice:

1. `coarse_iterations` on the source lattice (`coarse_stride`, by default the
   amplification's subdivision). Its change is upsampled bilinearly. This
   carves catchment-scale valleys.
2. `fine_iterations` on the target lattice.

Rock hardness depends on:

- the area's `ErosionProfile` (`hardness`, `erodibility`, `talus`, overridable
  per area, box-blurred so areas meet without a step);
- seeded strata noise (`strata`, `strataWavelength`, seed
  `derive_seed(base, "layer", "erosion")`);
- the input's slope (`slopeHardening`): steep ground is bedrock.

Erodibility is divided by hardness, and talus is multiplied by it. Biome labels
never enter.

### Local stage

Thermal relaxation moves `thermalRate / 8` of the excess slope beyond talus to
each lower neighbour. It never deposits on a persisted channel, where water
carries the debris away.

`hillslopeCreep` (0 by default, at most 0.5) adds hillslope creep to the same
iterations: a sample's change since the input moves that share of the way to
the mean change of its neighbours. Stream power alone cuts a channel one sample
wide; creep spreads the cut into valley sides, and relief the input already had
stays as sharp as it was. Persisted channels keep their height, so the long
profiles and the drainage stay as carved. It was added for the Delving Heights
review candidate (moenarch-games/mmorpg#1394), which bakes on the game's own
4 m lattice (`--subdivision 1`), where a one-sample slot is 4 m wide.

It is a radius-one Jacobi stencil over the persisted catchment stage. **Halo
requirement:** a tile grown by `thermalIterations` samples reproduces the
whole-window stage bit for bit. The workbench checks this on 256-sample tiles
in reverse order. The tests also show that a shorter halo differs.

On Delving Heights the stage is nearly inert: steep ground is either protected
or slope-hardened (about 300 samples differ without it). It does reshape the
synthetic steep slope.

### Finish

Each erodible sample's total change is:

1. clamped to `[-maxIncision, +maxDeposition]`;
2. multiplied by its permission;
3. rounded to whole millimetres.

Then a fill-only integer priority-flood correction raises erodible samples so
that none sits deeper below its spill level than in the input. Depressions (8-connected sink
samples) no deeper than `sinkFill` are filled completely, so they drain.
Deeper ones (authored hollows, protected pits) are kept as they are and listed
in `checks.keptDepressions`.

## Protection (owner decision Q2)

Erosion is its own layer. A sample's permission is 0 when any of these holds:

- its height constraint is preserved or overridden (height locks win);
- its erosion class is `exact`;
- it is authored water;
- it is on the window's boundary ring.

Otherwise the permission is `blendWeight` (0.35) for erosion-`blend` samples
and 1 for `free` ones.

The class comes from the nearest source sample. Permission is box-blurred over
`protectionRamp` samples, capped at the sample's own class, and ramped in with
a smoothstep away from protected samples. So blend and free ground meet
without source-sized steps.

A height-free, erosion-exact block keeps its amplified detail and is not
eroded. A height-exact, erosion-free sample is not eroded either.

## Invariants

`ErosionChecks::holds` must be true, or `finish` returns
`ErosionError::Invariants` with the full checks and produces nothing:

- `protectedChanged`, `boundaryChanged` and `waterChanged` are 0. The boundary
  ring is shared context, so neighbouring bakes join without a seam.
- `introducedSinks` is 0: no sample drains worse than in the input.
- `introducedUphillLinks` is 0: an output channel climbs only inside a
  depression that existed in the input.

The checks also report:

- road and river profile points whose interpolated ground changed;
- sinks and depressions, before and after;
- channel samples and channel overlap in both directions (within one sample);
- the share of flow directions that changed;
- change statistics and volumes;
- the samples the correction raised.

Source inconsistencies (`findings`) are carried through, never repaired.

## Determinism

The pipeline is integer millimetres in and out. In between it uses `f64` with
only:

- `+ − × /`, `sqrt`, `floor` and `round`;
- `total_cmp` heap orders with index tie-breaks;
- fixed neighbour orders.

No transcendental function is used. Equal inputs give an equal digest, which
the tests and the workbench check with a repeat bake. The fingerprint covers:

- the amplified terrain's fingerprint and grid digest;
- the surface;
- every setting;
- `EROSION_REVISION`.

## Candidate

| Part | Content |
| --- | --- |
| `ErodedTerrain::body_bytes` | heights `i32` LE mm, then class `u8`, flow direction `u8` (D8 index, 255 outlet), drainage area `u32` LE m², each row-major |
| class bits | 0–1 free / weighted / protected, 2 water, 3 boundary, 4 channel, 5 changed, 6 raised by the correction |
| `ErodedHeader` (JSON) | `worldgen.eroded-terrain` version 1, revision, surface, source fingerprints (fixture, amplified terrain and grid), fingerprint, settings, erosion seed, lattice, input digest, catchment digest, checks, findings, output digest |

`ErodedTerrain::tile(rect)` cuts export tiles from the bake. Tiles are never
re-eroded, so tiles overlapping by one sample share it exactly. The workbench
checks every shared edge.

## Workbench

```sh
cargo run --release -p worldgen-core --example erode_fixture -- \
    path/to/delving-heights/fixture.json --out DIR \
    [--settings erosion.json] [--seed N] [--erodibility K] [--deposition G] \
    [--coarse-iterations N] [--fine-iterations N] [--thermal-iterations N] \
    [--stride N] [--max-incision M] [--max-deposition M] [--no-sweep] [--no-images]
cargo run --release -p worldgen-core --example erode_fixture -- --synthetic --out DIR
WORLDGEN_GEOGRAPHY_FIXTURE=path/to/fixture.json cargo test --release -p worldgen-core --test erosion
```

`--settings` reads an `ErosionSettings` JSON (camelCase, partial allowed).

The workbench writes only into `--out`:

- `eroded.{json,bin}`, the candidate;
- `baseline-eroded.{json,bin}`, the eroded unamplified ground;
- `report.json`;
- matched full-window maps at one pixel per sample.

The maps are:

- hillshades of the unamplified, amplified, eroded and eroded-baseline
  surfaces;
- height deltas: eroded vs amplified, eroded vs unamplified, baseline vs
  unamplified;
- slope;
- flow (log drainage area) before and after;
- sediment flux;
- the changed-area mask (changed, corrected, protected);
- protection;
- an overlay of area borders, channels, water and the delta.

Game-scale crops are 120 m at four pixels per metre, with four panels:
unamplified | amplified | eroded | delta. They cover:

- the most incised point;
- the most deposited point;
- each river's middle and lower end;
- an area border.

The report covers:

- resolutions;
- timings per stage and peak heap;
- bytes;
- every hash;
- both bakes' checks;
- surface comparisons for moenarch-games/mmorpg#1394;
- the local-stage halo and export-tile checks;
- a sensitivity sweep:
  - erodibility ×½ and ×2;
  - no or double deposition;
  - no or double thermal;
  - single scale;
  - soft rock;
  - another seed;
- refused inputs: a partial window, an unstable thermal rate, zero hardness.

## Delving Heights, 2026-12-01

The fixture comes from moenarch-games/mmorpg#1411: 425 × 356 samples at 4 m.
Amplified to 1 m with default settings (1697 × 1421 samples), then baked with
default erosion settings on the development machine. Timings are a
diagnostic, not a budget.

- Hard invariants:
  - all hold: 0 of 52,096 protected samples, 0 of 6,232 boundary samples and
    0 of 4,904 water samples changed;
  - 0 of 515 road and river profile points changed;
  - 0 introduced sinks;
  - 0 introduced uphill links.
- The repeat bake is identical, and so are 42 local-stage tiles and 8,556
  shared export-tile edge samples.
- Change against the amplified terrain:
  - RMS 60 mm, at most 0.79 m incised and 0.20 m deposited;
  - 93,300 m³ eroded, along channels that follow the drainage.
  - Without the coarse pass (single scale) the change is only RMS 7 mm.
  - Sensitivity is monotone: erodibility ×½ / ×1 / ×2 gives RMS 30 / 60 /
    120 mm, with channel overlap 0.91 / 0.77 / 0.61.
- Drainage:
  - sink samples fall from 56,499 to 50,378;
  - 1,364 of 1,377 input depressions drain;
  - 13 depressions are kept. They are authored closed hollows, the largest
    24,805 samples and 5.6 m deep at (169000, −97000) cm, plus protected pits
    along Delving Run's lower reach;
  - 77 % of the input channel samples have an output channel within one
    sample;
  - 1.6 % of flow directions change.
- Cost per bake:
  - catchment stage 5.5 s, local stage 0.5 s, finish 1.7 s;
  - peak heap 652 MB;
  - body 24.1 MB.
- Source finding, reported and preserved: Delving Run's last 27 profile
  samples near the Fenwater have their authored bed up to 6.9 m above the
  river's water level (`riverBedAboveSurface`). Those samples are protected
  water and are not edited.

The unamplified baseline bake has the same invariants. It changes the ground
by RMS 60 mm, with sinks falling from 53,280 to 50,400.

## Not in this slice

- An interactive control panel in the web viewer. The bake is offline and
  whole-window; the workbench is the CLI and its diagnostics folder. Where an
  interactive before/after belongs (the web-three viewer, World Studio or
  asset-tooling #881's terrain workbench) is asked on #91.
- GPU acceleration. The CPU bake takes seconds offline, so no benchmark
  justifies it.
- Runtime erosion and automatic adoption.

### Run refinement as separate offline operations

`terrain_stage` runs one whole-window operation per process. Its input ports are existing geography, settings and authored-constraint files. Its output ports are the same `amplified.json/bin` and `eroded.json/bin` candidates used by the workbenches. A host can pass directory references between operations. The eroded body contains height, protection, flow direction and accumulation bands at the header's lattice. Each invocation reserves a new candidate directory and writes its JSON header last.

```sh
cargo build --release -p worldgen-core --example terrain_stage --example access_route
target/release/examples/terrain_stage amplify fixture.json amplify-settings.json - candidate-amp
target/release/examples/terrain_stage erode fixture.json amplify-settings.json - candidate-amp erosion-settings.json candidate-erosion
```

A dash requests the existing defaults. An amplification settings file contains the complete `AmplifySettings` object, as exported in an amplified header's `settings`. For example, take that object and set `subdivision` to 1 to run at the source resolution. The constraints argument takes `AuthoredConstraints`. Erosion settings use the existing workbench format.

The input must declare the Greyhaven centimetre frame and vertical datum. Erosion rebuilds the source context for authored ground, protection and hydrology. It reads the stored amplification samples and verifies their complete header against the requested fixture, settings, overrides, algorithm revision, seeds, grid and body digest. An upstream change requires a new amplification artifact. Changing only erosion settings allows the host to reuse that artifact. Whole-window routing and the thermal halo requirements above still apply.

On the 425 × 356 Delving Heights fixture at 4 m spacing (content revision `bfdb690bdb851790`), two independent operation runs produced identical bodies. The split and sequential workbenches produced identical erosion headers and bodies. All 4,924 protected samples retained their height, with zero introduced sinks or uphill links. On one local release build amplification took 0.14–0.15 s at approximately 47 MiB peak RSS, and erosion took 2.46–2.49 s at approximately 52 MiB. The bodies occupied 756,500 and 1,513,000 bytes. Halving fine iterations from 40 to 20 changed the erosion body while reading the same amplification. This comparison uses erosion revision 2. The historical revision 1 candidate used a different derived seed and has a different digest.

The [offline scatter operation](scatter.md#run-scatter-from-a-saved-erosion-candidate) uses the same eroded candidate to place vegetation and generate grass coverage.

### Propose an access corridor on the eroded surface

`access_route` reads that candidate without rebaking it. The request names its terrain digest, two dry lattice samples (`[column,row]`), excluded samples, a maximum grade in parts per thousand, permitted consecutive water samples, a bridge surcharge per water sample in mm and a cost multiplier per mm of absolute rise. The output supplies ordered dry cells and the bank pairs of proposed bridges. Convert cells to world centimetres using the header's origin and spacing. For the Delving Heights run above:

```json
{"terrainDigest":"b762d0350805f100","start":[117,218],"end":[128,218],"excluded":[],"maxGradePermille":250,"maxWaterCells":6,"bridgePenaltyMm":5000,"risePenalty":3}
```

Run `target/release/examples/access_route candidate-erosion request.json`. In this example the route cost is 69,330 mm-equivalent, with a bank pair at `[121,218]` and `[124,218]`. This is a feasibility and cost result for a four-neighbor centreline. A straight bridge can span water between dry banks if its deck grade is admissible. Every excluded sample blocks ground or bridge traversal. Grade on dry ground uses the final millimetre heights. Manhattan distance is an admissible A* lower bound because each edge costs at least its horizontal length. The implementation uses the existing graph-kernels search and an independent all-pairs edge construction plus Bellman–Ford on 512 tiny terrain requests.

The caller supplies land-use exclusions. Road width, curve radii, bridge freeboard, traffic, grading and approval of a settled site need their own evidence. The proposal does not change the terrain, place art, or establish game navigation.

### Allocate roadside building footprints

Run the corridor proposal first and pass its JSON and original request to the
offline parcel experiment on the same eroded candidate.

```sh
target/release/examples/access_route candidate-erosion site-route-request.json > site-route.json
target/release/examples/access_route parcels candidate-erosion site-route-request.json site-route.json buildings.json
```

The allocator opens the verified erosion body and replays the route's ordered
edges, including bridge banks, against the request and final surface. It checks
the digest, endpoints, exclusions, grades and total cost. Route feasibility is
sufficient for parcel allocation.

For Delving Heights, use this route request and building demand:

```json
{"terrainDigest":"b762d0350805f100","start":[117,219],"end":[131,219],"excluded":[],"maxGradePermille":250,"maxWaterCells":6,"bridgePenaltyMm":5000,"risePenalty":3}
```

```json
{"maxGradePermille":250,"searchNodes":100000,"buildings":[{"id":"mill","frontage":3,"depth":2},{"id":"workshop","frontage":2,"depth":2},{"id":"cottage","frontage":2,"depth":3}]}
```

Frontage and depth count samples. A plot is an inclusive lattice rectangle,
with its entrance at the middle frontage sample (lower coordinate for even
widths), one cardinal step from a dry road sample on a ground segment.
Every sample in the rectangle is dry, outside the protected class, clear of
route cells and caller exclusions, and clear of the other plots. Every
four-neighbor edge within the rectangle and the entrance-to-road edge meet the
building demand's grade limit.

The objective is to place as many requested buildings as possible. The result
includes candidate counts in demand order, expanded search nodes and an upper
bound on placements. `optimal` means the placement count is proven for the
enumerated rectangles. `feasible` means the search budget stopped the search
before it proved optimality. Candidate enumeration runs before that budget
applies.

The 4 m terrain produced three placements in three expanded nodes, with a
bridge from `[121,219]` to `[123,219]` on the 83,941 mm-equivalent route. The
mill, workshop and cottage entrances were `[117,220]`, `[127,220]` and
`[129,220]`. This models sample-level footprints along a centreline. Building
geometry, setbacks, foundations and route width are outside the experiment.

### Reproduce the drainage reference

The Rust tests replay sixteen integer DEMs filled by RichDEM's D8 depression-fill implementation. Both models use all boundary samples as outlets. RichDEM supplies the unperturbed spill elevation. Worldgen adds at most one routing epsilon per traversed flat cell, so the comparison uses a one-sided tolerance bounded by the sample count times that epsilon. An exhaustive threshold-connectivity test checks all 81 three-level assignments of a four-cell basin interior. A planar rainfall case checks the separate multiple-flow-direction accumulation rule. These tests cover drainage semantics, not the physical calibration of erosion.

To regenerate the reference data, use a checkout of [RichDEM at bf2b575](https://github.com/r-barnes/richdem/tree/bf2b575d3e59c1d3ed9afcff98957ad94e6bd963), a C++17 compiler and Python:

```sh
c++ -O2 -std=c++17 -I/path/to/richdem/include scripts/oracles/fill-dem.cpp -o /tmp/fill-dem
python3 scripts/oracles/drainage-fixtures.py /tmp/fill-dem
cargo test -p worldgen-core spill_elevations_match_richdem_d8_fill
```

### Inspect a settlement offline

Generate a standalone HTML map from the saved terrain, route, parcels and
[settlement-aware scatter](scatter.md#run-scatter-from-a-saved-erosion-candidate).
Pass the same fixture, amplification settings and constraints used for the bake.

```sh
cargo build --release -p worldgen-core --example terrain_stage
target/release/examples/terrain_stage inspect fixture.json amplify-settings.json - \
  candidate-erosion site-guide.json site-route.json site-parcels.json candidate-scatter settlement.html
```

Open `settlement.html` directly in a browser. The map opens at the settlement.
Drag to pan, scroll to zoom, or use **Fit terrain** to see the erosion window.
Turn layers on and off, click a footprint or bridge, or choose one from the
inspection list. The terrain readout uses the nearest lattice sample, and the
grass layer shows the stored coverage weight. Parcel clearance is the nearest
scatter footprint edge in plan view. Bridge clearance is the minimum vertical
gap between the straight line joining the banks and the eroded terrain at
interior lattice samples. Water-surface elevation and structural freeboard
require separate measurements.

The command checks the erosion body against the site request, replays the
route and parcel outputs, and verifies the scatter body and its terrain,
lattice and combined guide identity. It checks vegetation against the same
occupied rectangles used during scatter. A parcel result with a bounded-search
`feasible` status displays its upper bound in **Artifact details**. The report
is written only after these checks pass. Choose a new output filename to keep
an earlier report.
