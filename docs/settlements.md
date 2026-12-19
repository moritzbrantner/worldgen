# Settlements

Owner direction from the grill of 2026-12-18/19 (step 4 of the grass plan:
[grass lab](grass-lab.md), worldgen#254, #255). The first milestone is
implemented ([First look (#259)](#first-look-259)) and its villages grow with
the land ([#263](#villages-that-grow-with-the-land-263)); the rest is
direction, and the issues below track the work.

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

This section records the first look as merged. Its levels 2 to 4 (the green,
the streets, the blocks and the plots), the houses' clearings and the fords
were refined by [#263](#villages-that-grow-with-the-land-263), which also
replaces its known weaknesses.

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

## Villages that grow with the land (#263)

The first look's villages read as drawn with a ruler: straight main streets
from the green to the gates, plots only along them, the same plot everywhere,
a faceted green, pale aprons round the houses, and streets into ponds. #263
refines levels 2 to 4 on the same rule system: every change is
`SettlementRules` data and the levels that read it, and each level still only
refines its parent.

### What each level does now

1. **Region.** Unchanged, but for the gates: a road's gate is the point of
   the outline towards the neighbour, or the nearest dry one within 40° where
   that lies in water (`region::dry_edge`), so no street or road ends in a
   pond. A road's route tolls water deeper than a ford (0.6 m) more and is
   simplified (below), its cost otherwise as before.
2. **Settlement.**
   - **The green follows the ground** (`GreenRules`): its outline is the low
     terms of a Fourier series, `r(θ) = R (1 + a cos 2θ + b sin 2θ + c cos 3θ
     + d sin 3θ)`, stretched along the level line of the slope at its centre
     (12 % of its radius on flat ground, 30 % from a slope of 8 %) and rounded
     by two small drawn lobes. The lane round it follows the outline in 64
     points. The lawn rule tends it by the same outline (`TendedArea::lobes`).
   - **Main streets bend with the ground.** Each runs from the green's lane
     to its gate as the same weighted anisotropic shortest path the roads take
     (Galin et al. 2010; Emilien et al. 2012 lay their villages' streets with
     it), on a 5 m lattice in a corridor of a fifth of its length (10–24 m
     each side), with two parts of Galin et al.'s cost the roads leave out:
     **curvature** (12 m a radian², so a street sweeps round a rise instead
     of following every ripple) and the ground's height **averaged over 2.5 m**
     round each node (`PathRules::relief`), so it follows the land's form.
     The lattice's steps are simplified (Ramer–Douglas–Peucker, 2 m) and the
     route rounded by three passes of Chaikin's corner cutting. Spurs, where a
     village has fewer roads than the rules' streets, run the same way to a
     dry point of the outline.
   - **Back lanes** (`LaneRules`). Between every two neighbouring main
     streets, out from the green, a lane runs every 50–60 m (drawn) where the
     land between the two streets' frontage plots is at least 16 m deep at
     that distance: from a point of one street, round the green through
     waypoints no more than 0.6 rad apart that wander ±5 m, to the other
     street, routed leg by leg like the streets. A waypoint in a pond moves
     out or in, up to 24 m; a lane that could only cross deep water is not
     laid. Up to two lanes a gap in a village (85 % of the gaps with room), one
     in a hamlet (half of them). This is how Emilien et al.'s secondary roads
     fill a village between its main roads.
3. **Blocks and plots.** A block is one side of one way: the green's lane
   (its outer side), a main street or a lane, in that order of priority. Its
   frontage is cut along the way into plots, each a size drawn from the rules'
   mix (`PlotSize`): cottages 10–13 m wide and 18–26 m deep (40 %), houses
   13–18 × 22–30 m (35 %) and farmsteads 19–26 × 28–38 m (25 %). This is the
   straight-skeleton subdivision of Vanegas et al. (*Procedural Generation of
   Parcels in Urban Modeling*, 2012): the strip of a block along one street,
   split across its frontage, each parcel kept as its oriented bounding box
   (the plot's `Rect`). The plot's front is the chord of the way it spans,
   kept back by as much as the way bends towards it (at most 2.5 m; more and
   it does not open on the street). It is as deep as drawn, else shallower
   by 2 m at a time down to 16 m where it would cross a way or a plot kept
   before it, stand in water, rise more than 3.5 m or leave the outline;
   where even the shallowest does not fit (a junction, a pond's edge), the
   next is tried 3 m further along. Widths and depths therefore vary within
   every block, and the lanes' blocks fill the land between the main streets.
4. **Plot uses.** As before, but a house that cannot stand at the front of its
   plot (a foundation over 1.3 m or more than the kit's four treads) may stand
   up to 6 m further back, its door still in the plot's front half: the
   flattest footing of nine wins. Setbacks vary with the ground.
5. **Placements.** The house rule lays a trodden **path** 1.4 m wide from
   the door steps to the street or the farm's gate
   (`Placement::House { path }`). A house's ground is bare only under it, from
   0.4–1.2 m inside its walls (`HOUSE_SKIRT`), and the grass keeps off its
   footprint and 0.2 m round it (`BuildingPlacement::grass_clearing`, which
   the native viewer and the wasm adapter both pass the grass): the rest of
   its clearing is its garden's lawn. The scenery still keeps off the whole
   clearing. Where ground is bare (a road's verge, a path), it takes the
   road's trodden-earth colour in full from half bare, so the grass thins out
   onto earth, not onto pale grass-coloured ground.

**Fords.** A way's route tolls water (120 m a node) and more where it is
deeper than a ford (0.6 m; 2000 m a node for streets and lanes, 300 m for
roads), so streets keep out of ponds and cross streams where they are
shallow. Every way records the stretches where it is under water
(`Way::fords`), and the ground draws a ford: the way's tint and gravel on the
bed under the water (`ChunkSnapshot::bare` and `ground` there, natively and in
both browser lanes), and the map draws the way across the water. In the
3.2 km round the spawn no street or lane is under water; four road crossings
of the river are 13–31 m long and about 1.6 m deep, deeper than a ford. They
are drawn as fords until a bridge kit exists (asset-tooling#1181); no
placeholder is drawn.

References ([techniques](techniques.md#settlements)): Galin et al.,
*Procedural Generation of Roads* (2010) for the streets' and lanes' cost,
curvature included; Emilien et al., *Procedural Generation of Villages on
Arbitrary Terrains* (2012) for streets and secondary roads laid by that cost;
Vanegas et al., *Procedural Generation of Parcels in Urban Modeling* (2012)
for the plots; Douglas and Peucker (1973) and Chaikin (1974) for the routes'
simplification and rounding.

**How to extend.** A new kind of street or lane is a `PathRules` value; a new
village shape is a `KindRules` entry (its green, lanes and plot mix); a new
size of plot is a `PlotSize` in a kind's mix; a crossing becomes a bridge where
a way's `fords` are deeper than its `ford_depth`, once a kit exists, as a
placement rule on those spans. The same cut (`layout::cut`) serves any way: a
later kind of way (a footpath, a town's avenue) gets blocks and plots by
being one of the settlement's `streets`.

### Streaming

Unchanged: the plan is a pure function of the world and the rules, a chunk
gathers its plan and a 24 m margin, and roads, plots, the green, the paths
and the fords agree across chunk borders at every level of detail
(`roads_plots_and_gardens_agree_across_chunk_borders_at_every_level_of_detail`,
`a_vertex_the_levels_share_is_alike_at_each`). A plan's area now reaches the
deepest plot (38 m) twice beyond the outline. Streets, lanes and plots read
the world's own seeds, the houses the final surface, so `SETTLEMENT_REACH`
stands.

### Tests

New invariants (`settlements/tests.rs`):

- `main_streets_bend_where_the_ground_slopes`: of the main streets whose
  straight line climbs (root mean squared grade from 4 %, read as the route
  reads the ground), nine in ten leave it by more than 2 m and three in four
  climb less than it.
- `the_blocks_between_the_streets_hold_plots`: every village has at least six
  plots on its back lanes, and plots or ways cover more than half of its dry,
  gentle ground between the green's lane and the outline (60–76 % in the
  region).
- `plot_sizes_vary_within_blocks`: in four of five blocks of four plots or
  more, widths and depths each vary by 3 m or more, and the region holds at
  least 40 each of narrow, wide, shallow and deep plots.
- `no_way_crosses_water_without_a_ford`: every metre of every road, street
  and lane under water lies in one of its fords; a street's or lane's fords
  are shallow enough to wade, and streets are under 1 % wet.
- `fords_are_drawn_on_the_bed`, `the_green_is_smooth_and_follows_the_ground`,
  `house_clearings_blend_into_the_lawn`.

### Stills

The region round the spawn, 3.2 km across, north up, `main` and after
(`settlement_map OUT.png --extent 1600 --metres-per-pixel 4`):

![The region, main and after](images/settlements-263-region.jpg)

The village at (289, −464): the map at 1 m a pixel (`--centre 289,-464
--extent 180 --metres-per-pixel 1`) and natively from 50 m up (`--view
289,-405,-90,-50,50`), `main` and after.

![The village from above, main and after](images/settlements-263-village-above.jpg)

Walking in along the west street: native, WebGPU and WebGL 2. The west
street moved, and #261's spot (185.3, −427.4) is now in a house; after, the
walk-in is 20 m inside the same gate (`--view 176.8,-414.1,1.3,-4`;
`settlement_map` prints such a view for every main street).

![Walking in, main and after](images/settlements-263-walk-in.jpg)

### Digests and counts

The same-seed digests change by design: streets, lanes, plots, houses,
hedges, the paths and the fords move. River route, `main` → after (`main`'s
are #261's):

| | `main` | After |
| --- | --- | --- |
| Snapshot digest | `51bd2fb2b203b5d5` | `40ffa9a55dbc2a68` |
| Collision digest | `90a93f63d8c02c5b` | `2423a62b7d7a1d04` |
| Trees / shrubs / rocks along the route | 10 306 / 8 088 / 4 405 | 10 193 / 8 945 / 4 353 |
| Building collision triangles (near field, 85 chunks) | 3 048 | 8 004 |

In the 3.2 km round the spawn, the same 13 villages hold 923 plots and 425
houses (466 and 197 before), the six hamlets 74 and 26 (66 and 18). More
hedges line the new plots, and trees and rocks give way to them. The scene
acceptance fixture's `house` view moved to another village house, at
(−218.4, −184.7) (`crates/worldgen-core/fixtures/acceptance-green-hills.json`);
its other views are unchanged.

### Cost

**Generation.** `chunk_stages` (49 chunks, one thread, three repeats, warm;
`--centre` picks the ring): round the origin, resolution 32 / 16 / 8 stay at
8.7 / 4.2 / 3.0 ms a chunk. Round the village at (289, −464) they go from
10.1 / 4.3 / 2.8 to 12.8 / 5.0 / 3.1 ms: twice the plots and houses, each
vertex's distance to more ways and plots. Along the river route the native
pool's median generation went from 3.6 to 3.8 ms a chunk (fastest of two
rounds). A village's plan, paid once by the first chunk that asks, went from
24–33 ms to 115–160 ms (its streets' and lanes' routes, plots and houses).

**Frames, native.** High, 1280 × 720, RTX 3060 Ti (NVIDIA 595.112.07),
2026-12-19: `main` and after alternated twice under the GPU timing lease;
fastest GPU median (120 frames a view) of each side, ± half the spread over the
rounds. **Contaminated**: Brave's GPU process, Nautilus and Resources held GPU
contexts before and after the runs. The walk-in is the new one
(`--view 176.8,-414.1,1.3,-4`) on both sides.

| View | `main` GPU (ms) | After GPU (ms) |
| --- | ---: | ---: |
| `water` | 3.92 ± 0.03 | 3.98 ± 0.01 |
| `grass` | 3.77 ± 0.02 | 3.88 ± 0.01 |
| `rock` | 4.17 ± 0.02 | 4.23 ± 0.00 |
| `house` | 3.85 ± 0.02 | 3.92 ± 0.04 |
| `landscape` | 3.64 ± 0.01 | 3.69 ± 0.00 |
| The village walk-in (`view`) | 4.09 ± 0.01 | 3.75 ± 0.00 |
| Route median | 5.33 ± 0.08 | 5.10 ± 0.13 |

At the walk-in, 4 292 instances are in view after against 2 677 (houses and
hedges of the whole village), yet the frame is cheaper: `main`'s camera there
looks past its straight street into trees, which after stand off the plots
(the lit pass 2.15 → 1.72 ms; the grass pass 0.41 → 0.52 ms for the lawns).
Elsewhere the views are within 0.11 ms.

**Frames, browser.** Chromium 161 (`river-route.py --view
176.8,-414.1,1.3,-4`, 1920 × 1080, quality medium, the page's defaults),
`main` and after alternated twice under the lease; WebGPU's GPU time and
WebGL 2's wall time per frame (medians of 120 frames), fastest of each side ±
half the spread. Contaminated as above. No page errors in any run.

| View | WebGPU `main` → after (ms) | WebGL 2 `main` → after (ms) |
| --- | ---: | ---: |
| `water` | 6.95 ± 0.02 → 6.99 ± 0.00 | 12.3 ± 0.9 → 12.8 ± 0.5 |
| `grass` | 6.41 ± 0.01 → 6.51 ± 0.02 | 11.6 ± 0.2 → 11.7 ± 0.6 |
| `rock` | 6.58 ± 0.02 → 6.46 ± 0.09 | 13.0 ± 0.5 → 13.2 ± 0.0 |
| `house` | 5.98 ± 0.00 → 6.30 ± 0.01 | 13.2 ± 0.4 → 13.9 ± 0.6 |
| `landscape` | 5.99 ± 0.00 → 6.02 ± 0.07 | 13.4 ± 0.0 → 13.8 ± 0.6 |
| The village walk-in (`view`) | 6.00 ± 0.00 → 5.46 ± 0.01 | 13.8 ± 0.2 → 12.3 ± 0.8 |
| Flight interval p50 | 5.10 ± 0.00 → 4.90 ± 0.05 | 8.3 ± 0.1 → 8.7 ± 1.0 |

The browser lanes follow the native viewer: the walk-in is cheaper by 0.5 ms
on WebGPU and 1.5 ms of wall time on WebGL 2, `house` dearer by 0.3 and
0.7 ms (a denser village round the house), the rest within WebGL 2's spread
between rounds.

## Known weaknesses

- **Outlines on the ground lattice.** The plan's green, lanes and paths are
  smooth, but the ground's layers (colour, gravel, bare, tended) are per
  lattice vertex, 2 m apart near the eye: from above, the green's lane and the
  streets' edges show the lattice's steps.
- **A faint ring round houses.** The grass's coverage is per lattice vertex
  too: the lawn thins within about a metre of the walls, a little lighter than
  the lawn beyond. No pale apron remains.
- **Bridges.** Four road crossings of the river are deeper than a ford and
  drawn as fords until asset-tooling#1181's bridge kit exists.
- **Lanes about the green.** The lanes run round the green, so where every gap
  takes one at a similar distance the village shows rings; the drawn spacing,
  the wander and the gaps without a lane break them up, not always.
- **Plots are rectangles.** Each plot is its oriented bounding box: on the
  outside of a bend, wedges of lawn are left between neighbours.
- **Houses on steep plots.** Where the kit's four treads and a 1.3 m
  foundation cannot reach the ground, a plot stays a garden; about half the
  plots have a house.
- **Plan cost.** A village's plan costs 115–160 ms the first time a chunk near
  it asks (was 24–33 ms): its streets' and lanes' routes, twice the plots and
  houses. It is paid once, on a worker, and kept.
- **Roads beyond the ring.** The far terrain carries no roads, and on the
  coarsest ring (8 m lattice) a 4–5 m road can break into dashes.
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
