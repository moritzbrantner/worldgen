# Forests from the Greyhaven kits (#155)

The viewers draw worldgen-core's trees and shrubs from asset-tooling's Greyhaven kits with
render-engine's foliage treatment, as render-engine's vegetation benchmark
(`examples/vegetation.rs`) draws worldgen's synthetic valley. Before, every tree was a cylinder and
a cone and every shrub a sphere, four meshes the whole world shared; since #194 those stand-ins
are gone and the kits are required.

- **Kits.** `greyhaven-trees` (broadleaves with twig-cluster crowns, asset-tooling#1015, #1020),
  `greyhaven-pines` (whorled conifers with sprig sprays, #1016), both grown by MTree (#1381), and
  `greyhaven-nature`'s bushes (now woodland bushes, below).
  `apps/web-three/scripts/fetch-forest-kits.sh` fetches their rolling releases into
  `public/kits/<release>`, which the page serves and the native viewer reads. A kit that is not
  fetched is an error naming that script (#194): the viewer stops, the page shows it. Nothing
  stands in for its trees or bushes.
- **Species.** `worldgen_core::tree_species` gives each tree a species from the ground's ecology:
  conifers on thin soil (steep or rugged ground), in the cold, the mountains and the drylands;
  broadleaves on deeper soil. Scots pines take the dry and thinnest ground, spruces the cold and
  damp, alders the low banks near the water's level, birches the poorer and colder ground, beeches
  the forests and oaks the open country. Two unused lanes of the cell's hashes mix species at the
  edges of their grounds. Placement, scale and collision do not depend on the species.
- **Areas** (`worldgen_core::AreaKind`). The world is divided into bent hexagons 2.2 km apart. Each
  has a kind from its own terrain, and `AreaKind::tree` replaces a species that does not grow
  there: a river valley has alder, oak and birch, the lowland oak and beech, the upland spruce and
  birch, dry country Scots pine and birch. A place therefore needs only part of the kits. Along a
  border two areas' woods mix over 80 m.
- **Loading** (`apps/web-render/src/compose.rs`, `KitDownloads`). The page reads every forest kit's
  manifest and descriptor first: they hold the plants' fit and what trees collide as. A model's
  files follow when a chunk first grows it, and only the chunks that grow it take it up. Chunks
  arrive about 200 m ahead of the player, so its trees are there before anyone is near. While the
  player walks, a kit is asked for two models at a time, so that no frame reads many. A model that
  cannot be fetched while the player walks is asked for again after the next chunk. The native
  viewer reads all kits from disk at the start.
- **Heights.** Above 8 m (`ROCK_LINE`), where the ground is bare rock and then snow, every tree is a
  spruce and every bush a juniper or holly, in any area. Nothing stands there in leaf. The first
  spruces grow up to 2 m of height below. Judge this with the grass on: without it (`--grass off`)
  the tundra and the mountains' lower ground look like snow too.
- **Plants** (`crates/worldgen-forest`). Each species maps to a kit entry by the tree's age (below); shrubs are woodland bushes (below). A hash of the placement picks
  one of the entry's three individuals and a lighter or darker, warmer or cooler tint; the kit's
  model is scaled 0.8 to 1.15 by worldgen-core's tree scale.
- **Levels of detail.** Each level switches at its descriptor's `referenceMaxDistance` (68 and
  200 m for the optimized broadleaf kit, 90 and 300 m for pines, 40 and 120 m for bushes at 60°), scaled by the instance and the
  quality profile (`low` 0.5, `medium` 0.7, `high` 1). Over the last 8 % before each switch the
  outgoing level dissolves into the incoming one: render-engine's dithered `Appearance::fade`
  (three-lighting's `instanceFade`), in 16 steps, so a camera standing still edits nothing.
- **Materials** (`worldgen_scene::forest::foliage_material`). render-engine's kit preset
  (`render_engine_kits::presets::foliage`, #172; three-lighting's `foliage` on WebGL 2), so the
  values live in render-engine and both ports keep them in step. Leaf and needle cards draw
  alpha-to-coverage with Bevy's diffuse transmission and a forward scatter
  (`Translucency::FOLIAGE`), fade as they turn edge-on (`CardFade::FOLIAGE`), keep their authored
  normal on both faces and flutter; the whole plant moves in the wind from the kits' `_WIND`
  weights (`WindWeights::Attribute`). Bark takes the surface-detail set's tiling bark normals
  (`bark-broadleaf`, `bark-conifer`) and moss on the tops of limbs (`DetailNormal::bark`,
  `Moss::BARK`). One material per kit material, model and level kind.
- **Shadows.** Trees, bushes and [rocks](rocks.md) share the policy in
  [transition.rs](../crates/worldgen-scene/src/transition.rs). Local lights and the nearest
  sun cascade keep the camera mesh. In the second cascade a full-detail part casts through
  its LOD1 mesh when the kit material matches. Missing matches keep the original shadow.
  From the third cascade (about 27 m with four cascades over 200 m) trees cast through
  their final trunk and crown shell. Leaf cards and bushes stop casting there. The engine
  uses the same material, wind and instance fade on the proxies.
- **Reflections.** Each part links to the same part of the next level
  (`World::set_coarser_level`), so the water reflections draw one level coarser; leaf cards past
  the last level's shell are dropped there.
- **Continuous stands.** Cells tile the full chunk without an inset. Old seeds keep their
  terrain but produce different scenery. The scene fades individual trees by horizontal
  distance in the last active chunk band (128–192 m at default settings). World position
  varies the fade distance so the square streaming boundary stays hidden. Distant terrain
  still represents stands at lower detail.
- **Litter.** Each tree lays leaf litter on the ground under its crown
  (`worldgen_forest::chunk_canopy`, full at the trunk and gone by 5.5 m). Neighbours
  sample the same overlapping crowns in stable order. Only the owner draws the trunk.
  Dense grass covers most of the litter with its ground tint.
- **Crown volume** (#172, render-engine#342: `StandardMaterial::foliage_volume`, three-lighting's
  `foliageVolume`). Each model's crown is the ellipsoid its kit's descriptor declares
  (asset-tooling#1023, `crown`), else the one inscribed in its finest cards' box (the nature kit's
  bushes declare none). The cards lean towards the crown's normal with distance, so a crown lights
  as one mass; its interior takes less sky light; the sun's path through it makes the rim glow
  and the core dark against a low sun; a faint sheen lies on its sunlit side. The last level's
  hull takes the same; the bark of the nearer levels takes only the interior's shade.
  render-engine's kit reader reads the declared crowns (`Piece::crown`) for every lane. It costs
  0.1 to 0.2 ms of GPU time per view natively, 0.1 to 0.4 on WebGPU and 0.4 to 1.5 ms of wall
  time on WebGL 2, likely because without a masked depth prepass there every overdrawn leaf
  fragment pays for it ([browser](browser-render-engine.md#capability-boundaries)).
- **Far woods** (#152) keep their simplified canopy beyond the streamed ring.

## Trees by age

A wood left to itself holds saplings, young, grown, old and standing dead trees side by side (Oliver
and Larson, *Forest Stand Dynamics*). `plant_tree` gives each tree the piece of its age, from
worldgen-core's size (0 to 1) and hashes of its place; placement and scale stay worldgen-core's:

| Age | Which trees | Pieces |
| --- | --- | --- |
| Sapling | size under 0.07, spruces aside | `sapling`, `pine-sapling` |
| Young | under 0.2 | `oak-young`, `beech-young`, `spruce-young`, `scots-pine-windswept` |
| Grown | the rest | each species' own |
| Old | 16 % of those from 0.8 | `ancient-oak`, `ancient-beech`, `ancient-yew`, `scots-pine-giant`, `spruce-giant` |
| Dead | 5 % of the oaks, beeches and conifers from 0.35 | `dead-oak`, `pine-dead` |

Within 224 m of `green hills`' origin that is 85 saplings, 37 old and 38 dead trees of 1 522. A dead tree
casts no crown shade and drops no litter. The six pieces added for it cost a visitor 3.8 MB. Not
planted yet: `spruce-pole` and `silver-fir-giant` (5.6 MB together before compression). Pictures:
[`acceptance/mtree-forest/`](acceptance/mtree-forest/README.md).

## Bushes, old growth and the forest floor

Four more of asset-tooling's kits fill what the tree kits leave out: the owner judged the
forest "2005" quality, an empty, uniform floor under trees all the same size
(asset-tooling#974).

- **Kits.** `woodland-bushes` (hazel, holly, bramble, hawthorn, juniper and elder, two
  variants each), `greyhaven-old-growth` (ancient oak, beech and yew; mossy
  branches, hart's-tongue and polypody ferns), `greyhaven-forest-floor` (ferns, bracken,
  bluebells, wood anemones, mushrooms, leaf litter) and `greyhaven-deadwood` (logs, stumps, a
  root plate, branch piles, from CC0 scans). `fetch-forest-kits.sh` fetches them with the others. The old-growth
  kit's boulders, mossy stones and pebbles are left to the rocks.
- **Bushes by their trees** (`worldgen_forest::plant_shrub`). Each shrub takes the bush of the
  nearest tree within 9 m: juniper or holly under conifers, elder or hazel by alders (damp
  ground), hazel or bramble by birches, holly or hazel under oaks and beeches, and hawthorn,
  bramble or elder in the open. On the heights it is always juniper or holly. The nature kit's bushes stay entries but no shrub takes them.
- **Ancient trees** (`plant_tree`). About one in six of the largest fifth of oaks and beeches is
  an ancient oak, beech or (a third of the beeches) yew, drawn at 0.62 to 0.82 of the kit's
  16–25 m so its crown stands among its neighbours'. Their levels come from the kit's
  `lodChain` (90, 300 and 450 m, the impostor left out); they shade the grass as deeply as
  beeches and spruces. Placement, scale and collision stay worldgen-core's.
- **Understory** (`worldgen_forest::understory`). Per tree, a hash of its position lays two or
  three cover patches 1.2 to 4.5 m from the trunk by species (spring flowers, litter and ferns
  under oaks and beeches; big ferns and hart's-tongue by alders; bracken by birches; big ferns,
  bracken and polypody under conifers), and for one tree in eight a log, stump, root plate or branches, oak or pine by the
  tree. Root flares belong to the trunk mesh, so each follows the same transform and LOD. Pieces are set on the chunk's drawn ground (its lattice, split along the `b`–`c`
  diagonal like the indices and the heightfield): litter, branches and logs tilt with
  it, the rest stand upright. None lie on steep ground, more than 1.2 m below their tree's
  foot, or in a building's clearing. Only the two nearer rings' chunks (lattice step up to 4 m)
  carry an understory; ground cover ends at the kits' 60 m anyway.
- **The grass gives way.** Each piece clears the core (60 %) of its footprint of grass
  (`floor_clearings`, the buildings' clearing rule), and lays full leaf litter there, fading
  out over 1.7 times its extents (`floor_canopy`, never on a chunk's border, so neighbours
  agree). Without it the knee-high sward hid every fern and log. The litter
  takes 0.9 of the ground's colour, near its own texture's hue, over the grass's ground colour
  (`tint_ground`): the biome's bare green showing through had tinted the leaves teal.
- **How they draw** (`worldgen_forest::Role`). Trees keep the foliage treatment above; bushes
  their crown volume and near shadows. Ground cover has no crown: its cards flutter on the
  height bend, its roots, stems and mushrooms stay still. Dead wood stands still and draws as
  its kit states it: scanned bark, moss and normals are baked into its maps (asset-tooling#1495),
  so it takes neither the tiling bark detail nor the material's moss. Both cast into the near cascades only. A scatter piece
  whose kit gives a `maxDistance` (60 m) ends there: an empty last level takes over, so it
  dissolves over the cross-fade band and is not drawn beyond (`KitModel::end_at`, `endAt`).
- **Collision.** Logs, stumps and root plates are solid, from their kit's convex pieces
  ([terrain collision](terrain-collision.md#rocks-and-dead-wood)). The ground cover, branch piles and
  scattered branches are walk-through.

## Ivy and moss

asset-tooling's `ivy` and `moss` kits (fetched by `fetch-forest-kits.sh`) are forest entries of
their own roles (`Role::Climber`, `Role::Mat`): ivy on grown trunks, houses' plain walls and corners and
creeping out of the woods' edges, moss on rock tops, round stones' and trees' feet, along the
houses' north foundations and on damp, shaded ground (`worldgen_forest::overgrowth`). They draw
like ground cover through this layer. See [ivy and moss](ivy-and-moss.md).

## On the drawn ground, hedgerows and forest edges

The owner's WebGPU still on seed `green hills` showed a woodland bush hanging a metre over a
grassy bank by the river, its shadow on the slope below, and another sunk into a slope's edge:
the holly at (102.8, 77.4) on the bank of the river, which stood 0.84 m over the 2 m lattice
drawn there and 1.49 m over the 4 m one.

- **The cause.** worldgen-core roots every tree and shrub on the exact surface
  (`TerrainSurface::sample`), but a chunk draws its lattice: flat triangles 2, 4 or 8 m across
  by ring. On folded ground (river banks, crags, ridges) the two differ by up to a metre on the
  2 m lattice and 2–3 m on the coarser ones. A bush also stood on the height at its centre
  alone, while a hazel or hawthorn spreads about 3 m: on a slope its downhill side hung over
  the ground even where the centre was right. The understory already stood on the drawn
  ground.
- **The fix** (`worldgen_forest::root`, `Ground::foot`). The forests set each tree and bush on
  the chunk's drawn triangulation at its level of detail: the height at its foot, lowered to
  the lowest drawn ground under its foot's lower rim (eight points at 0.4 of its reach,
  `PlantFit::reach`: half the wider side of the kit's declared footprint for a bush, a
  trunk's flare for a tree), by at most 0.3 of its reach. Its model, turn, scale and tint are
  still hashed from worldgen-core's placement, so a plant is the same at every level of detail;
  only its height follows the triangles drawn under it. `rooted` plants a chunk's trees and
  shrubs so; the native viewer's chunk payload and `pack` (the page's generation worker, both
  lanes) both take them from it. worldgen-core's placement and collision are untouched.
- **More bushes** (`worldgen_core`'s `hedges`). The lattice grows one tree or shrub per jittered
  cell (seven cells across a 64 m chunk), which scatters bushes evenly. Bushes now also gather where they do in the country:
  along forest edges (the plains within 7 m of the forest biome, half the candidates), as loose
  hedgerows along the borders between fields (the open plains' Voronoi cells of a jittered
  58 m grid, about half of the borders hedged, broken by gaps), and round houses (a band 1.8 to
  3.8 m beyond the clearing, open in front of the door). Candidates sit on a world-space 3.5 m
  grid, owned by the chunk their jittered point falls in, so they are the same at every level
  of detail; none grows near water, on ground steeper than 0.7, within 2.4 m of a trunk or 2 m
  of the lattice's shrubs, in a clearing or on a rock. They are ordinary shrubs, so the forests
  give them the bush of the trees round them: hawthorn, bramble and elder in the open, hazel and
  holly along broadleaf woods, juniper by conifers. The geological valley has none.
- **Paths.** The ordinary world has no paths or roads yet, so nothing gathers along them.

`cargo run --release -p worldgen-scene --example plant_grounding` measures the plants' bases
against the drawn triangulation over every chunk the scene acceptance route streams, at every
level it is drawn at (450 chunk levels), at worldgen-core's height (before) and rooted (after);
`plants_stand_on_the_drawn_ground` checks the bounds (none floats, none sinks deeper than its
foot asks, a bush's downhill rim hangs at most 0.55 m on ground gentler than about 45°). The
same plants, this branch's (main's plus the hedges' bushes):

| Kind | Lattice | Plants | Float (m) | Sunk (m) | Bush rim gap (m) | Rims over 0.25 m |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| bushes | 2 m | 588 | 0.90 → 0 | 1.08 → 0.55 | 1.50 → 0.73 | 58 → 9 |
| bushes | 4 m | 1 280 | 2.06 → 0 | 1.64 → 0.56 | 2.66 → 0.75 | 171 → 11 |
| bushes | 8 m | 2 016 | 2.90 → 0 | 1.75 → 0.43 | 3.19 → 0.23 | 504 → 0 |
| trees | 2 m | 1 808 | 1.00 → 0 | 0.37 → 0.13 | | |
| trees | 4 m | 2 927 | 1.38 → 0 | 0.74 → 0.13 | | |
| trees | 8 m | 3 933 | 2.31 → 0 | 1.23 → 0.14 | | |
| understory | 2 and 4 m | 13 097 | 0 → 0 | 0 → 0 | | |

"Sunk" after is the foot lowered on purpose under its downhill rim; the rims that still hang
stand on a bank's lip, where the foot stopped at 0.3 of its reach so the bush does not vanish
into the bank. Evidence: [`acceptance/bushes-and-flowers/`](acceptance/bushes-and-flowers/README.md).

## Lanes

- **Native** (`apps/wgpu-viewer`): render-engine's kit reader reads the kits
  (`worldgen-scene`'s `ForestKit::load`), `worldgen-scene`'s chunk scene keeps each shown
  chunk's plants as retained instances (`ShownForest`) and updates their levels each frame
  (`ChunkScene::update_forest`). `--no-forest` draws no trees or shrubs (#194). The interactive window
  compiles pipelines in the background (`Renderer::set_async_pipelines`, render-engine #339); the
  route warms the forests' materials up before it flies.
- **WebGPU** (`apps/web-render`): the same layer, its kits read in the wasm by the same reader
  over the files the page fetches as it asks (`kitNeeds`, #193); the generation worker plants
  each chunk (`worldgen-wasm` packs
  `ChunkSnapshot.plants`, `worldgen_forest::pack`).
- **WebGL 2** (#193): the same layer on a mirrored `World` in the page's composition worker,
  drawn by three-lighting's `WorldMirror` (render-engine#551): one `InstancedMesh` per model level
  part, fade and shadow casting for the whole ring, the levels and cross-fades decided in Rust.
  The page's litter tint is checked against `crates/worldgen-forest/fixtures/forest.json`
  (`tests/forest.test.ts`). The water has no reflections on WebGL 2. The fallback switches levels
  at the medium profile's distances (`mirrorLane.ts`'s `LOD_PROFILE`): it has no masked depth
  prepass, and at the high profile's its flight frames took 9.7 ms (p50) against 2.5 with the
  primitives, at the medium's 6.0.

`?forest=off` draws no trees or shrubs in both browser lanes (#194), for the comparisons without
the layer; like `--no-forest` it plants none either, so no litter tints the ground and no crown
shades the grass (below).

## The kits' fit, read once (#205)

Placement sizes the plants by what their kits declare, not by copies in code: each forest
model's footprint (`assets[].footprint`: width, depth and height) and, for the ivy and moss
pieces fitted to a host, the length their `fit` declares (`docs/ivy-and-moss.md`). A bush's foot
on sloping ground is half the wider side of its footprint (`PlantFit::reach`), a tree's crown, under which the litter
lies and the grass is shaded, half the wider side of its own (`PlantFit::crown_reach`, at most
5.5 m scaled as before), and an understory piece clears the core of its footprint of grass
when its wider side is at least a metre (`floor_clearings`; hart's-tongue and mushrooms clear
none). A trunk's flare (0.45 m, an ancient tree's 1 m) is no kit's, so it stays in code, as do
the crowns' densities.

- **Read where the kits are read.** Generation reads no kit. The apps read the footprints through
  render-engine's kit reader where they already load the kits (`worldgen_scene::forest`'s
  `plant_fit` and `kit_footprints`; the footprint itself is read beside the reader until it offers
  one, and the attachment and fit beside it too, render-engine#566 and #568) and hand generation
  a `worldgen_forest::PlantFit`: plain numbers, four per model, no render-engine or glTF types.
- **Natively** the viewer reads it once from the opened kits and gives it to its generation pool
  (`ChunkSource::World`); a forest kit that is missing or declares no footprint (or, for a piece
  fitted to a host, no fit) stops it, naming
  `fetch-forest-kits.sh` (#194).
- **In the browser** the lane's wasm composition notes each forest release's footprints as soon
  as its manifest and descriptor are fetched, before its models (`Composition::plant_fit`), and
  the page posts them to the generation worker (`plantFit.ts`, the worker's `plants` message),
  which generates no chunk before it has them. A forest kit that could not be read is an error
  on the page; the worker then plants no forests, as with `?forest=off`.
- **Deterministic** for a seed, configuration and table. `worldgen-scene`'s
  `generation_is_given_the_fit_the_kits_declare` checks that the fetched kits' table, natively and
  as the page stages it, through the floats the worker gets, is each model's declared footprint
  (skipped without the kits). worldgen-forest's tests plant with an explicit test table, so they
  run without kits.
- **What changed.** The bushes' reaches were the woodland kit's footprints already, so bushes
  stand where they stood. The crowns' reaches were hand-set (oak 6 m, beech 5.5 m, others
  3.5 m); now they are the kits' (oak 6.0, beech 4.7, Scots pine 5.7, spruce 4.3, birch 2.7 m
  unscaled), so the litter and the grass's shade under some species reach a little further or
  less far. The understory's clearings are the kits' footprints, not their docs' rounded ones.
  Snapshot and collision digests are unchanged: they hash worldgen-core's chunks, which no fit
  touches.

**The kit reader** (#172, #193). render-engine's shared kit reader (`render-engine-kits`,
render-engine#347) reads the kits natively and on both browser lanes: its `Loader` uploads every level into
the `World` with the materials as the kits state them, so the cards take their normal maps and
the trees' baked levels their object-space normal maps and occlusion on `TEXCOORD_1`, which the
old readers skipped. It reads the chain a descriptor declares (`lodChain` before `lods`), so the
nature kit's bushes switch at its chain's 60, 180 and 240 m over four levels; that kit's release
ships no `descriptor.json` (`fetch-forest-kits.sh` writes its manifest's descriptor there). Since
#193 part 3 the WebGL 2 lane draws the same composition, so its trees take the same maps.

## Measuring level selection

Run `cargo run --release -p worldgen-scene --example forest_lod` with the forest
kits installed. It measures the CPU work of updating retained instances in a
mirrored world. It uses the river camera path and a stationary view over the
same 49 generated chunks of green hills. It deliberately keeps those chunks
resident to isolate level selection from streaming, GPU work and input.
Compare runs with identical kits. The edit count and the checksum of each
plant’s level and fade step should match before comparing timings.

The forest and rock layers share `LodView`. A stationary camera can turn
without changing distances. A quality change at the same position must still
recompute levels. Only use this shortcut for immutable placements whose level
depends solely on distance and quality. Clear the retained state on replacement,
including a same-length change of placements or a kit reload. Wind, lighting
and visibility still update in the renderer.

## Evidence

The [scene acceptance route](scene-acceptance.md) on seed `green hills` at 1920 × 1080, quality
high, daylight, RTX 3060 Ti, before (`--no-forest`, `?forest=off`: then the primitives, which #194
removed) and after, in
`docs/acceptance/forests-before` and `docs/acceptance/forests`. Other agents shared the GPU and
CPU, so the native runs alternated before and after three times; the ranges are the three rounds'
medians.

| Native, GPU ms (p50) | water | grass | rock | house | landscape | flight |
| --- | --- | --- | --- | --- | --- | --- |
| primitives | 4.05–4.15 | 4.33–4.35 | 4.61–4.64 | 4.23–4.26 | 4.28–4.30 | 3.89–4.35 |
| kits | 5.31–5.34 | 5.58–5.70 | 6.72–6.76 | 6.39–6.51 | 6.30–6.42 | 5.03–5.26 |

- **Where the GPU goes** (rock view, kits): the lit pass 1.82 → 2.63 ms, the shadow pass 0.14 →
  0.79, the water reflections 0.15 → 0.70. The reflections' coarser levels and the far cascades'
  shells halved the last two (1.47 and 1.54 ms without them); the shells cost about 0.3 ms of
  `prepare` (proxied instances are culled one by one).
- **Triangles** at the views: 66–77 k → 0.49–0.90 M in the main view, the shadow views 0.27 →
  1.15 M (rock). About 1 200 plants are shown: 67–153 at the first level, 827–984 at the second,
  106–210 at the shell; 55–77 cross-fade at any time.
- **CPU**: the flight's frame 2.9–3.4 → 5.9–6.9 ms (p50): render-engine's `prepare` 0.84 → 2.0–2.3,
  the forest's update 0.15. Frames over 16.7 ms swung between 1 and 130 per flight in identical
  runs (other agents' builds), so no p95 is given.
- **Memory**: process VRAM peak 464 → 720 MiB; the kits load in 0.3–0.7 s.

| Browser | WebGPU flight interval p50 / p95 | WebGPU GPU ms at the views | WebGL 2 flight interval p50 / p95 |
| --- | --- | --- | --- |
| primitives | 2.7 / 10.2 | 4.6–5.1 | 2.5 / 13.3 |
| kits | 3.6 / 12.1 | 5.8–7.5 | 6.0 / 21.3 (medium levels; 9.7 / 33.8 at high) |

WebGL 2 has no GPU timestamps: its views' read-back wall times (CPU and GPU in series) went from
12–14 ms to 16–35 ms, too noisy on the shared GPU to give one figure. The startup's longest frame
grew where the kits arrive (WebGPU 0.6 → 1.9 s, WebGL 2 0.3 → 0.8 s): the hand-over uploads every
model and draws the shown chunks again.

**Downloads.** The fetch script's tars are 31.1 MB (trees 9.9, pines 12.0, nature 9.2); the page
fetches the 203 files the forests draw, 15.1 MB (trees 9.3, pines 4.9, bushes 0.4, descriptors
0.4).

### Bushes, old growth and the forest floor

Seed `green hills`, 1920 × 1080, quality high, daylight, RTX 3060 Ti, Chromium through
`scripts/river-route.py`, `main` against this change in alternating runs under the GPU timing
lease. A review view on an ancient beech, `--view=46.5,-7.9,255,10`, WebGPU above and WebGL 2
below, before left and after right
([`acceptance/understory/forest-view.jpg`](acceptance/understory/forest-view.jpg)); the route's
grass, rock, house and landscape views on WebGPU, before above and after below
([`acceptance/understory/views.jpg`](acceptance/understory/views.jpg)).

- **Plants shown** at the route's views: 1 250–1 550 before (all trees and shrubs), 2 340–3 190
  after; at full detail 98–153 → 230–314. Ground cover past 60 m is in its empty last level and
  draws no instances.
- **WebGPU GPU time** at the views and stills is unchanged within run-to-run noise
  (rock 9.19 → 9.18 ms, landscape 8.93 → 8.78–8.93, the forest view 8.67 → 8.66–8.69). The
  understory is small and ends at 60 m.
- **WebGL 2** wall times (CPU and GPU in series, no timestamps) varied by up to 2× between the
  two after runs, too noisy on the shared machine to state a difference.
- **Contaminated.** Another session's native viewer was on the GPU when the baseline run
  started; the timings are indicative only.
- **Downloads.** The four new kits are 10.4 MB of tars (bushes 3.6, old growth 5.0, forest
  floor 0.6, deadwood 1.2).

The change is modest at the route's views: the sward still covers most of the floor in the
open, and the ground under the litter is untextured vertex colour. Textured ground (#127) is
what makes a forest floor read as leaf litter and soil.

**Not done here.** Height fog and light shafts (#279) for depth: worldgen's presets are metered
against Bevy's atmosphere, which already adds aerial perspective, so a haze layer needs its
colour and density per preset and hour, and WebGL 2 has no shafts; a follow-up.
