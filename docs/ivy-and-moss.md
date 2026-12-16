# Ivy and moss

The owner asked for "bushes, flowers and ivy and stuff like that"; the bushes and flowers landed
in #203. This layer lays asset-tooling's `ivy` and `moss` kits over what the world already
draws: ivy on the houses' walls and corners and on old trunks, creeping out of the woods' edges;
moss on rock tops, round stones' and trees' feet, along the north walls' foundations and on damp,
shaded ground. Natively, on WebGPU and on WebGL 2 alike, from one composition.

## The kits

`ivy` and `moss` are rolling releases of asset-tooling, each with a `descriptor.json` whose
pieces declare an `attach` mode (where the piece's origin goes), a `fit` and their bounds.
`apps/web-three/scripts/fetch-forest-kits.sh` fetches them with the forests' kits into
`public/kits/ivy` and `public/kits/moss` (the Pages build too). They are required (#194): a
missing one is an error naming that script; nothing stands in for a piece.

| Piece | `attach` | Placed |
| --- | --- | --- |
| `ivy.kit.column-wrap` | `column` (`fit.radius` 0.42 m) | on a grown tree's trunk |
| `ivy.kit.ground-creeper` | `ground` (vines from the -Z edge) | out from an ivy trunk's foot; out of a broadleaf wood's edge |
| `ivy.kit.corner-wrap` | `corner` (`fit.front` 1.32 m) | on a house's corners |
| `ivy.kit.wall-patch`, `ivy.kit.runner` | `wall` | on a house's plain walls |
| `moss.kit.top-cap` | `top` | on the solid rocks' tops |
| `moss.kit.foot-ring` | `foot` (`fit.halfWidth` 0.34 m) | round a shaded boulder's, block's or talus' foot; round a grown tree's foot |
| `moss.kit.step-strip`, `moss.kit.corner-strip` | `block-foot` | along the foot of a house's north walls |
| `moss.kit.ground-mat`, `moss.kit.scatter` | `ground` | on damp ground by alders and above bank stones; under beeches and spruces |

Not used yet: `ivy.kit.curtain` (`wall-top`: the houses' walls end under their eaves and the
world has no freestanding walls), `ivy.kit.pedestal-patch` and `moss.kit.edge-drape` (`edge`:
no measured front edge on the rocks yet).

## Placement (`worldgen_forest::overgrowth`)

Deterministic Rust, a pure function of a chunk's trees, rocks, buildings and ground, with no
renderer types: the page's generation worker packs the pieces with the chunk's plants
(`worldgen_forest::pack`, source 3) for both browser lanes, and the native viewer's chunk
payload takes the same pieces.

- **Ivy on trunks.** About two in five of the grown oaks and alders, three in ten of the grown
  beeches and one in eight of the grown Scots pines (worldgen-core's tree size from 0.5) carry a
  `column-wrap` on the trunk's axis at its foot, scaled to the bark's radius at 0.8–1.6 m for
  the kit's `fit.radius` and stretched up to a fifth taller; seven in ten of them a
  `ground-creeper` running out from the foot on the side the wrap faces, its vines starting at
  the bark. Young, ancient and birch trees and spruces carry none.
- **Ivy on houses.** Three buildings in four take a `corner-wrap` on one or two corners and a
  `wall-patch` (0.85–1.2 of the kit's size) or a `runner` (climbing 1.7–2.6 m) on two to four
  stretches of wall, only where the outpost kit's compositions put plain wall: never over a
  window, the door and its steps or the chimney (`overgrowth::openings`, held to the fetched
  compositions), never over one another and never above the eaves. Each stands 7 cm out of the
  wall's face (the window frames and plinth stand 6 cm out), rooted on the drawn ground at the
  wall's foot, down a foundation's socle or up the buried plinth.
- **Ivy at forest edges.** One broadleaf in three on the forest biome's edge sends a
  `ground-creeper` 2–4.5 m out into its shade on the open side.
- **Moss on rocks.** The limestone outcrops, ledge and blocks, the crag's buttresses, spire and
  talus and the river boulders take a `top-cap` at up to three sites each (below), half the
  time, more often in the woods (a tree within 10 m) and where the site faces north; none on a
  stone standing in the water, none too small to see (under 0.25 of the kit's size). A shaded
  boulder, block or talus stone takes a `foot-ring` round its foot half the time.
- **Moss at tree feet.** A third of the grown trees whose foot carries no surface roots take a
  `foot-ring` sized to the bark's radius at its foot, its wide ends north and south.
- **Moss along foundations.** Three houses in five lay `step-strip`s (a narrower
  `corner-strip` now and then at a wall's ends) every 1.5 m along the foot of their walls that
  face north, on plain wall only, on the drawn ground at the plinth's or socle's foot.
- **Moss in the damp.** Half the alders lay a `ground-mat` on their north side, a quarter of
  the beeches and spruces a `scatter` in their shade, and a third of the bank stones a mat or
  scatter 1.2–2.5 m uphill of them, 0.2–1.5 m above the waterline.

**On surfaces.** Pieces on the ground lie on the chunk's drawn triangulation, tilted with it
and sunk 1–2 cm, as the understory does; none on ground steeper than 0.72 (its normal's
height), more than 1.2 m below its host, under water or in a building's clearing (the
foundations' strips excepted). A trunk's wrap stands where the tree stands on the drawn ground
(`worldgen_forest::root`). A rock's cap lies at its measured site in the rock's own transform.

**The same at every level of detail.** Which pieces a chunk grows, where (x, z), how big and
how turned is decided by their hosts (trees, rocks and buildings, the same at every level of
detail) and by the 8 m lattice every finer lattice of the chunk holds
(`Ground::coarse`, `coarse_wetness`, `coarse_biome`); only a piece's height and tilt follow the
ground drawn at its level, as the trees' do. A house's ivy is sized to stay under the eaves
from that coarse ground. The pieces that lie on the ground (creepers, mats, scatter, rings,
strips) are laid on the chunks that carry an understory (the 2 and 4 m lattices, within about
160 m); the ivy on trunks and walls and the moss on rocks on every chunk.
`overgrowth_is_the_same_at_every_level_of_detail` holds the 2, 4 and 8 m lattices of 49 chunks
to it.

**What the kits declare comes with the plants' fit.** The generation worker reads no kit. What
the ivy and moss kits declare of the pieces it places by reaches it with the plants' fit, as the
other forest models' footprints do (#205, `docs/forests.md`): each piece's footprint (width,
depth and height) and the length its `fit` sizes it for by how it attaches (the
`column-wrap`'s `radius`, the `corner-wrap`'s `front`, the `foot-ring`'s `halfWidth`).
`overgrowth::Sizes` derives from them the wrap and ring scales, the corner's and wall pieces'
heights, the wall pieces' widths and the strips' half widths. The few bounds no kit declares
(how far the `corner-wrap` runs back, where the wall pieces start along the wall, how far the
`ground-creeper` reaches back) stay constants measured on the meshes (`CORNER_SIDE`,
`WALL_PATCH_LEFT`, `RUNNER_LEFT`, `CREEPER_BACK`). `worldgen-scene`'s
`the_overgrowth_fits_are_the_fetched_kits` holds both to the fetched kits, each piece's `attach`
included.

**Attachment measurements.** The Greyhaven broadleaves declare each
individual's `trunk` measurements in the producer descriptor. `PlantFit`
passes both radii and the signed local centre to native and browser
placement. The kit test checks them against the finest bark mesh through
render-engine. Older kits and conifers use the existing measured fallback.

- `TRUNKS`: per grown oak, beech, alder, Scots pine and spruce individual, the bark's radius
  about the trunk's axis at its foot (0.15–0.25 m up) and at 0.8–1.6 m, and the axis' offset,
  on the finest level's opaque primitives;
- `ROCK_TOPS`: per solid rock piece, up to three sites where a moss cap lies, 0.2–6 m above
  the piece's origin: the least-squares plane through the finest level's top surface under the
  cap's footprint (rays cast straight down), turned along, across or diagonally over the top,
  moved to 2 cm under the stone's highest point there, so the moss's 4 cm tufts show everywhere,
  at the largest scale (0.35 to 2.2 of the kit's) where the cap then hangs nowhere more than
  3 cm over the stone (3.5 cm on the river boulders). A first cut lowered the caps until they
  hung at most 1.5 cm: on rough limestone they sank into the stone and did not show.

`cargo run --release -p worldgen-scene --example overgrowth_sites` prints both tables from the
fetched kits; `the_overgrowth_sites_are_the_fetched_meshes` checks the effective values against the
kits. asset-tooling#1135 asks the tree and rock kits to declare them.

## Composition (`worldgen-scene`)

The ivy and moss are forest entries (`worldgen_forest::ENTRIES`, kits `Ivy` and `Moss`, roles
`Climber` and `Mat`), so they go through the forests' layer as the understory does: render-engine's kit
reader reads them natively and in the wasm over the files the page fetches (`kitNeeds`), each
kit material is one material, the plants are retained instances per shown chunk at their
levels of detail, switching at the descriptors' `referenceMaxDistance`s with the forests'
dithered cross-fade. The ivy draws like ground cover: its leaf cards take the foliage treatment
without a crown and flutter on the height bend. The moss is flat masked mats, drawn in the kit's
material as it states it, with no wind: the foliage treatment fades cards as they turn edge-on,
which hid every mat seen from eye height. Both cast into the near sun cascades only and clear no
grass. One change in Rust draws them on every lane.

## Evidence

[`acceptance/ivy-and-moss/`](acceptance/ivy-and-moss/README.md): stills on the three lanes
before and after, and the cost.
