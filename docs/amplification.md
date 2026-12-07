# Imported terrain amplification

`worldgen-core` can refine a real, authored coarse terrain to a finer lattice
without changing its geographical identity (#88, campaign
moenarch-games/mmorpg#1392). The output is an offline, quantized, reviewable
artifact. Nothing here generates terrain at runtime, and the seed-only demo
profile (`TerrainSurface`, `docs/terrain-surface.md`) is unchanged.

## Source

`ImportedGeography` is the versioned source. The first importer reads the
MMORPG's geography fixture (`mmorpg.greyhaven.geography-fixture`, version 1;
moenarch-games/mmorpg `docs/GENERATION_FIXTURE.md`). It is a row-major block of
the zone's authored height grid. Each sample carries:

- its named area;
- its biome label;
- a protection class per generation layer (`free`, `blend` or `exact`).

The fixture also carries:

- road and river profiles, with river water levels;
- lakes;
- the shared edges between areas;
- the region seed.

The importer checks the format, the version, every layer's length and every
protection class. It hashes everything generation reads (`input_digest`) and
passes the producer's own SHA-256 `fingerprint` through. The fixture is never
edited: the MMORPG stays the authority over its content.

Units are the fixture's: centimetres on both axes and in height, `+x` east,
`+z` south. Between samples the authored ground is bilinear with truncating
integer division, exactly as the producer's terrain samples it
(`ImportedGeography::ground_at`). So a preserved point reproduces the game's
ground to the centimetre.

## Shared context

`AmplifiedTerrain::new` computes the context once, over the whole source
grid:

- the ground, with overrides applied;
- per-sample protection weights;
- area seeds;
- blurred area memberships;
- the geological parameter fields.

No region, tile or chunk reseeds or recomputes any of it. Hydrology, shared
area edges and upstream terrain are therefore common context, never randomized
per child region. Every refined sample is then a pure function of its address
and that context. This is the "equivalent whole-region method" the issue asks
for: a tile with a one-sample halo (for normals), an area's block and the whole
window give identical values at every shared address.

This is not erosion. Pointwise detail is safe to tile, but a global process
such as erosion or drainage must run over a whole region. That is the erosion
workbench (#91, `docs/erosion.md`), which reads this output and its
constraint metadata.

## Height

```text
final = ground + w · (clamp(cubic) − bilinear + amplitude · Σ_area share · (detail − bilinear(detail at the cell corners)))
```

- **ground**: the authored bilinear ground (overrides applied).
- **cubic − bilinear**: a Catmull-Rom refinement of the source grid. It is
  clamped to its cell's corner range, so steep authored edges do not ring.
  It is zero on source samples.
- **detail**: value noise (rust-kernels `noise_kernels::value2`, one
  `Lattice::octave` of the area's terrain key per octave) with octaves from
  twice the source step down to twice the target step (8, 4 and 2 m for
  4 m → 1 m), ridged on steep ground.
  Its own bilinear interpolation over the source cell is subtracted, so it
  adds only sub-cell detail and is zero on every source sample.
- **amplitude** and **ridge**: continuous geological parameter fields. They
  come from the slope of the ground and from per-area `TerrainProfile`s
  (`roughness`, `slopeGain`, `ridge`), blended by area membership. Biome
  labels never enter them (owner decision Q3): relabelling biomes leaves the
  output bit-identical.

Every source sample keeps its height exactly: coarse elevations are retained.

## Protection and overrides

The owner's decision Q2 sets per-layer `exact`, `blend` and `free` protection.
Authored overrides and locks win over generated candidates, and conflicting
hard constraints fail closed with a conflict report. In this build:

- **Exact** height protection, and every sample next to an exact one, has
  weight 0. Every point of a cell touching an exact sample is therefore the
  authored ground, unchanged. This covers roads, river channels, lakes, pads,
  structures and collision geometry in the Greyhaven policy.
- **Blend** samples carry `blendWeight` (0.35) of the detail.
- **Free** samples carry all of it. Detail ramps in with a smoothstep over
  `protectionRampCells` (2) source samples beyond exact protection.
- **Overrides** (`HeightOverride`, a height for one source sample with its
  source) replace the ground there and are kept like exact samples. Locks
  (exact protection) win over overrides. Between overrides, `precedence`
  orders the sources.
- **Fail closed.** `AmplifyError::Conflicts` carries a `ConflictReport` and
  nothing is built when:
  - an override changes an exact-locked sample (`overrideOnLock`);
  - two overrides claim one sample differently without an order
    (`overrideClash`);
  - a protected road or river profile disagrees with the ground preserved
    under it (`corridorMismatch`).
- **Source findings.** Inconsistencies of the source itself are reported, not
  repaired or refused, and carried in the artifact. For example, a river whose
  authored bed already lies above its own water surface
  (`riverBedAboveSurface`). Generation preserves both values, so it neither
  causes nor hides them.

Only the height layer is generated here. The erosion class of the nearest
source sample travels in the constraint metadata for #91. Scatter, material
and cosmetic protection stay with their own layers (#90).

## Areas and seeds

Every area ID on the grid has a seed:

- by default `derive_seed(base, "area", id)`, where the base is the fixture's
  region seed or `AmplifySettings::seed`;
- or an explicit pin from `areaSeeds`.

Its terrain-layer seed is `derive_seed(seed, "layer", "terrain")`, the same
derivation as `docs/seeds.md`. Memberships are box-blurred over
`regionBlendCells` (4) source samples, so neighbouring areas' detail and
profiles blend continuously. Pinning one area's seed changes nothing outside
its area plus that band. It never changes a source sample or a preserved
sample.

Documented tolerance for mixed seeds: heights are continuous by construction
(memberships, weights and parameters are bilinear between source samples).
Across area and biome borders, the largest detail step between neighbouring
target samples is at most the largest step inside areas
(`AmplifiedTerrain::continuity`, checked by the tests and the example).

## Artifact

| Part | Content |
| --- | --- |
| `AmplifiedGrid::body_bytes` | heights as little-endian `i32` millimetres, then one constraint byte per sample, both row-major |
| constraint bits 0–1 | 0 free, 1 weighted, 2 preserved (authored ground), 3 overridden |
| constraint bits 2–3 | erosion protection of the nearest source sample |
| `AmplifiedHeader` (JSON) | `worldgen.amplified-terrain` version 1, algorithm revision, source format, version, fingerprint and input digest, input `fingerprint` (source, settings, constraints, revision), settings, constraints, area seeds, lattice, water levels and river profiles carried unchanged, source findings, output `digest` |

Heights use only integer arithmetic and `f64` `+ − × /`, `floor`, `abs` and
`round`. No transcendental function enters the output, so it does not depend
on a math library. Equal inputs give an equal digest; the repeat build is
checked by the example.

## Surface contract

`FinalSurface` is the final-surface trait both profiles implement:

- `TerrainSurface` reports `SurfaceSource::SeedDemo`, with unchanged values.
- `AmplifiedTerrain` reports `SurfaceSource::Imported`. It resolves world
  positions in metres to the nearest centimetre address.

Normals, slope and mesh interpolation come from the same shared code for both.

## Running it on the real fixture

```sh
cargo run --release -p worldgen-core --example amplify_fixture -- \
    path/to/delving-heights/fixture.json --out artifacts/amplified [--subdivision 8]
WORLDGEN_GEOGRAPHY_FIXTURE=path/to/fixture.json cargo test -p worldgen-core --test amplify
```

The example prints a JSON report and, with `--out`, writes the artifact and PNG
diagnostics:

- hillshades of the ground and the amplified surface;
- the detail map, the constraint map and the area map;
- the difference a seed pin makes;
- 3× crops of a river, an area border and the most rugged ground.

The report covers:

- source and target resolution, timings, peak heap and bytes;
- input and output hashes and the repeat build;
- tiled versus whole-window;
- two areas in either order;
- the pinned-seed locality;
- per-class deltas, corridor, water and edge checks;
- continuity across area and biome borders.

The fixture is generated by the MMORPG
(`content/greyhaven/authoring/geography_fixture.py`). It is not committed here.
The tests use a synthetic fixture in the same format.

Delving Heights on 2026-12-01: the fixture from moenarch-games/mmorpg#1411,
fingerprint `6fee6bbe…`, 425×356 samples at 4 m. Measured with the default
settings on the development machine:

| Target | Samples | Whole window | Peak heap after it | Body bytes |
| --- | --- | --- | --- | --- |
| 1 m | 1697 × 1421 | 0.36 s | 25 MB | 12.1 MB |
| 0.5 m | 3393 × 2841 | 1.36 s | 61 MB | 48.2 MB |

At both resolutions:

- none of the 151,300 source samples changed;
- every preserved sample is unchanged (46,062 at 1 m);
- every road and river profile sample in the window is unchanged (Delving
  Track 256, Delving Run 259);
- the 256-sample halo tiles in reverse order match the whole window in every
  height, constraint byte and normal;
- the two areas generated in either order are identical.

At 1 m:

- free detail: RMS 64 mm, at most 1.12 m;
- area-border detail steps: at most 144 mm, against 974 mm inside areas;
- the source reports 27 `riverBedAboveSurface` findings at Delving Run's
  lower reach.
