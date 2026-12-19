# Settlements

Owner direction from the grill of 2026-12-18/19 (step 4 of the grass plan:
[grass lab](grass-lab.md), worldgen#254, #255). The first milestone is
implemented ([First look (#259)](#first-look-259)); the rest is direction, and
the issues below track the work.

## What the visitor experiences

- **Every era side by side.** Medieval villages, modern towns and everything
  between, in one world. Each settlement has its own era; a skyscraper downtown
  may stand near a medieval village, with rivers, forest or desert between them.
  Showing what the generator can make matters more than historical consistency.
  (This may change later; the era stays a per-settlement value so it can.)
- **A hierarchy, built in stages.** Lone farms, hamlets, villages and towns
  are one system at different sizes. Villages come first; towns follow on the
  same roads and plots.
- **Where people would build.** Settlements gather where the land suits them
  (river valleys, flat fertile ground, crossings, coasts) and thin out in
  mountains, deserts and deep forest, from the fields worldgen already has
  (slope, water, moisture, biome). A world setting scales how built-up the
  world is.
- **Linked by roads.** Neighbouring settlements are joined by roads that follow
  the terrain (a track between villages, a paved road to a modern town), with
  bridges or fords at rivers. Footpaths out to farms, fields and viewpoints
  come later on the same network.
- **The first village** has houses along its streets with mown gardens, a
  village green (the first park, on the lawn grass), and a centre on the green:
  a church or chapel, a well and a small market square. Fields, orchards and
  pastures round it come later.

## How it is generated

- **One rule system, not one module per feature.** Settlements, and the
  features placed today by hand-written modules, are described as rules over
  one shared structure: roads, blocks, plots and their uses, and objects
  placed by context (along a plot's edge, round a building, at a green's
  centre, by density). Hedges become one rule (along the edges of garden and
  field plots) instead of `hedges.rs`'s fixed cases; gardens and the tended
  ground (`land_use.rs`) and the houses (`buildings.rs`) move onto it too.
  Moving them is the system's first proof: their current output is the
  reference.
- **Top-down, never bottom-up.** Each level is decided whole, then divided:
  1. region: settlement sites and the road network;
  2. settlement: its outline, main streets and centre;
  3. blocks and plots cut from the space between the streets;
  4. a plot divided into building footprint, garden, yard or green;
  5. a building's massing (footprint, height, roof) from its plot, then split
     into floors, façade bays, doors and windows;
  6. details: hedges along plot edges, trees in gardens, benches on the green.

  A level only refines its parent and never changes its shape. Assembling
  small blocks into bigger ones (wave function collapse, stacked modules) is
  out: it looked chunky and contrived with the houses before.
- **Buildings: worldgen sets the massing, asset-tooling fills it.** worldgen's
  rules turn a plot into a footprint, floors and a roof shape and split the
  façades into bays. asset-tooling supplies pieces made for that split per
  era: wall panels that stretch or tile, window and door bays, corners, roof
  sections. Any footprint works and the outline always comes from above
  ([ownership](ownership.md)). The fixed compositions of `outpost-kit` give way
  to these pieces.
- Generation stays deterministic, streamed and tile-independent: the region
  level is a coarse plan every chunk can read, so a road or plot crossing a
  chunk border is the same from both sides.

References ([techniques](techniques.md#settlements)): Parish & Müller,
*Procedural Modeling of Cities* (SIGGRAPH 2001) for road networks; Emilien et
al., *Procedural Generation of Villages on Arbitrary Terrains* (2012) for
village layout on terrain; Müller et al., *Procedural Modeling of Buildings*
(SIGGRAPH 2006, CGA shape grammar, the basis of CityEngine) for plots and
top-down building splits; Horizon Zero Dawn's density layers (GDC 2017) for
scatter by density.

## Milestones

1. **First look.** The region plan and one village layout on the rule system:
   settlement sites, the roads between them, a village's streets, blocks,
   plots and uses, and the green. Visible on the minimap and in 3D (roads on
   the ground, lawn on gardens and the green, today's houses on house plots
   until the façade pieces exist). Hedges and gardens come from rules.
2. **The village centre and buildings from massing.** asset-tooling's
   medieval façade and roof pieces, the church, well, market stalls, fences and
   benches; buildings split from their plots.
3. **Towns and other eras.** Larger settlements, modern streets and buildings,
   paved squares and parks.
4. Later: footpaths, fields, orchards and pastures round villages.

## First look (#259)

Implemented in `worldgen-core`'s `settlements` module, for the owner to review.
Medieval villages, hamlets and lone farms stand where the land suits them,
joined by roads; houses face their streets, gardens are hedged and mown, and a
green with a lane round it sits at each village's centre. The minimap and the
`M` map draw the plan.

### One rule system, top-down

Every level is decided whole from its parent and only refines it. What each
level makes comes from one value of data, `SettlementRules::MEDIEVAL`
(`settlements/rules.rs`): plain Rust structures that a file could fill later.

1. **Region** (`region.rs`). The world is cut into 640 m cells. Each cell's
   site is the most suitable of 4 × 4 candidate spots in its inner 60 %.
   Suitability is one density layer in the manner of Horizon Zero Dawn (GDC
   2017) and Emilien et al.'s interest map (2012): a product of the biome
   (plains 1, drylands 0.45, tundra 0.4, forest 0.3, alpine 0.05), flatness,
   low ground, a bonus by rivers and lakes and a keep-out from their flood.
   The site's score averages the spot and the ground round it; a cell holds a
   settlement with a chance `density × share × score`, where `density` is the
   world's setting (1 by default; 0 builds nothing). A score from 0.5 makes a
   village (140 m outline, 15 m green, at least 3 main streets), from 0.22 a
   hamlet (70 m, 9 m green, 2 streets). Lone farms are the smallest
   settlement, on a 112 m grid of their own, away from roads and outlines.
   Every settlement carries an era (`Era::Medieval` for now).
2. **Roads.** Neighbours are linked by the relative neighbourhood graph of the
   sites (Toussaint 1980): two sites are linked when no third is nearer both
   than they are to each other, up to 1.4 km apart. It is a sparse,
   tree-like network of the kind Galin et al. build between settlements
   (*Authoring Hierarchical Road Networks*, 2011), and it leaves every two
   roads at a site at least 60° apart, so each becomes its own main street. A
   road runs from one village's gate (where its main street meets the outline)
   to the other's as a weighted anisotropic shortest path over the terrain
   (Galin et al., *Procedural Generation of Roads*, 2010; Emilien et al.'s
   road model): A* on a 10 m lattice in a corridor round the straight line,
   the 16-neighbourhood for gentle turns, each step costing its length times
   `1 + 6 (grade / 0.08)²` plus a ford's toll under water, then rounded by two
   passes of Chaikin's corner cutting. Integer costs keep it deterministic.
3. **Settlement** (`layout.rs`). The green at the centre, the lane round it,
   and a straight main street from the green to each road's gate; spurs into
   the widest gaps where there are fewer than the rules ask for.
4. **Blocks and plots.** A block is the strip along one side of a main street,
   or round the green between two streets. Its frontage is cut into plots
   12–18 m wide and 24 m deep: the split along an axis of Müller et al.'s CGA
   shape grammar (2006). As Parish and Müller (2001) drop lots without street
   access, a plot is dropped where it would cross a street or a passing road,
   overlap a plot kept before it, stand in water or rise more than 3.5 m.
5. **Plot uses.** A plot is a house plot with a share falling from 0.85 by the
   green to 0.5 at the outline, else a garden; the centre is the green. A
   house plot is divided into the house at its front, its door to the street
   behind a 1.5 m setback and its steps, and the garden round it.
6. **Placements by context**, the rules' `placements`:
   - **houses** on house plots: today's `outpost-kit` plans (house,
     farmhouse, smithy, in the old shares), fitted to the ground
     (`fit_building`) and turned to face the street at any angle
     (`BuildingPlacement::yaw`; quarter turns before). A house facing rising
     ground lifts its floor to the door (a foundation up to 1.3 m, at most the
     kit's four treads down); where it cannot stand, the plot is a garden.
     Until asset-tooling's façade pieces exist (asset-tooling#1179) these are
     the kit's fixed compositions;
   - **lawn** on house plots, gardens and the green: the tended layer (#255),
     in full on the plot and fading over 2.5 m;
   - **hedges** in lines along the back and sides of house plots and gardens,
     a bush every 1.7 m, 0.8 m inside, 85 % kept, open to the street (a
     farm's front is hedged but for its 5 m gate); along the open country's
     field borders and the forests' edges as before, but never on the
     settlements' ground.

Roads and streets are a ground layer, natively and in both browser lanes, with
no per-lane code: the chunk's vertex colours take a trodden-earth colour and
its ground layers gravel (`ChunkSnapshot::ground`), and the new
`ChunkSnapshot::bare` keeps the grass field and the meadow's patches off them
and off every house's clearing (`worldgen_meadow::Source::bare`). The map
tiles draw the roads, the plots by use with their edges, and every house's
roof ([minimap](minimap.md)).

**How to extend.** A new size of settlement is a `KindRules` entry; a new plot
use is a `PlotUse` and the placement rules naming it; a new thing placed by
context is a `PlacementRule` (a `Placement` in a `Context`), read by the level
that places it. The era is on every site for the later milestones to vary.

### What moved onto it

| Before | Now |
| --- | --- |
| `hedges.rs`: forest edges, field edges, a band round each house | `settlements/placements.rs`: the forest and field rules as data, and lines along the plots' edges |
| `land_use.rs`: a garden round each house | the lawn rule over the plots; `land_use` keeps the tended layer itself |
| `buildings.rs`: one house at a hashed spot in 22 % of chunks, quarter turns | houses on house plots, and lone farms (one plot each, the old spot search) |

The old output is the reference: a lone farm is laid out as a house was (the
flattest footing within 8 m, a garden 3.8 m round its clearing, a hedge open at
its door), now in fewer, more suitable places, its hedge a line along the plot.
Fields and forest edges keep their hedgerows outside the settlements.

### Streaming

The plan is a pure function of the world and the rules. A chunk gathers the
plan of its ground and a 24 m margin (`chunk_plan`), so a road or plot crossing
a border is the same from both sides at every level of detail
(`roads_plots_and_gardens_agree_across_chunk_borders_at_every_level_of_detail`,
`a_vertex_the_levels_share_is_alike_at_each`). A house belongs to the chunk
holding its centre, which carries it and its collision massing, so it is drawn
and collides once (`every_house_is_in_exactly_one_chunk`); its neighbours keep
their scenery and grass off its clearing. A process-wide memo keeps what each
level decided per world and rule set; it saves work and never changes a
result. The runtime and the chunk lifecycle are unchanged.

Sites, roads, streets and plots read the world's own seeds
(`TerrainSurface::world_level`); only the houses are fitted to the final
surface. An edit to an area's seeds therefore reaches the scenery at most 48 m
round the edited surface ([seeds](seeds.md), `SETTLEMENT_REACH`).

### Stills

The region round the spawn, 3.2 km across, north up (map tiles at 4 m a pixel:
`cargo run --release -p worldgen-core --example settlement_map -- OUT.png
--extent 1600 --metres-per-pixel 4`): villages and hamlets on the plains and
by the river, farms between them, roads along the valleys.

![The region's settlements and roads](images/settlements-region-map.jpg)

The village at (289, −464) from above: its plan on the map, and natively from
50 m up (`--view 289,-405,-90,-50,50`): the green and its lane, the main
streets, houses facing them, hedged gardens and lawn.

![A village from above](images/settlements-village-above.jpg)

Walking into it along its west street (`--view 185.3,-427.4,-19.4,-4`): native,
WebGPU and WebGL 2.

![Walking into the village: native, WebGPU and WebGL 2](images/settlements-walk-in.jpg)

### Digests and counts

The same-seed digests change by design: the houses move onto plots, roads tint
the ground, hedges and clearings move. River route, `main` → after:

| | `main` | After |
| --- | --- | --- |
| Snapshot digest | `59834355930937dd` | `51bd2fb2b203b5d5` |
| Collision digest | `29f8f9e9df10f3a3` | `90a93f63d8c02c5b` |
| Trees / shrubs / rocks along the route | 10 446 / 6 757 / 4 479 | 10 306 / 8 088 / 4 405 |
| Building collision triangles (near field, 85 chunks) | 7 992 | 3 048 |

Trees and rocks give way to plots and roads, the hedges add shrubs, and fewer
houses stand right by the river: farms keep off roads and villages, and
villages keep back from the water. The scene acceptance fixture's `house` view
moved to a village house at (−267.8, −172.3)
(`crates/worldgen-core/fixtures/acceptance-green-hills.json`); its other views
are unchanged.

### Cost

**Generation.** `chunk_stages` (49 chunks round the origin, one thread, three
repeats, warm): resolution 32 from 15.2 to 8.6 ms a chunk, 16 from 7.3 to 4.2,
8 from 5.8 to 3.0. The old per-chunk house search ran several times per chunk
(snapshot, collision, every neighbour's scenery); the plan is laid out once a
settlement. The first chunk of a region pays its plan once: 27–46 ms at the
spawn and two village chunks. Along the river route the native pool's median
generation went from 10.6 to 3.6 ms a chunk.

**Frames, native.** High, 1280 × 720, RTX 3060 Ti (NVIDIA 595.112.07),
2026-12-19: `main` and after alternated twice under the GPU timing lease;
fastest GPU median (120 frames a view) of each side, ± half the spread over the
rounds. **Contaminated**: Brave's GPU process (and Nautilus and Resources) held
GPU contexts before and after the runs.

| View | `main` GPU (ms) | After GPU (ms) |
| --- | ---: | ---: |
| `water` | 3.86 ± 0.04 | 4.02 ± 0.01 |
| `grass` | 3.77 ± 0.00 | 3.77 ± 0.00 |
| `rock` | 4.19 ± 0.00 | 4.17 ± 0.01 |
| `house` | 4.20 ± 0.01 | 3.86 ± 0.01 |
| `landscape` | 3.66 ± 0.00 | 3.66 ± 0.00 |
| The village walk-in (`view`) | 2.10 ± 0.00 | 3.73 ± 0.03 |
| Route median | 3.60 ± 0.10 | 3.51 ± 0.07 |

The village view costs what a village draws; on `main` that spot is an empty
meadow. After, 2 800 more instances are in view (houses at three levels,
hedges), the lawn's denser blades take the grass pass from 0.21 to 0.55 ms and
the lit pass goes from 0.87 to 1.91 ms. `house` looks at a village house now,
with fewer trees near it than `main`'s lone house. Elsewhere the views are
within 0.2 ms.

**Frames, browser.** Chromium 161 (`river-route.py --view 185.3,-427.4,-19.4,-4`,
1920 × 1080, quality medium, the page's defaults), `main` and after alternated
twice under the lease; WebGPU's GPU time and WebGL 2's wall time per frame
(medians of 120 frames), fastest of each side ± half the spread. Contaminated
as above. No page errors in any run.

| View | WebGPU `main` → after (ms) | WebGL 2 `main` → after (ms) |
| --- | ---: | ---: |
| `water` | 6.92 ± 0.03 → 6.97 ± 0.00 | 14.0 ± 0.2 → 12.1 ± 0.9 |
| `grass` | 6.45 ± 0.04 → 6.43 ± 0.02 | 10.1 ± 2.4 → 10.0 ± 0.6 |
| `rock` | 6.49 ± 0.03 → 6.52 ± 0.00 | 12.5 ± 0.3 → 12.1 ± 0.2 |
| `house` | 6.78 ± 0.05 → 5.98 ± 0.01 | 14.2 ± 0.1 → 11.7 ± 1.1 |
| `landscape` | 6.14 ± 0.01 → 6.01 ± 0.01 | 12.3 ± 0.1 → 12.0 ± 0.4 |
| The village walk-in (`view`) | 3.74 ± 0.03 → 5.71 ± 0.00 | 7.5 ± 0.8 → 11.3 ± 0.8 |
| Flight interval p50 | 5.0 ± 0.1 → 5.2 ± 0.0 | 8.9 ± 1.1 → 9.8 ± 0.0 |

The browser lanes pay for the village as the native viewer does: about 2 ms on
WebGPU and 4 ms of wall time on WebGL 2 at the walk-in, where `main` shows an
empty meadow. The flight's median interval rises by 0.2 ms on WebGPU and
0.9 ms on WebGL 2, within WebGL 2's spread between rounds.

### Known weaknesses

- **Star-shaped villages.** Every main street is straight from the green to a
  gate, so villages read as stars; plots line only the streets and the green,
  and the land between the streets stays meadow. Streets that curve with the
  terrain, lanes between the main streets and back plots are the next
  refinements.
- **No bridges or fords drawn.** A road under water is not drawn, and a street
  may run into a pond or across a stream.
- **Roads beyond the ring.** The far terrain carries no roads, and on the
  coarsest ring (8 m lattice) a 4–5 m road can break into dashes.
- **Clearings.** A house's clearing is bare earth round it and reads as a pale
  apron from above.
- **Houses are the kit's compositions**, three plans; façades split from
  massing come with asset-tooling#1179 (milestone 2).
- **Seed areas.** The coarse plan ignores area-scoped seeds, so a plot can sit
  on water an area's erosion seed made (no house is placed there).

## Open questions

- Should the same rule system also replace `ScatterWorkbench`'s data-driven
  layers for imported worlds, so both profiles share one rule system?
- How rules are written: Rust data, or files the owner can edit (a JSON or
  grammar format)?
- How a settlement's era is chosen (random per settlement, by region, by size).
