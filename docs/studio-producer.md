# Studio producer

`apps/worldgen-studio` runs worldgen headlessly for a procgen-studio project adapter (#291): one
command reads a JSON request, writes a minimap, a heightfield and the routes of an area, and prints
a manifest of them. It needs no GPU, browser or kits. The adapter itself lives in procgen-studio.

```sh
cargo run --release -p worldgen-studio -- apps/worldgen-studio/examples/green-hills.json OUT_DIR
```

`OUT_DIR` is created, and files of the same names in it are replaced. stdout holds the manifest and
nothing else. A failure exits non-zero with one line on stderr; a request the producer refuses
writes no file.

![The example request's minimap and heightfield](images/studio-producer.jpg)

## Request

```json
{
  "version": 1,
  "seed": "green hills",
  "area": { "centre": [0, 0], "halfExtent": 800 },
  "metresPerPixel": 2,
  "settlements": { "density": 1 }
}
```

- `version`: `1`. Other versions and unknown fields are refused.
- `seed`: the seed text as typed on the page, or a `SeedSpec` object ([seeds](seeds.md)).
- `area`: its centre, world `[x, z]`, and the distance from it to each side, in metres. The centre
  lies within 100 km of the origin; `halfExtent` is at most 4096.
- `metresPerPixel`: 0.25 to 64, dividing a 64 m chunk into whole pixels (1, 2, 4, …). The picture
  has at most 20 million pixels.
- `biomes`: optional: what to change of the [biome rules](#biome-rules). Every output follows it; the
  page and the viewer always draw the default.
- `settlements`: optional, as is each field in it. The minimap and the routes follow both; the page
  and the viewer always draw the default.
  - `rules`: what to change of the settlement rules, below.
  - `density`: the rules' density setting ([settlements](settlements.md)): `0` none, `1` the
    default, more for more. It goes before `rules.region.density`.

### Biome rules

Each point has a climate of four noise fields, each -1 to 1 with most ground near 0. The rules are the
thresholds that turn it into a biome. The first that fits wins, in this order; plains are what is left.

| Field | Default | The biome takes |
| --- | --- | --- |
| `tundra.maxTemperature` | -0.28 | colder ground |
| `alpine.minContinentalness` | 0.22 | ground above both this |
| `alpine.minRuggedness` | -0.05 | and this |
| `drylands.maxMoisture` | -0.2 | drier ground |
| `forest.minMoisture` | 0.12 | wetter ground |

`worldgen-studio --print-default-biomes` prints them as JSON, `BiomeRules::DEFAULT` in
`crates/worldgen-core/src/biomes.rs`. `biomes` takes the whole set or a part of it, laid over the
default:

```json
{ "biomes": { "tundra": { "maxTemperature": -0.05 } } }
```

Each value is -1 to 1, and `forest.minMoisture` at least `drylands.maxMoisture`; equal values leave no
plains. Unknown fields and values out of range are refused, naming the field:
`biomes.tundra.maxTemperature: must be -1 to 1`.

A moved threshold moves:

- `minimap.png`: the ground's colour, its relief and what grows and stands on it.
- `heightfield.png`: each biome has its own relief, so the heights change where the biome does, and a
  little way beyond, where the two blend. The lakes' levels follow the ground at their centres.
- `routes.json`: people settle by biome and slope, so the settlements and ways change. In `riverRoute`
  only the camera's height can.

The seed, the grid, the climate itself, the lakes' places and the river's course and level stay.

![Green hills with the default rules, with more tundra and with more mountains: minimaps above, heightfields below](images/studio-producer-biomes.jpg)

The example request with the default rules, with `tundra.maxTemperature` -0.05, and with
`alpine.minContinentalness` -0.1. Each heightfield has its own scale (`minMetres`, `maxMetres`).

### Settlement rules

`worldgen-studio --print-default-rules` prints the default rule set as JSON, `SettlementRules::MEDIEVAL`
in `crates/worldgen-core/src/settlements/rules.rs`. That file documents every field; the JSON names
are the Rust ones in camelCase. `settlements.rules` takes the whole set or a part of it, laid over
the default:

```json
{ "settlements": { "rules": { "roads": { "path": { "maxGrade": 0.12 } } } } }
```

- An object changes the fields it gives and keeps the others.
- A list (`kinds`, `ways`, `placements`, a pair of numbers) replaces the whole list. To change one
  entry, send the default list with that entry changed.
- A variant with values is an object of its name, `{ "share": 0.55 }`; one without is its name,
  `"rest"`.
- `null` as an upper limit of a division's `width`, or as a tree `spacing`, is no limit.
- Unknown fields and values out of range are refused, naming the field:
  `settlements.rules.region.cell: must be 240 to 10000`. The ranges (`rules/json.rs`) keep the
  layout finite and within the margins its chunks look for it in; they do not promise a good
  village or a quick run.

![The same request with the default rules, and with a village green of 40 m instead of 15 m](images/studio-producer-rules.jpg)

The village at (289, −464) in green hills from one request, 0.5 m per pixel: the default rules on the
left, `kinds[0].green.radius` 40 instead of 15 on the right.

## Manifest

- `version`: `1`.
- `request`: the request as sent.
- `worldgen`: `commit`, the commit the binary was built from, with `-dirty` after it when the
  generation sources differed from it, or `null` for a build outside a git checkout; and
  `artifactRevision` ([seeds](seeds.md#artifacts-fingerprints-and-candidates)).
- `grid`: the pixels both images share, so pixel `(column, row)` is the same ground in each. `width`
  and `height` in pixels; `origin`, the world `[x, z]` of the centre of pixel `(0, 0)`, the
  north-west corner; `spacing`, metres between pixels; `bounds`, the ground covered. Columns run
  east (+x), rows south (+z). The grid is whole 64 m chunks, so it covers the area and up to a chunk
  more on each side.
- `files`: per output its `path` within `OUT_DIR`, `sha256` and `byteLength`, and what else its
  reader needs.

| Key | File | Content |
| --- | --- | --- |
| `minimap` | `minimap.png` | The [map tiles](minimap.md) of the grid's chunks, stitched (`TerrainSurface::map_image`), 8-bit RGB. |
| `heightfield` | `heightfield.png` | `TerrainSurface::height` at each pixel's centre, 16-bit greyscale. A sample `v` is `minMetres + v / 65535 × (maxMetres − minMetres)`; both are in the manifest entry. |
| `routes` | `routes.json` | The settlements, ways and river route, below. |

The heightfield is the final ground, with riverbeds and lake beds. It leaves out the levelling under
the ways, which the chunks add to their own vertices ([settlements](settlements.md)).

`routes.json` (`version` 1), in world metres:

- `settlements`: each site whose settlement reaches the grid: `kind` (`village`, `hamlet`, `farm`),
  `centre`, `radius`, `score`, `era` and its plan `cell`.
- `ways`: each road, street and lane that reaches it, whole, so it can run on beyond the grid.
  `kind` (`road`, `street`, `ring`, `lane`), `width`, `points` (the polyline, `[x, z]`),
  `surfaces` (`from` and `to` in metres along it, and `gravel`, `earth`, `mud` or `cobble`), and
  `fords` (spans `[from, to]` through water).
- `riverRoute`: the fixed camera flight along the world's river (`route.rs`), wherever the area is:
  `poses` at `framesPerSecond` for `seconds`, each a `position` with `yaw` (from +x towards +z) and
  `pitch` in radians, and `stills`, the named frames.

The same request gives the same bytes from one revision, native or in a browser. `bun
scripts/plan-parity.ts` checks it, also in CI.

## In a browser

`crates/worldgen-plan-wasm` is the same producer as WebAssembly, for a page without a server. Build it
with `wasm-pack build crates/worldgen-plan-wasm --release --target web --out-dir DIR`. The module is
0.9 MB.

```js
import init, { produce } from "./worldgen_plan_wasm.js";

await init();
const plan = produce(JSON.stringify(request)); // throws what the command prints to stderr
const manifest = JSON.parse(plan.manifest);
const minimap = plan.file(manifest.files.minimap.path); // Uint8Array
plan.free();
```

`produce` runs until it is done, about as long as the command, so call it in a worker. To cancel a run,
terminate the worker.

## Adding an output

Write a function from `World` (the surface, the settlement rules and the grid) to the file's
`Content` in `crates/worldgen-plan/src/outputs.rs`, and list it in `OUTPUTS` with its manifest key
and file name. `facts` are the extra fields of its manifest entry. Digests, writing and the manifest
follow. Generation belongs in `worldgen-core`; the function only encodes what it returns.

A new field of the settlement or the biome rules is part of the request without further code; give it
a range in `crates/worldgen-core/src/settlements/rules/json.rs` or in `BiomeRules::check`. A new rule
set takes its overrides, ranges and errors from `crates/worldgen-core/src/rules.rs`. Another setting
goes into `Request` in `crates/worldgen-plan/src/request.rs`, and is applied in `Request::world`.

## Limits

- The biome rules place the biomes that exist. Their relief and vegetation are not request data.
- The example (832 × 832 pixels) takes about 10 s in a release build on the development machine; the
  time grows with the area's chunks.
