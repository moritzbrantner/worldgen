# Settlements

Owner direction from the grill of 2026-12-18/19 (step 4 of the grass plan:
[grass lab](grass-lab.md), worldgen#254, #255). The first milestone is
implemented ([First look (#259)](#first-look-259)), its villages grow with
the land ([#263](#villages-that-grow-with-the-land-263)), and their ways have
kinds and smooth surfaces of their own over denser cores
([#266](#way-kinds-smooth-roads-and-denser-cores-266)), and their plots have
uses, contents and boundaries by rule, along cobbled streets that read as
stone ([#268](#plot-contents-and-readable-cobbled-streets-268)). The rest is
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
4. Later: footpaths and fields round villages (orchards and pastures on
   the village plots came with #268).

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
(`settlements/rules.rs`): plain Rust structures. They read and write JSON as well (#292): a
[Studio producer](studio-producer.md#settlement-rules) request may override them. The page and the
native viewer always use the Rust default.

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

This section records #263 as merged. Its back lanes, plot mix and plot uses,
and the roads' and streets' look on the ground, were refined by
[#266](#way-kinds-smooth-roads-and-denser-cores-266).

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

## Way kinds, smooth roads and denser cores (#266)

#265's stills showed four things. Every way was the same gravel. The lanes
round the green read as rings. Hedged, empty gardens ruled the 3D view, about
half of them on steep ground. And the roads were painted onto the 2 m ground
lattice: lumpy in the walk-in, jagged at the edges from above. #266 tackles
them on the same rule system. Way kinds are `SettlementRules` data chosen by
level and era. Each way draws its own smooth surface over levelled ground.
Lanes run only where a block is too deep to reach. Village cores are denser.

### Way kinds as rule data

A way's kind follows from its level in the hierarchy (`WayLevel`: road,
street, lane), the settlement's size (for a road, the lesser of its two ends')
and the era. `SettlementRules::ways` lists `WayKindRule`s, and
`SettlementRules::way_style` draws between the rules that match by their
shares. There is no module per kind. A `WayStyle` holds the kind's width,
its surface by how far out it runs (`surfaces`), its profile across it (its
whole width, or a grass track's two ruts), and how far its edge blends into
the ground.

| Level | Settlement | Kind | Width | Surface | Profile |
| --- | --- | --- | ---: | --- | --- |
| Road | both villages | gravel road | 4.0 m | gravel | whole width |
| Road | to or between hamlets | dirt road | 3.4 m | trodden earth | whole width |
| Street (and the green's lane) | village | main street | 5.0 m | cobbles within 42 % of the outline, gravel beyond | whole width |
| Street | hamlet | main street | 4.0 m | trodden earth | whole width |
| Lane | village | grass track (65 %) or footpath (35 %) | 3.0 / 1.8 m | trodden earth | two 0.55 m ruts 1.5 m apart / whole width |
| Lane | hamlet | grass track | 3.0 m | trodden earth | two ruts |

Each way records its surfaces along it (`Way::surfaces`), sampled every metre
by how far out it runs. A village street "cobbled through the core, falling
back to gravel towards the edge" is `COBBLED_CORE`: cobble within 42 % of the
outline's radius, then gravel. The ribbon cross-fades one surface into the next
over 5 m. The cobbles are the terrain set's `cobble` layer (asset-tooling#1184,
Poly Haven's `cobblestone_floor_05`, a structured layer laid as a Voronoi bond,
untiled by hex as the set declares). The layer was published while this change
was under way; the village streets switched to it in one line of rule data. A
surface the rules draw without its layer in the set is an error (#194), never a
stand-in. The set's `setts` layer is there for towns' streets, a further
`WayKindRule` of a later era, like asphalt with kerbs.

### Smooth roads

**A surface of its own.** Each way is drawn as a ribbon along its centre line,
as Unreal's landscape splines, EasyRoads3D and Cities: Skylines' road segments
draw roads (`settlements::ribbons`, per chunk):

- one strip for a whole-width way, two for a grass track's ruts;
- a row every lattice step along it (1–2 m), four columns across: its edge
  fades from full to none over its `edge` either side;
- its ends fade over 1.2 m, and one surface fades into the next;
- UVs in metres, u across and v along it, with tangents along u.

The ribbon is cut along the chunk's drawn triangles: cell by cell, each cell
split on its b–c diagonal as the chunk's indices are. Every piece therefore lies
in one ground triangle's plane, its normals blended from the ground's, at every
level of detail. It is cut at the chunk's border, so neighbours never draw it
twice. It floats `ribbon_lift` above the ground (0.04 m on the 2 m lattice,
0.12 m on the 8 m one), fades out onto wet banks, and is not drawn under water,
where a ford stays the bed's gravel (#263).

`ChunkSnapshot::ways` holds one `WayMesh` per surface. The native viewer turns
them into meshes with `worldgen_scene::ways::way_meshes`. The browser's
generation worker hands them over packed (`pack_ways`, 14 floats a vertex) to
`Payload::with_ways`, which unpacks them the same way. Both browser lanes and
the native viewer draw them from one composition: `worldgen-scene`'s ways layer
(`WayLayer`). It has one material per surface: a layered surface of the terrain
set's layer for it (gravel, `path` for trodden earth, mud), from the textured
ground's own texture arrays, blended over the ground by the vertex coverage,
casting no shadow. The page's TypeScript only passes the arrays on.

**What render-engine draws.** It blends a layered surface over the ground by
vertex alpha, natively, on WebGPU and through three-lighting's mirror on
WebGL 2, so the edge blend needed nothing new. Conforming to the ground is
worldgen's cut. Two things are missing, each with a marked bridge:

- layered surfaces read at the mesh's UVs (render-engine#597): until then the
  layers are mapped in the world;
- a depth bias for decals (render-engine#598): until then the ribbon is
  lifted.

**Levelled ground.** As Galin et al. (2010) level the terrain under their
roads, each way is levelled across its profile:

- `Way::heights`: every metre, the land's height along its middle on the final
  surface, averaged twice over 5 m either side, within 0.8 m of the land;
- `Way::falls`: the land's crossfall between its edges, smoothed the same way
  and kept up to 10 %, so a track on a gentle side slope leans with it rather
  than cutting banks;
- across its width the ground takes that height, and eases back into the land
  over a 1 m shoulder, inside the plots' verge, so a plot's ground and its
  house's footing are the land's;
- where ways meet, their heights are averaged by weight;
- nothing is levelled under water or within a metre above a bank.

`SettlementPlan::levelled` gives the height. The chunk's lattice
(`levelled_ground`, normals by differences) and the far terrain's seams take it.
The collision heightfield is built from the chunk's positions
(`terrainHeightfield.ts`, the physics probe), so collision stays the
terrain's and takes the levelled ground with it; nothing snaps to a height.

**The ground under them.** On dry ground the ribbon draws the way's surface.
The ground under it is bare in full only well inside the edge (0.6 m, less on
a narrow strip; `way_verge`), and the grass grows from 0.5 m beyond it, under
the ribbon's fading fringe. The wide pale verges of #265 are gone. A grass
track keeps its grass between the ruts. Hedges and scenery still keep the
whole width and 1.2 m clear (`way_share`).

**The map and the far terrain.** The map colours each way by its surface
(`map::way_color`), and a grass track's middle as track grass. The far terrain
tints its vertices within 480 m of the eye (`FAR_WAYS`) by how much of the
ground round each vertex a way covers; its seams are the chunks' own levelled,
worn vertices. A way is drawn as a ribbon at every level of detail, so the
coarse ring's dashes are gone.

### Fewer, narrower lanes

`LaneRules` is a room, a share, a most and a wander now. In each gap between
two neighbouring main streets the rule lays the fewest lanes, at most the
rules' most (one in a village, one in a hamlet). That is as many as leave no
land between the streets' frontage plots deeper than the room (24 m in a
village, 30 m in a hamlet) out to the outline. Each lane runs along a line
splitting the gap evenly:

- it starts on the green's lane where the land beside the line opens within
  12 m of it, else it forks off the nearer street where it opens;
- it runs out to the outline through waypoints every 40 m or so, wandering
  ±4 m, and ends short of a pond;
- it is laid only where most of its line is dry and rises across a plot's depth
  no more than a plot may; otherwise the land stays meadow, which needs no lane.

So lanes never ring the green. 65 % of a village's lanes are grass tracks.

### Denser cores

- **Narrow frontages by the green.** A plot size's share varies with how far
  out the plot lies (`PlotSize::share`, by the green and at the outline).
  Cottages of 9.5–12.5 m make up 65 % of the plots by the green and 30 % at
  the outline; farmsteads 5 % and 32 %.
- **Houses at the street.** The house rule's setback runs from 0.4 m by the
  green to 1.5 m at the outline (`Placement::House { setback }`). The share of
  plots with a house runs from 0.97 to 0.75 in a village.
- **Meadow, not hedged empty gardens.** A plot without a house is a tended,
  hedged garden by the rules' `garden_share` (half by the green, a tenth at
  the outline). Otherwise it is meadow (`PlotUse::Meadow`): neither hedged nor
  mown. So is every plot too steep for a house. Orchards and pastures take
  meadow plots later (milestone 4).
- **Hedges by how a plot opens** (`Opening`). Gardens are hedged all round.
  Lone farms are hedged all round, open at their gate. A village house's plot
  is hedged at its back only, so a street's houses read as a row, not as
  allotments.

In the 3.2 km round the spawn, the 14 villages hold 731 plots and 473 houses
(1 000 and 463 before), the six hamlets 76 and 34 (74 and 26). The villages'
plots without a house, the greens aside, drop from 523 to 244, and 220 of those
are meadow.

**How to extend.** A new kind of way is a `WayKindRule`: a level, an era, a
settlement size and a `WayStyle`. A new surface is a `WaySurface`
(`WaySurface::layer` names its terrain set layer), and the ways layer draws
it once the set has it. A new use of a plot is a `PlotUse` and the placement
rules that name it.

### Streaming

Unchanged in kind. The levelled heights and the ribbons are pure functions of
the chunk and its plan. They agree across chunk borders and between levels
of detail, the heights and normals now included
(`roads_plots_and_gardens_agree_across_chunk_borders_at_every_level_of_detail`,
`a_vertex_the_levels_share_is_alike_at_each`). A way's levelled heights read
the final surface within 10 m along it, so an edit to an area's seeds reaches
the scenery no farther than before (`SETTLEMENT_REACH`).

### Tests

New invariants (`settlements/tests.rs`, `far/tests.rs`):

- `way_kinds_follow_the_hierarchy`: gravel roads between villages and dirt
  roads to hamlets; the streets' width and surface from the rules; lanes
  narrower than streets, more grass tracks than footpaths; every village
  street's surface by how far out it runs, cobbles in the core and gravel
  beyond, the green's lane cobbled whole.
- `lanes_reach_into_deep_land_and_never_ring_the_green`: each lane starts on
  a street or the green's lane, runs outwards by most of its length, and
  turns no more than a quarter turn about the green.
- `village_cores_are_denser_than_their_edges`: narrower plots, more houses
  and houses nearer the street within 40 % of the outline than beyond 70 %;
  fewer than 40 % of the plots without a house, most of those meadow; meadow
  neither hedged nor mown.
- `the_ground_is_levelled_under_the_ways_and_collides_so`: every lattice
  vertex on a way takes the levelled height at every level of detail, and the
  streets' levelled heights bend less than a third as much as the land.
- `way_surfaces_lie_on_the_drawn_ground_within_their_chunk`: every ribbon
  vertex `ribbon_lift` above the drawn triangles and inside its chunk, facing
  up, the same ground covered at each level of detail (within 2 %), and the
  same chunk the same ribbons.
- `way_meshes_pack_and_unpack_for_the_browser`,
  `the_map_and_the_far_terrain_show_the_ways`,
  `far_vertices_on_the_ways_take_their_colour`, and in `worldgen-scene`
  `a_chunk_draws_its_ways_with_their_surfaces_materials`.

Changed by design: lanes front at least one plot each, and plots or ways cover
more than 40 % of a village's dry, gentle ground (45–63 %; was more than half
with the ring lanes); fewer deep plots; two in three houses on a foundation
under a metre (was seven in ten: more of the outer plots have houses).

### Stills

The region round the spawn, 3.2 km across, north up, `main` and after
(`settlement_map OUT.png --extent 1600 --metres-per-pixel 4`): gravel roads
between villages, brown dirt roads to the hamlets, and fewer, outward lanes.

![The region, main and after](images/settlements-266-region.jpg)

The village at (289, −464): the map at 1 m a pixel (`--centre 289,-464
--extent 180 --metres-per-pixel 1`) and natively from 50 m up (`--view
289,-405,-90,-50,50`), `main` and after: gravel streets and the green's lane
with soft edges, a footpath and grass tracks out into the blocks, houses
closer by the green, fewer hedges.

![The village from above, main and after](images/settlements-266-village-above.jpg)

Walking in along the west street (`--view 176.8,-414.1,1.3,-4`), `main` and
after: native, WebGPU and WebGL 2. The street is levelled and smooth, its
gravel its own surface with a soft edge.

![Walking in, main and after](images/settlements-266-walk-in.jpg)

The back lanes up close, natively: a grass track's two ruts
(`--view 298.9,-500.6,-3.2,-6`) and a footpath (`--view 326.3,-447.7,105.7,-6`).
`settlement_map` prints a view along every lane.

![A grass track and a footpath](images/settlements-266-lanes.jpg)

A cobbled street by the green (`--view 318,-457,175,-8`): native, WebGPU and
WebGL 2. The cobbles give way to the gravel farther out along the street.

![A cobbled street: native, WebGPU and WebGL 2](images/settlements-266-cobbles.jpg)

### Digests and counts

The same-seed digests change by design: the ground is levelled under the
ways, lanes, plots, houses and hedges move. River route, `main` → after
(`main`'s are #265's):

| | `main` | After |
| --- | --- | --- |
| Snapshot digest | `40ffa9a55dbc2a68` | `e6c8cd6a78c8b412` |
| Collision digest | `2423a62b7d7a1d04` | `e0260fad07593a4f` |
| Trees / shrubs / rocks along the route | 10 193 / 8 945 / 4 353 | 10 262 / 6 673 / 4 373 |
| Building collision triangles (near field, 85 chunks) | 8 004 | 6 456 |

Fewer hedges (2 300 fewer shrubs) and fewer, narrower lanes. The near field
round the route holds fewer houses, the region more. The scene acceptance
fixture's `house` view moved to a village house at (−272.3, −165.9)
(`crates/worldgen-core/fixtures/acceptance-green-hills.json`); its other views
are unchanged.

### Cost

**Generation.** `chunk_stages` (49 chunks, one thread, three repeats, warm,
fastest of two rounds): round the origin, resolution 32 / 16 / 8 stay at
8.7 / 4.2 / 3.0 ms a chunk. Round the village at (289, −464) they go from
12.7 / 5.0 / 3.0 to 12.6 / 4.5 / 3.0 ms. The ribbons and the levelling cost
about what the fewer plots save. A village's plan, paid once, goes from
133–160 ms to 127–138 ms (three villages, `settlement_map`): fewer lanes to
route. Along the river route the native pool's median generation went from
3.8 to 3.6 ms a chunk.

The frames below were timed before the cobble layer was published, with the
villages' cores in gravel. Cobbles are one more layered material of the same
kind, one layer and untiled, so they were not timed again. The digests and
stills are the cobbled ones; the surfaces are presentation and outside the
digests.

**Frames, native.** High, 1280 × 720, RTX 3060 Ti (NVIDIA 595.112.07),
2026-12-19. `main` and after alternated twice under the GPU timing lease.
Each figure is the fastest GPU median (120 frames a view) of its side, ± half
the spread over the rounds. **Contaminated**: Brave's GPU process, Nautilus
and Resources held GPU contexts before, during and after the runs.

| View | `main` GPU (ms) | After GPU (ms) |
| --- | ---: | ---: |
| `water` | 3.94 ± 0.01 | 3.97 ± 0.03 |
| `grass` | 3.86 ± 0.00 | 3.71 ± 0.00 |
| `rock` | 4.20 ± 0.01 | 4.19 ± 0.02 |
| `house` | 3.92 ± 0.04 | 3.54 ± 0.01 |
| `landscape` | 3.69 ± 0.00 | 3.68 ± 0.00 |
| The village walk-in (`view`) | 3.73 ± 0.00 | 2.94 ± 0.00 |
| Route median | 5.37 ± 0.08 | 5.50 ± 0.02 |

At the walk-in, 3 786 instances are in view after against 4 292 (fewer
hedges). The lit pass goes from 1.71 to 1.36 ms and the grass pass from 0.52
to 0.39 ms. The ways' ribbons cost 0.11 ms in the transparent pass. The
`house` view, among fewer hedges, is 0.4 ms cheaper; the route's median is
0.13 ms dearer, within twice its spread. The far terrain's first build lays
out the plans within 480 m and goes from 8 to 138 ms, once.

**Frames, browser.** Chromium 160 (`river-route.py --view
176.8,-414.1,1.3,-4`, 1920 × 1080, quality medium, the page's defaults).
`main` and after alternated twice under the lease. The figures are WebGPU's
GPU time and WebGL 2's wall time per frame (medians of 120 frames), fastest of
each side ± half the spread. **Contaminated** as above, and a `video-to-3d`
process held the GPU before the first run. No page errors in any run.

| View | WebGPU `main` → after (ms) | WebGL 2 `main` → after (ms) |
| --- | ---: | ---: |
| `water` | 6.99 ± 0.02 → 6.94 ± 0.02 | 11.5 ± 0.9 → 11.6 ± 0.0 |
| `grass` | 6.49 ± 0.02 → 6.39 ± 0.01 | 10.4 ± 0.5 → 10.3 ± 0.2 |
| `rock` | 6.65 ± 0.00 → 6.73 ± 0.02 | 12.0 ± 1.1 → 12.0 ± 0.0 |
| `house` | 6.33 ± 0.01 → 5.43 ± 0.15 | 12.1 ± 1.5 → 10.6 ± 0.1 |
| `landscape` | 6.05 ± 0.01 → 6.04 ± 0.07 | 12.4 ± 1.1 → 12.1 ± 0.0 |
| The village walk-in (`view`) | 5.48 ± 0.00 → 4.92 ± 0.01 | 10.8 ± 0.2 → 9.4 ± 0.0 |
| Flight interval p50 | 5.00 ± 0.00 → 4.70 ± 0.20 | 6.5 ± 2.1 → 6.5 ± 5.5 |

The browser lanes follow the native viewer. The walk-in is cheaper by 0.56 ms
on WebGPU and 1.4 ms of wall time on WebGL 2, and `house` by 0.9 and 1.5 ms,
among fewer hedges. The rest is within the spread between rounds. The far
terrain's first build goes from 7–13 to 74–115 ms, once.

## Plot contents and readable cobbled streets (#268)

#267's villages were empty: houses stood in open meadow like a park. Their
cobbled streets read as dark brown earth from the walk-in and from above, a
pale band ran along the walk-in's street, and pale patches showed round the
houses and their door paths. #268 fills the plots from the rules, top-down
from each plot's shape, and fixes the streets' look. Every change is rule data
and the levels that read it, in one new level of the plan, `settlements::plots`.

### Plot uses and their parts

- **A use for every plot** (level 4, `KindRules::vacant`). A plot with a
  house is a `House` plot. One without is a kitchen garden (`Garden`), an
  `Orchard` or a `Pasture`, by how far out it lies: kitchen gardens by the
  green (55 %, 15 % at the outline), pastures at the edge (10 % to 50 %),
  orchards between (35 %). A plot too steep for a house, or whose ground
  rises more than 2.2 m across it (`PlotRules::steep_rise`), takes only the
  steep uses: an orchard or a pasture, never empty. `Meadow` is gone.
- **Parts, front to back** (`DivisionRule`). A plot is split along its depth
  into bands, as CGA's `Subdiv` splits a lot (Müller et al. 2006). This is
  the toft and croft of the excavated medieval villages (Beresford and Hurst,
  *Deserted Medieval Villages*, 1971): the house and its garden on the
  street, the land behind for food and beasts.

  | Plot | Frontage | Bands, front to back |
  | --- | --- | --- |
  | House (cottage) | under 12.5 m | front garden to 1 m behind the house; kitchen garden |
  | House | 12.5–19 m | front garden; kitchen garden (55 % of the rest), then an orchard; or a kitchen garden alone (45 %) |
  | House (farmstead) | from 19 m | front garden; a 9 m yard, a kitchen garden (45 %) and an orchard; or a 10 m yard and a paddock (45 %) |
  | Garden, orchard, pasture, green | any | one part of its use |

  A band shallower than 4 m joins the one before it (`PlotRules::least_part`),
  so no slivers are left. The parts tile the plot exactly
  (`every_plot_has_a_use_with_contents`).

### Contents, part by part

The placement rules name parts (`Context::InPart`). Each part is filled with
points first (trees, then pieces), then ground that keeps clear of them:

| Part | Contents | Drawn now with |
| --- | --- | --- |
| Front garden | mown lawn, flowers grown on it (`Placement::Flowers`) | the lawn grass; the meadow's flower clusters (`ChunkSnapshot::flowers`) |
| Kitchen garden | a 0.9 m path down its middle, through a back gate when it is the plot's last part; dug beds 1.3 m deep, 0.6 m apart, either side of it (`Placement::Beds`); crops every 0.45 m on the beds; a broadleaf tree in a back corner of one in three; a water butt by the house of some | path and beds as ground (trodden earth, the set's `mud` for dug soil); the tree from `greyhaven-trees`; crops and butt wait for the garden kit |
| Orchard | fruit trees in a quincunx aligned with the plot, 6 × 6.5 m (`Placement::Trees`), apple, pear and plum, young and grown; mown under them | the lawn grass; the fruit trees wait for the garden kit |
| Yard | packed earth (`Placement::Ground`); a woodpile and chopping block against the house's back wall, a handcart in a corner, a trough by the gate of some; a broadleaf tree in one in three | earth as ground; the pieces wait for the garden kit |
| Pasture | grazed meadow, not mown; a trough by its gate; a haystack in a corner of some; one or two shade trees | the meadow grass; the trees from `greyhaven-trees`; trough and haystack wait for the garden kit |
| Green | mown lawn | the lawn grass |

In the 3.2 km round the spawn the plan holds 610 front gardens, 547 kitchen
gardens, 208 orchards, 41 yards, 137 pastures and 20 greens, with 3 338 beds,
871 fruit trees and 273 garden trees.

The paths, beds and yards are the settlement's ground (`Settlement::grounds`).
They are `Way`s of their own kinds (`WayKind::Path`, `Patch`), drawn as the
ways' ribbons are, on the drawn triangles and cut at the chunk's border
([#266](#way-kinds-smooth-roads-and-denser-cores-266)). They are never levelled
and never keep scenery off. A patch ends as crisply as its edge, and a bed is
bare to its edge (`PATCH_VERGE`). On the 2 m lattice the walks between the
beds are dug soil too, so a kitchen garden reads as dug ground in rows. A
path is bare under its middle only (`PATH_VERGE`) and the lawn grows to its
edge. The door's path is one of them now, not a stripe of bare lattice. The
garden trees are scenery trees, owned by the chunk holding the trunk and
listed by the neighbours their crowns reach
(`garden_trees_are_in_exactly_one_chunk_at_every_level_of_detail`). The
forest floor (ferns, litter, dead wood) no longer lies on mown or bare ground
(`worldgen_forest::Ground::kept`).

**Flowers on the lawn.** A front garden is mown; the meadow blooms nothing
wild on a lawn (#255). The flowers rule lays a layer of its own,
`ChunkSnapshot::flowers` (the front gardens as tended areas,
fading over 0.8 m). The meadow blooms there whatever the mowing, in clumps
2.5 m across (`worldgen_meadow::bloom`). It reaches the native viewer and both
browser lanes through the same generation path as `tended`, with no per-lane
code. Untended front gardens were tried first: on the drylands the villages
stand on, the wild sward is sparse and pale, and the houses stood in pale
patches.

### Boundaries: one rule over the plots' edges

Each edge of a plot is classed by what lies beyond it: a way (`Street`), a
neighbour's side (`Neighbour`, within 3.5 m), the plot behind (`Back`) or open
land (`Field`). The plot's wealth (60 % by how near the green, the rest drawn)
and the era pick the boundary from `BoundaryRule`s:

| Beyond | Houses and kitchen gardens | Orchards and pastures |
| --- | --- | --- |
| Street | dry-stone wall or wattle (wealth from 0.65), else wattle, a hedge or open | post and rail, a hedge |
| Neighbour | wattle or open: a street's houses read as a row, never hedged (#266) | post and rail, sometimes a hedge |
| Back | a hedge, or a dry-stone wall behind the better plots | the same |
| Field | a hedge or wattle | post and rail or a hedge |

Picket fences are a later era's. A shared edge is built once, by the plot cut
first (`a_shared_edge_is_bounded_once`). A gate opens where a path meets a
boundary: the door's path through the front, the kitchen garden's through the
back, a 3 m field gate into an orchard or pasture, a farm's at its gate. A
house standing at the street (its steps within 2 m of the front) leaves its
frontage open. In the region there are 1 150 hedged, 928 wattle, 536 post and
rail and 77 walled edges, with 950 gates; 848 paths leave their plots, every
one through a gate or an opening
(`boundaries_follow_plot_edges_with_gates_where_paths_cross`).

Hedges are drawn now: the boundary rule's hedged runs, a bush every 1.7 m,
0.8 m inside the edge. They replace #266's three plot hedge rules. Fences
and walls are strung by asset-tooling#1187's contract, the reference for
`fitRunEdge`, so wiring them in is data:

- pieces `village-garden.kit.<family>.<role>`, each from its pivot along +x
  (`Boundary::kit_family`);
- `n = max(1, ⌈E / (length · stretch)⌉)` segments a run of length E, each
  stretched by `E / (n · length)` (`settlements::fit_run`,
  `PlotBoundary::segments`, `boundaries_string_with_the_kits_segments`).

The fruit trees carry their kit keys (`Fruit::kit_key`).

### Cobbles that read, and the pale band and patches

- **The layer's mean colour.** The textured ground's layers are tinted to the
  vertex colours over their mean (`GroundLayers::tint`, #127), about 1.5 to 2
  times their albedo. The ways' ribbons drew their layers untinted. So every
  ribbon was half as bright as the ground round it: cobbles and gravel read
  as dark earth, and the worn ground fading out of a ribbon's edge (one pale
  `ROAD` colour for every way) read as a pale band. Each surface now has its
  colour on the ground's vertex scale (`WaySurface::color`): the set's
  `meanColor` brightened as the ground's are, the cobbles a grey stone. The
  scene tints the ribbon's layer to it (`worldgen_scene::ways::way_tint`),
  and the ground under and round a way takes the same colour, the far terrain
  too. The ribbon then fades into ground of its own colour, and the cobbled
  core reads grey against the gravel's and earth's brown from the walk-in and
  from 50 m up. render-engine's layered surfaces do not apply the layers'
  declared macro variation yet (render-engine#599).
- **The pale band along the street.** The street's levelled shoulder is 1 m
  wide on a 2 m lattice. The ground's normals were measured 0.5 m either side
  of each vertex, so they caught the shoulder as a bank of up to 38°, steeper
  than the drawn triangles (about 20°). The grass thins from 22°, so a band of
  thin grass showed the ground's colour along the street, and in front of the
  houses that stand at it. The normals are now measured a lattice step either
  side (`LEVEL_PROBE`, 2 m): the slope of the drawn triangles, the same at
  every level of detail.
- **The pale patches round houses and paths.** A house's ground is bare from
  1.4 m inside its walls (`HOUSE_SKIRT`, was 0.4 m), a lattice step in, so no
  vertex outside the walls is bare. The door's path is its own ribbon and bare
  only under its middle. Worn ground takes its wearer's colour, not the pale
  `ROAD`. The grass still thins over a lattice cell where a bed or path ends;
  exact clearings need render-engine#600.

References ([techniques](techniques.md#settlements)): Müller et al. 2006
(CGA's `Subdiv`) for the plots' parts; Beresford and Hurst 1971 for the toft
and croft; Horizon Zero Dawn's placement (GDC 2017) for contents by part and
footprint; asset-tooling#1187's run fit (`fitRunEdge`) for the boundaries; and,
for the streets, the terrain tint by a layer's mean colour that the textured
ground already uses (#127).

**How to extend.** A new use of a plot is a `PlotUse` with its
`DivisionRule`s. A new part is a `PartUse` and the placement rules naming it.
A new thing in a part is a `Placement` in a `Context::InPart` rule. A new
boundary is a `Boundary` with its kit family and the `BoundaryRule`s that
draw it, by edge, use, era and wealth. A town's era adds its own rows: picket
fences, railings, paved yards. When the garden kit is published, a layer in
`worldgen-scene` draws `Piece::FruitTree`, `Piece::Prop`, the beds' crops
(`Content::crops`) and the fenced runs (`PlotBoundary::segments`) from the
plan, and the fetch script gains the release. Nothing in the rules changes.

### Streaming

Every plot's parts, boundaries and contents are laid with its settlement, a
pure function of the world and the rules, read on the world's own seeds
(the steep rise too). So they agree whichever chunk asks
(`plans_are_deterministic_and_agree_whichever_area_asks`). The flowers layer
agrees across chunk borders at every level of detail as the tended layer does
(`roads_plots_and_gardens_agree_across_chunk_borders_at_every_level_of_detail`).
The garden trees and hedge bushes are owned by the chunk holding them.
`SETTLEMENT_REACH` stands: the contents read no surface the edit of an area's
seeds could move beyond it, and a garden tree's height is the final surface's
at its trunk, as every tree's.

### Tests

New invariants (`settlements/tests.rs`, `worldgen-meadow`, `worldgen-scene`):

- `every_plot_has_a_use_with_contents`: every plot is divided into parts that
  tile its depth, each holding what its use stands for, every content in its
  part and out of the house;
- `no_steep_plot_is_left_empty`: a plot without a house whose ground rises
  more than the rule's 2.2 m is an orchard or a pasture, with contents;
- `boundaries_follow_plot_edges_with_gates_where_paths_cross`: every run and
  gate on its plot's edge and inside it, runs and gates apart, each edge
  bounded once, every path out of a plot through a gate or an opening, every
  kind of the era drawn;
- `a_shared_edge_is_bounded_once`,
  `boundaries_string_with_the_kits_segments`,
  `garden_trees_are_in_exactly_one_chunk_at_every_level_of_detail`;
- `grown_flowers_bloom_on_the_lawn` (meadow),
  `a_way_layer_is_tinted_to_its_surface_colour_on_average` (scene).

Changed by design: the lawn rule mows parts, not plots (pastures and yards are
not mown); the hedges stand on hedged boundaries; the plots without a house
are mostly orchards and pastures; the door's path is a ribbon.

### Stills

The region round the spawn, 3.2 km across, north up, `main` and after
(`settlement_map OUT.png --extent 1600 --metres-per-pixel 4`): the plots
hold their uses now, kitchen gardens and yards brown, orchards with their
trees.

![The region, main and after](images/settlements-268-region.jpg)

The village at (289, −464): the map at 0.25 m a pixel (`--centre 289,-464
--extent 90 --metres-per-pixel 0.25`) and natively from 50 m up (`--view
289,-405,-90,-50,50`), `main` and after. On the map: the dug kitchen gardens
behind the houses with their paths, orchards' fruit trees, yards, paddocks,
garden trees and the boundaries along the plots' edges. From above: the
cobbled core grey against the gravel streets, beds behind the houses, hedges
at the plots' backs, no pale patches round the houses. The fences, walls and
fruit trees are on the map only until the garden kit is published.

![The village from above, main and after](images/settlements-268-village-above.jpg)

Walking in along the west street (`--view 176.8,-414.1,1.3,-4`), `main` and
after: native, WebGPU and WebGL 2. The pale band left of the street is gone:
the front gardens' lawn comes down to the street's verge, hedges line the
plots' backs and field edges.

![Walking in, main and after](images/settlements-268-walk-in.jpg)

A cottage's kitchen garden from behind (`--view 250.8,-430.9,-38.5,-20,5`)
and a farmstead's yard and paddock (`--view 271.1,-495.9,122.1,-22,4`),
natively, `main` and after; the kitchen garden on WebGPU and WebGL 2. The
beds lie in rows either side of the path to the back hedge, a birch in the
corner; the yard is packed earth behind the house. Crops, the woodpile, cart
and trough wait for the garden kit.

![A kitchen garden and a yard](images/settlements-268-garden.jpg)

A cobbled street by the green at walking distance (`--view 318,-457,175,-8`):
`main` and after natively, after on WebGPU and WebGL 2. The cobbles read as
grey stone and meet the lawn without a brown halo.

![A cobbled street](images/settlements-268-cobbles.jpg)

### Digests and counts

The same-seed digests change by design: garden trees and hedges move, the
ground's colours, normals, bare and tended layers change and the flowers layer
is new. The collision digest stands: the levelled heights are unchanged, and
only the normals are measured farther apart. River route, `main` → after
(`main`'s are #267's):

| | `main` | After |
| --- | --- | --- |
| Snapshot digest | `e6c8cd6a78c8b412` | `43d5bee5afcec2fd` |
| Collision digest | `e0260fad07593a4f` | `e0260fad07593a4f` |
| Trees / shrubs / rocks along the route | 10 262 / 6 673 / 4 373 | 10 305 / 7 095 / 4 373 |
| Building collision triangles (near field, 85 chunks) | 6 456 | 6 456 |

The scene acceptance fixture's `house` view sees 64 shrubs and 12 trees
round it (20 and 10 before): the hedges at the plots' backs and fields and
the garden trees (`crates/worldgen-core/fixtures/acceptance-green-hills.json`).

### Cost

**Generation.** `chunk_stages` (49 chunks, one thread, three repeats, warm,
fastest of two alternated rounds): round the origin, resolution 32 / 16 / 8
stay at 8.8 / 4.3 / 3.0 ms a chunk. Round the village at (289, −464) they go
from 13.0 / 4.6 / 3.0 to 15.6 / 5.2 / 3.1 ms: every lattice vertex in a
village asks the plots' beds and paths for its surface, and there are a few
hundred of them a village.

**Frames, native.** High, 1280 × 720, RTX 3060 Ti (NVIDIA 595.112.07),
2026-12-19. `main` and after alternated twice under the GPU timing lease.
Each figure is the fastest GPU median (120 frames a view) of its side, ± half
the spread over the rounds. **Contaminated**: Brave's GPU process, Nautilus
and ptyxis held GPU contexts before and after every run.

| View | `main` GPU (ms) | After GPU (ms) |
| --- | ---: | ---: |
| `water` | 3.94 ± 0.00 | 3.94 ± 0.05 |
| `grass` | 3.72 ± 0.01 | 3.75 ± 0.01 |
| `rock` | 4.22 ± 0.00 | 4.23 ± 0.00 |
| `house` | 3.56 ± 0.00 | 3.77 ± 0.00 |
| `landscape` | 3.69 ± 0.00 | 3.67 ± 0.01 |
| The village walk-in (`view`) | 2.95 ± 0.01 | 3.51 ± 0.01 |
| Route median | 5.37 ± 0.04 | 5.32 ± 0.02 |

At the walk-in 4 091 instances are in view after against 3 788 (the hedges at
the plots' backs and fields, the garden trees). The lit pass goes from 1.36
to 1.67 ms and the grass pass from 0.39 to 0.53 ms: the front gardens are
mown lawn now, whose blades are denser than the drylands' sparse wild grass
there. The ways' and plots' ribbons, beds and paths included, cost 0.13 ms in
the transparent pass (0.11 before). The `house` view, among more hedges, is
0.21 ms dearer; the route's median is 0.05 ms cheaper, within its spread. The
far terrain's first build goes from 138 to 144 ms, once.

**Frames, browser.** Chromium 161 (`river-route.py --view
176.8,-414.1,1.3,-4`, 1920 × 1080, quality medium, the page's defaults).
`main` and after alternated twice under the lease. The figures are WebGPU's
GPU time and WebGL 2's wall time per frame (medians of 120 frames), fastest of
each side ± half the spread. **Contaminated** as above. No page errors in any
run.

| View | WebGPU `main` → after (ms) | WebGL 2 `main` → after (ms) |
| --- | ---: | ---: |
| `water` | 6.93 ± 0.01 → 6.87 ± 0.05 | 13.3 ± 0.1 → 11.8 ± 0.9 |
| `grass` | 6.51 ± 0.00 → 6.59 ± 0.03 | 11.3 ± 1.2 → 10.6 ± 0.4 |
| `rock` | 6.72 ± 0.01 → 6.74 ± 0.02 | 13.2 ± 0.7 → 12.5 ± 0.6 |
| `house` | 5.32 ± 0.16 → 5.90 ± 0.02 | 11.8 ± 1.8 → 12.4 ± 0.5 |
| `landscape` | 6.00 ± 0.00 → 6.11 ± 0.01 | 13.5 ± 1.0 → 12.6 ± 0.2 |
| The village walk-in (`view`) | 4.91 ± 0.00 → 5.49 ± 0.01 | 11.1 ± 1.3 → 11.8 ± 0.6 |
| Flight interval p50 | 5.00 ± 0.05 → 4.80 ± 0.15 | 9.2 ± 0.2 → 9.1 ± 0.4 |

The browser lanes follow the native viewer. The walk-in is 0.58 ms dearer on
WebGPU and `house` 0.58 ms (more hedges and garden trees, the front gardens'
lawn). On WebGL 2 the walk-in's 0.7 ms is within the spread between rounds;
the other views and the flight are within it too.

## Known weaknesses

- **The garden kit is not published yet.** Fences, walls and gates, fruit
  trees, crops and yard pieces are laid in the plan and drawn on the map, but
  not in 3D until asset-tooling#1187's `village-garden` release exists
  (#268). Orchards read as mown lawn and the kitchen gardens as bare beds
  until then; hedges, garden trees, beds, paths, yards and flowers are drawn.
- **Grass on the ground lattice.** The grass's coverage is per lattice vertex,
  2 m apart near the eye. The beds are dug in full with their walks, so a
  kitchen garden is one block of soil. A path's lawn reaches its edge and
  grows a little over it, and the grass thins over a lattice cell at the
  ends of beds and paths. Exact clearings need render-engine#600 (#268).
- **No macro variation on the ways.** A ribbon's layer is tinted to its
  surface's colour on average; render-engine's layered surfaces do not vary
  it over the 9 m the set declares (render-engine#599).
- **Small parts.** A plot too shallow for a kitchen garden behind its house is
  all front garden; a lone farm's plot (its house's clearing and 3.8 m) is
  one. A farm's yard and paddock wait for larger farm plots.
- **Bridges.** Four road crossings of the river are deeper than a ford and
  drawn as fords until asset-tooling#1181's bridge kit exists.
- **Way layers mapped in the world.** render-engine's layered surfaces read
  world or object positions, not the ribbons' UVs (render-engine#597). Gravel,
  earth and the set's cobbles (a Voronoi bond) look the same either way; setts
  laid in courses across a curving town street will need the UVs, which the
  ribbons carry.
- **A lift instead of a depth bias.** Each ribbon floats 0.02 m + 0.012 × the
  lattice step above the drawn ground (0.04 m near the eye, 0.12 m on the 8 m
  ring) until render-engine has a depth bias for decals (render-engine#598).
- **Tight bends.** Where a lane bends more tightly than it is wide, the
  ribbon's inner edge folds over; the folded triangles face down and are
  dropped, so the bend's inside is drawn by its neighbours only.
- **Ruts near the eye.** A grass track's ruts are 0.55 m wide and the bare
  ground under them is per lattice vertex, so within a few metres of the eye
  the grass between them thins as well.
- **Plots are rectangles.** Each plot is its oriented bounding box: on the
  outside of a bend, wedges of lawn are left between neighbours.
- **The far terrain's ways** are a vertex tint within 480 m of the eye, where
  the far lattice is 32–64 m: a faint smeared line, no more. The first far
  build lays the plans out there (natively 8 → 138 ms, in the browser 7–13 →
  74–115 ms, once).
- **Houses are the kit's compositions**, three plans; façades split from
  massing come with asset-tooling#1179 (milestone 2).
- **Seed areas.** The coarse plan ignores area-scoped seeds, so a plot can sit
  on water an area's erosion seed made (no house is placed there).

## Open questions

- Should the same rule system also replace `ScatterWorkbench`'s data-driven
  layers for imported worlds, so both profiles share one rule system?
- Should the page and the native viewer read rules from files too? The rules are
  Rust data, and a Studio producer request overrides them as JSON (#292).
- How a settlement's era is chosen (random per settlement, by region, by size).
