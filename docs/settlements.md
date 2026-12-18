# Settlements

Owner direction from the grill of 2026-12-18/19 (step 4 of the grass plan:
[grass lab](grass-lab.md), worldgen#254, #255). Nothing here is implemented
yet unless a section says so; the issues below track the work.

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

## Open questions

- Should the same rule system also replace `ScatterWorkbench`'s data-driven
  layers for imported worlds, so both profiles share one rule system?
- How rules are written: Rust data, or files the owner can edit (a JSON or
  grammar format)?
- How a settlement's era is chosen (random per settlement, by region, by size).
