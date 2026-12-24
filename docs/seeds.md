| valley | the opt-in geological valley: axis, strata, gullies, scree, detail | — |
# Hierarchical seeds and scoped regeneration

`worldgen-core`'s seed module (#87) lets an author set seeds for a world, its
continents, regions and subregions, keep generation layers independent, and
regenerate selected layers or areas offline without ever replacing output that
was already accepted. Generation stays deterministic and offline; nothing here
generates authoritative terrain at runtime.

## Owner decision

Issue #87 asked which parent-reroll and pinning semantics to adopt before any
cascade was implemented. The alternatives were:

- **A, full cascade**: every seed derives from its parent; changing an
  ancestor re-seeds and regenerates every descendant.
- **B, independent seeds**: every area carries its own seed, with no inheritance.
- **C, inheritance with overrides and locks**: unpinned seeds derive from the
  parent, explicit overrides win at any level, and accepted output is protected
  by locks and review.

The owner chose **C** (2026-12-01, moenarch-games/mmorpg#1392 Q1): unpinned
descendant seeds derive deterministically from their parent; explicit seed
overrides are allowed at world, continent, region and subregion level; terrain,
erosion, ecology and cosmetic scatter are independent, domain-separated layers
(plus `valley`, the opt-in geological valley source, `docs/geological-valley.md`,
and `region`, the opt-in regional landscape, `docs/regional-context.md`);
accepted artifacts can be locked, and layers or areas regenerated selectively.
Parent or upstream changes produce reviewable candidates with an impact and
conflict report and never silently replace accepted output. A numeric seed pin
is distinct from a lock on accepted output: shared upstream geography can still
change what a pinned area generates, and the review flow below flags that.

## The saved spec

A `SeedSpec` is the saved, versioned form (`version: 1`). Settings and tools
store this spec rather than a separate config store of their own.

```json
{
  "version": 1,
  "world": {
    "id": "world",
    "scale": "world",
    "seed": "0x000000005eed0001",
    "children": [
      {
        "id": "greyhaven",
        "scale": "region",
        "seed": "0x00a1b2c3",
        "layers": { "scatter": 7 },
        "bounds": { "min": [0, 0], "max": [4096, 4096] }
      }
    ]
  }
}
```

- `id`: stable and unique in the tree; lowercase letters, digits, `-`, `_`, `.`,
  starting with a letter or digit, at most 64 bytes.
- `scale`: `world`, `continent`, `region` or `subregion`. A child is strictly
  finer than its parent. Levels can be skipped.
- `seed`: optional explicit override. Required on the world. Seeds are 64-bit
  keys, written as `"0x…"` strings of 16 hexadecimal digits so that JavaScript
  numbers cannot round them. A JSON number or a shorter `"0x…"` hex or decimal
  string is also accepted, which is the form the MMORPG generation fixture uses
  for its per-scale seeds (moenarch-games/mmorpg `docs/GENERATION_FIXTURE.md`).
  Specs saved with 32-bit numbers still read; the resolved tree reports every
  seed in the 16-digit form.
- `layers`: optional per-layer pins (`terrain`, `erosion`, `ecology`, `scatter`,
  `valley`, `region`).
- `bounds`: the node's world-space area in whole world units, half-open
  (`min <= (x, z) < max`). Required below the world and forbidden on it.
  Children lie inside their parent. Siblings may touch but must not overlap.

Unknown fields and versions are rejected. `SeedSpec::from_world_config` turns a
single-seed `WorldConfig` into a spec that pins every layer to that seed, and it
generates exactly the single-seed world.

## Derivation

`derive_seed(parent, domain, label)` is rust-kernels' `hash_kernels::derive_key`
(64-bit FNV-1a over the versioned kernel tag and length-prefixed inputs,
finished with `fmix64`), with worldgen's own tag in front of the domain:
`derive_key(parent, "worldgen.seed.v2/" + domain, label)`. Keys are 64 bits, so
even odds of a collision need about 5 × 10^9 keys instead of 77,000. No PRNG is
advanced, so a seed depends only on its own inputs. Build, enumeration order and
sibling count cannot change it. Golden values in `tests/seeds.rs` hold the
derivation fixed.

Generation reads keys only through rust-kernels: noise is `noise_kernels::Lattice`
value noise (`value2_f32` for the demo surface, `value2` for amplification,
erosion and scatter), each fbm octave on its own `Lattice::octave`, and
per-cell choices are the lanes of `hash_kernels::cell_hash2`. A sub-stream is
`hash_kernels::stream_key(key, stream)`, mixed before any lattice hashing, so
two layers of one key never share a lattice family (as `seed ^ salt` did).

For each node:

- **Node seed**: the pin, or `derive(parent.seed, "node", id)`.
- **Layer seed**: the layer pin. Otherwise, with a node seed pin (or on the
  world), `derive(node.seed, "layer", layer)`. Otherwise
  `derive(parent.layer, "node", id)`. So a layer pin upstream reaches only that
  layer, and a node seed pin re-roots every unpinned layer below it.

`SeedTree::resolve` validates the spec and resolves every seed, recording its
origin (`pinned` or `derived`), in canonical order: depth first, siblings by id.

## Layers, shared context and borders

| Layer | Shared world context (world node only) | Local (owning area) |
| --- | --- | --- |
| terrain | climate, domain warp, continental swell, overhang placement | relief: broad hills, detail, ridges, biome texture |
| erosion | the river network | lakes (owned by the area holding their 512-unit cell's centre) |
| ecology | — | which tree, shrub or rock grows in each cell (area owning the cell centre) |
| scatter | — | rotation and scale of those instances |

Shared context always reads the world's layer seeds. An area override cannot
break the climate, the river network or the domain warp at its border. Local
relief is evaluated per containing node and blended from each child into its
parent across `SEED_BLEND_BAND` (48 units) inside the child's border, with a
smoothstep weight that is zero on the border. On the border itself both
neighbours use their parent's relief, so areas with unrelated seeds meet without
a crack. Water levels are the natural height at a lake centre or at the river's
centre line, so a river crossing a border keeps one surface on both sides.

Climate boundaries use a separate blend. The map and ecology still use the
discrete biome. Terrain uses `BiomeRules::weights` to blend both the height scale
and the small surface features across the same climate thresholds
([biome rules](studio-producer.md#biome-rules)). Cold land
takes its share first, then mountains, then the remaining lowlands split by
moisture. This keeps the total weight at one even at three-way junctions.
The falloff is in climate units, so its width in metres follows the local
climate gradient. The geological valley uses this relief for its rims too.

For a ground-level check, open `?view=430,-196,-98,-10` in `green hills`.
The dry grass meets the tundra here. Check that the slope continues through
the colour change without a wall. When adding a biome, update the classifier
and its falloff together, then exercise both sides of the new threshold in
`climate_thresholds_do_not_step_the_ground`.

## Artifacts, fingerprints and candidates

An artifact is one layer of one node's area (`ArtifactKey`, written
`node/layer`). Its fingerprint hashes `ARTIFACT_REVISION`, the artifact's id,
layer and area, and every seed and area its output can read:

- **terrain**: terrain seeds of the nodes overlapping the area (its ancestors,
  itself and its descendants).
- **erosion**: as terrain, plus the erosion and terrain seeds over the area's
  512-unit lake cells, and the terrain seeds of the river's centre-line strip
  (`|x| < 123`) over the area's rows.
- **ecology**: the erosion reads of the area grown by 4 units (instance jitter and
  the gradient), plus ecology seeds there.
- **scatter**: the ecology reads, plus scatter seeds.
- **valley**: terrain seeds of the nodes overlapping the area and of the valley
  axis strip (`-194 <= x < -46`) over the area's rows, plus the world's valley
  seed. Its digest covers the valley surface's final heights and water.
- **region**: terrain seeds of the nodes overlapping the area, plus the world's
  region seed and the regional context revision. Its digest covers the regional
  surface's final heights (default settings, `docs/regional-context.md`).

A change to an upstream layer therefore invalidates the layers that read it
(terrain → erosion → ecology → scatter). A change in a sibling that the area does
not read changes nothing. `SeededWorld::artifact_digest` hashes an artifact's
quantized output, and the tests check that it changes and stays in step with the
fingerprint.

A `Candidate` is an artifact key plus the fingerprint it would be generated
from. The same inputs always name the same candidate.

`preview_impact(before, after)` lists every artifact whose fingerprint an edit
changes, adds or removes, before anything is generated.

## Review: accepted output stays until reviewed

A `ReviewLedger` (`version: 1`) records each accepted artifact's fingerprint and
whether it is locked. `plan_regeneration(tree, ledger, scope)` only reads it.
Each artifact is reported with one status:

- `new`: nothing accepted yet.
- `current`: accepted from the current inputs.
- `stale`: the inputs changed. The accepted artifact stays in use.
- `lockedConflict`: the inputs changed under a locked artifact. It is kept and
  flagged for reconciliation.

Candidates are offered only inside the scope: the named nodes with their
descendants, and the named layers (empty means all). Stale or conflicting
artifacts outside the scope are still listed in the report
(`impacted_outside_scope`). Artifacts of deleted nodes are listed as `orphaned`.

Nothing is replaced until the author calls `ReviewLedger::accept` for a
reviewed candidate. That changes exactly that artifact. It refuses a locked
artifact until the author unlocks it explicitly. Changing a seed, a pin or an
ancestor therefore only ever produces candidates and a report. The previously
accepted result stays the accepted result until someone reviews and accepts its
replacement. A numeric pin keeps an area's seeds fixed, but its fingerprint still
covers the shared context it reads, so an upstream change still shows up as
`stale` or `lockedConflict` rather than passing unseen.

`cargo run -p worldgen-core --example seed_plan -- spec.json [ledger.json] [node…]`
prints the resolved seeds and the plan as JSON, for offline review.

## Edits: review, apply and changed regions

`review_edit(applied, draft, ledger)` gathers what an author checks before an
edit from the applied spec to a draft takes effect: the impact (as
`preview_impact`), the plan of the draft scoped to exactly the impacted
artifacts, the changed regions, and every locked artifact the edit would
change or remove (`locked`). `apply_edit` accepts the impacted candidates into
the ledger, or refuses the whole edit, changing nothing, while `locked` is not
empty: the author unlocks explicitly or changes the edit. Artifacts of removed
areas stay in the ledger as orphans; a locked one blocks the removal.
`ReviewLedger::accepting(tree)` starts a ledger from a world already seen.

`changed_regions(before, after)` lists, per layer, the world-space areas whose
generated output can differ. Outside all of them every chunk generates
bit-identically from either tree (`tests/seeds.rs` checks this chunk by chunk),
so a consumer regenerates only chunks touching them:

- A changed world layer seed is shared context: that layer and the layers
  reading it change everywhere (no area).
- A changed terrain seed of an area changes heights in the area, the lake
  levels of the 512-unit cells it overlaps and, when it crosses the river's
  centre-line strip, the river level of its rows across the whole world.
- A changed erosion seed changes the lakes of the cells whose centre the area
  holds, which may be none.
- Ecology and scatter change in the area grown by their 4-unit reach.
- A changed surface (terrain, erosion) also reaches the scenery up to 48 units
  round it (`SETTLEMENT_REACH`, #259): a house is fitted to the final surface
  there and the scenery keeps clear of it. The settlements' plan itself (sites,
  roads, streets and plots) reads the world's own seeds only
  (`TerrainSurface::world_level`), so no area edit moves it.
- A changed terrain seed also changes the valley surface in the area and, when
  the area crosses the valley axis strip, along its rows across the world. Only
  the world's valley seed is read, so an area's valley pin changes nothing.
- A changed terrain seed also changes the regional surface in the area. Only
  the world's region seed is read, so an area's region pin changes nothing.
- An area added, removed, moved or re-parented changes every layer over its
  old and new bounds.

Surface regions are grown by the gradient's 1-unit reach, instance regions by
the ecology reach, or by the settlement reach where the surface changed; an
ecology or scatter artifact's fingerprint reads the terrain that far round its
area. Fingerprints stay conservative over what an artifact reads,
so the impact can list artifacts whose regions are empty (an erosion pin on an
area holding no lake centre changes no chunk).

## Browser workbench

`apps/web-three` reaches these rules through `worldgen-wasm`
(`seed_spec_from_text`, `inspect_seed_spec`, `review_seed_edit`,
`apply_seed_edit`, `set_seed_artifact_lock`, `seed_ledger_accepting`,
`SeededChunkGenerator`), passing the JSON documents above unchanged.

- Saved specs live in one store, `localStorage["worldgen.seed_specs"]`
  (`{ "version": 1, "specs": [{ "id", "name", "spec", "ledger" }] }`), each
  spec and ledger in exactly the formats above. The settings session holds only
  the reference: `world.seed_spec`, a device-scoped text setting with the
  active entry's id, empty for the text seed.
- With no active spec the world generates from the text seed, as before. A spec
  created from the current seed (`SeedSpec::from_world_config`) generates
  exactly that world. Typing or rolling a new text seed returns to it.
- The seed workbench (Seeds, or Settings → World) shows the area tree, each
  area's effective seed per layer as pinned or inherited, and each layer's
  accepted output with its lock. Pins, clears, added and removed areas form a
  draft; nothing changes until Preview impact lists the affected outputs, the
  regions to regenerate and any locked output, and Apply accepts it. Apply is
  disabled while the edit would replace locked output.
- Applying invalidates only the cached chunks touching the changed regions
  (`WorldRuntime::invalidate`, a new revision so older work is dropped); the
  rest of the world is kept. Replaced chunks keep showing until their
  regenerated snapshots arrive, and a regenerated chunk under the player sets
  the player on its new surface.
- Import JSON adds a spec (validated by `worldgen-core`) and accepts its world as
  generated; Export JSON shows the applied spec.

## Limits

- Outputs are bit-identical for equal inputs on one build target. Across targets
  the surface's quantization boundary applies (`docs/terrain-surface.md`).
- The browser keeps locked output by refusing edits that would replace it; it
  cannot show a locked area from older seeds beside a regenerated neighbour.
  Regeneration works at chunk granularity: a chunk touching a changed region is
  rebuilt whole, its unchanged layers identically.
- Manual-edit precedence (mmorpg #1392 Q2) is implemented for the imported
  terrain profile (`docs/amplification.md`). Landscape profiles (Q3) start
  there as per-area terrain-shaping overrides; this contract only provides the
  seeds, locks and review they build on.

## Version 2 (#130)

Seeds became 64-bit rust-kernels keys and every hash and value noise moved to
rust-kernels (`hash-kernels`, `noise-kernels`). This deliberately changes every
generated output for the same seeds: the demo terrain and its climate, water,
scenery and overhangs, the geological valley, amplified detail, erosion strata
and scatter placements. The derivation tag is now `worldgen.seed.v2`, and
`ARTIFACT_REVISION`, `AMPLIFY_REVISION`, `EROSION_REVISION` and
`SCATTER_REVISION` are 2, so every accepted artifact and every amplified,
eroded or scattered artifact from version 1 is reported stale instead of
silently replaced. Text seeds hash through the same derivation
(`derive_seed(0, "text", text)`). The value noise now interpolates with the
quintic fade instead of the cubic smoothstep, and fbm octaves no longer share
one lattice family.

![The demo terrain for seed "green hills" before and after version 2](images/seeds-v2-demo-before-after.jpg)
