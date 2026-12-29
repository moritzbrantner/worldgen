# River surfaces and shorelines

The ordinary world's rivers and lakes on render-engine's water (#124): a
continuous waterline, flow and foam derived from the canonical hydrology, wet
banks and exposed gravel, and the engine's water effects and reflections.
The river and geological valley share a downhill profile along increasing z.
Long pools alternate with steeper reaches. The profile compresses distance
far from the origin to bound elevation. It approximates river flow with a
graded surface and animated current. It does not simulate discharge or floods.

In the ordinary world the outer bank rises in two ledges where the river
bows away from the chord between points 24 m upstream and downstream.
A straighter reach has lower banks. The inner bank stays accessible.
Bank gravel, alder habitat, understory and canopy clearance use distance to
the local shore. Low ground far from water can support soil and trees. The
heightfield, collision and water all sample this profile in world space.
The interior of a lake stays level and its basin stays clear of the river.

## Check a standing lake

On the ordinary `green hills` world, open `?view=203.5,120,180,-41` for the
east bank. Look for gravel visible through the shallows and a continuous
transition to dry ground. Also check `?view=-279.5,266,0,-41` on the west
side of a different lake.

Regional lakes use one contour for the wet mask, ground materials and
terrain height. Small coves cut up to two metres into the reserved radius.
Across the beach the ground rises about 14 cm per metre, crossing lake
level at the contour. Where the land slopes away, the raised bank extends
14 m before blending back into the hillside. This covers the diagonal of
an 8 m terrain cell plus the cove inset. The grade fades out near the
reserved river corridor. The geological valley has its own profile.

When changing the contour or the coarsest grid, run
`cargo test -p worldgen-core lake_edges` for wet and dry cross sections and
`cargo test -p worldgen-core shore_triangles` for the generated water mesh.
Check the ground under the outer vertices even when the lake interior
looks level. A low dry vertex can pull a whole triangle down the bank.

## Follow the whole river

For the default `green hills` seed, use these native `--view` arguments or
the same numbers in the browser's `?view=` parameter.

| View | x, z, yaw, pitch, height above ground |
| --- | --- |
| Headwater pool | `-66,-1328,89,-36,38` |
| Riffle | `103,21,65,-10,5` |
| Cliff on the outer bend | `99,89,61,-15,14` |
| River entering the lake | `-10,1193,83,-31,51` |

Export a metre-by-metre survey along z for any seed. The two profiles
use the same section, grade, current fade and tests.

```sh
cargo run -p worldgen-core --example river_profile -- "green hills" plain > plain.csv
cargo run -p worldgen-core --example river_profile -- moor valley > valley.csv
cargo test -p worldgen-core --lib surface::tests
```

Each row reports z, axis x, water and bed elevations in metres, current
as a share of maximum, and the first dry x on each side at 1 m spacing.
Sum the horizontal distances between consecutive (x, z) points for the
winding length. On green hills the 2,617 wet rows span 3.92 km of channel
including the pools. The level falls from +10.73 m to −14.70 m.

The axis settles into two level basins centred at z = −1280 and +1280 m.
The current fades over 24 m as it meets either basin. The 22 m source
and 42 m receiving lake radii are outer bounds. Coves narrow each outline.
The receiving lake is a closed sink. The model prescribes a water level
and does not balance rainfall, infiltration, evaporation or discharge.
Independent regional lakes remain separate.

The three streaming levels sample every 2, 4 and 8 m. A bend widens by
the local sideways travel of the axis so consecutive rows share a submerged
edge. The tests check the shared column on each row pair, the elevation
and submerged bed through both mouths, the outer rims and the absence of
current on still water. Extend the spacing test and width rule together if
a coarser streaming level is added. The far horizon uses a separate tint.

## What generation provides

Everything comes from the final surface's existing water bodies:

- the river corridor along `river_centre_x(z)`, at least 15 m wide between basins with a 1.61 m bed cut at
  its centre;
- the lake of each region;
- their levels (`WaterSample`).

There is no second hydrology algorithm. Each chunk carries the following water
channels:

- **`water_positions`.** A wet vertex keeps its body's level. A dry vertex
  takes the level of the body whose edge is nearest (`TerrainSurface::shore`),
  but 5 cm under its own ground if that is lower.
- **`water_indices`.** Every lattice cell with water at any corner. Before,
  only cells wet at all four corners were drawn, so the water ended a cell
  short of the bank in lattice-aligned stairs. Now the shore cells are drawn
  too. Their dry corners lie under the ground, so the ground's depth test cuts
  the surface along the true waterline: a continuous curve wherever it
  crosses the cell.
- **`water_attributes`.** Four floats per vertex, empty without water
  triangles:
  - flow-plane u and v in metres. u is world z (downstream) and v is the
    distance across from the river's centre line, continuous everywhere,
    lakes included.
  - the local current, as a share of the river's. It ranges from 0.55 to 1 mid-river with slope away from the mouths, reaches 0.15
    at the banks, following the corridor's profile, and 0 on lakes and dry
    ground.
  - the foam the shore allows: 1 on the river, 0.35 on lakes.
- **`colors`.** The bed is silt that turns to gravel as it shallows, under
  1.2 m of water. Above the waterline, within 4 m of the water, there is a
  gravel margin up to about 0.35 m and then wet, darker soil up to 0.8 m.
  Ground farther from water keeps its colour.

Every value is a pure function of the world position, as the samplers are.
Neighbouring chunks of any resolution agree on their shared vertices, and the
seams stay closed.

The regression tests sample the channel every metre across three seeds,
check the bed is submerged and verify the valley grade and both bluff faces.
Use `--view 100,22,44,-13,5.3` on `green hills` to inspect the first drop.

## What the renderers draw

The native viewer (`apps/wgpu-viewer/src/scene.rs`) and both browser lanes
(`apps/web-render/src/scene.rs`; on WebGL 2 through a mirrored `World`, #193)
use `worldgen_scene::layers::water_surface` to build one mesh format.
River normals follow the same grade as the current. Still water faces up.

The mesh carries:

- u and v as UVs (`FlowSpace::Uv`, maximum flow 1.45 m/s along u);
- the current and the foam allowance as the vertex colour's red and green
  (`vertex_inputs`);
- the depth as its alpha, for the fallback depth.

The lanes share one `WaterMaterial`:

| Parameter | Value |
| --- | --- |
| Ripples | scale 0.9 m, slope 0.05 |
| Waves | slope 0.04, wavelength 0.6 m |
| Foam | 0.45, under 0.15 m of water, within 0.5 m of the bank |
| Caustics | contrast 0.15, cells 0.6 m |

render-engine derives the depth-dependent colour, refraction, the foam band
and caustics from the scene's depth behind the surface (`docs/water.md` there).

The quality profile's water tier applies: low draws none of these effects,
medium draws all but caustics, high draws all. On medium and high, the native
viewer and the WebGPU lane also turn on local planar reflections
(`WaterReflections::default()`: half resolution, two planes). The banks and
trees then show in the water.

| Capability | Native | WebGPU | WebGL 2 |
| --- | --- | --- | --- |
| Flow, waves, foam, caustics | yes | yes | yes (three-lighting's port) |
| Local reflections | yes | yes | no: three-lighting reports them unsupported; the environment reflects |
| Underwater view | yes (window, not the routes) | yes | fog in the water's colour, no sky: three-lighting has no view from inside water |

**Underwater** (`worldgen_scene::water`). When the camera goes under, one sees
the murk, the bed with its caustics, the surface from below and the bank
through it. render-engine draws that once it knows the body of water, a box
with a flat top. The river's level follows the valley, so the box takes the
level straight over the eye, looked up in the shown chunks' water meshes each
frame, and moves with the camera. Over the few metres one sees under water a
river is level. From inside, the water takes 40 % of the light it takes seen
from above (`MURK`): at the full share a fifth of the blue light and next to no
red would reach the camera from the player 3.4 m before it.

![Under water: level, up, to the shore, and the camera just over it](acceptance/player-view-fixes/under-water.jpg)

## Evidence

The river route ran at 1920 × 1080 on an RTX 3060 Ti (NVIDIA 595.112.07)
on 2026-12-08: native before and after, in the day (hour 10.5) and at a low sun
(hour 18.5), and both browser lanes after.

![River route: before (top), after (middle), WebGPU and WebGL 2 after (bottom)](images/river-surfaces.jpg)

Columns, top two rows: `low` and `downstream` in the day, then `low` and
`rise` at a low sun. Bottom row: `low` on WebGPU and WebGL 2, then
`downstream` on each.

Native timed runs, alternating before and after, two each. Other agents
shared the GPU, so medians moved by up to 1 ms between identical runs.

| Native | Before (main) | After |
| --- | --- | --- |
| GPU ms per frame, median | 1.29, 2.30 | 1.52, 1.54 |
| GPU ms per frame, p95 | 4.95, 4.13 | 4.58, 3.94 |
| Draws per frame, median | 45 | 47 |
| Water reflection textures | none | 9.9 MiB |
| Uploaded over the route | 6.25 MB | 6.86 MB (+10 %: shore cells, UVs, colours) |
| Chunk upload ms (median / p95) | 0.06–0.08 / 0.19–0.20 | 0.06–0.08 / 0.19–0.21 |
| Collision digest | `496b3bed3e071f87` | `496b3bed3e071f87` |

On WebGPU, the GPU time at the stills after the change is 1.17, 1.57, 0.70 and
0.60 ms (`low`, `downstream`, `rise`, `overview`). Before #124, on the same
machine the same day, it was 1.10, 1.46, 0.67 and 0.61 ms. WebGL 2 has no GPU
timestamps. Its 120-frame wall times are 2.6–5.3 ms. Neither lane had page
errors.

### On the scene acceptance route

The candidate captured on the [scene acceptance route](scene-acceptance.md)
(#129) is in [`docs/acceptance/river-surfaces/`](acceptance/river-surfaces/),
next to the [baseline](acceptance/baseline/). Same seed, poses, preset and
machine. GPU milliseconds at the views, median of 120 frames:

| | water | grass | rock | house | landscape |
| --- | --- | --- | --- | --- | --- |
| Native, baseline → candidate | 2.54 → 2.66 | 2.68 → 2.74 | 1.77 → 1.76 | 1.44 → 1.51 | 1.77 → 1.76 |
| WebGPU, baseline → candidate | 2.64 → 2.72 | 2.71 → 2.71 | 1.82 → 1.89 | 1.54 → 1.64 | 1.87 → 1.81 |

WebGL 2's wall times moved both ways by 2–3 ms between the runs, with
another agent on the GPU, so they are not compared. The snapshot digest
changes (`d72060774d305254` → `8abb6649ff2f657b`), as the colours and water
channels change. The collision digest stays `496b3bed3e071f87`.
