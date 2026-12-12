# Forests from the Greyhaven kits (#155)

The viewers draw worldgen-core's trees and shrubs from asset-tooling's Greyhaven kits with
render-engine's foliage treatment, as render-engine's vegetation benchmark
(`examples/vegetation.rs`) draws worldgen's synthetic valley. Before, every tree was a cylinder and
a cone and every shrub a sphere, four meshes the whole world shared.

- **Kits.** `greyhaven-trees` (broadleaves grown by space colonisation with twig-cluster crowns,
  asset-tooling#1015, #1020), `greyhaven-pines` (whorled conifers with sprig sprays, #1016) and
  `greyhaven-nature`'s bushes (now woodland bushes, below).
  `apps/web-three/scripts/fetch-forest-kits.sh` fetches their rolling releases into
  `public/kits/<release>`, which the page serves and the native viewer reads. A kit that is not
  fetched leaves its trees or bushes to the primitive shapes (the understory to nothing).
- **Species.** `worldgen_core::tree_species` gives each tree a species from the ground's ecology:
  conifers on thin soil (steep or rugged ground), in the cold, the mountains and the drylands;
  broadleaves on deeper soil. Scots pines take the dry and thinnest ground, spruces the cold and
  damp, alders the low banks near the water's level, birches the poorer and colder ground, beeches
  the forests and oaks the open country. Two unused lanes of the cell's hashes mix species at the
  edges of their grounds. On the river route's seed, 45 % of the trees are conifers, 21 % of the
  plains' trees and 77 % of those on steep ground. Placement, scale and collision are unchanged
  (the golden hashes hold).
- **Plants** (`crates/worldgen-forest`). Each species maps to a kit entry, its young or windswept
  entry for the smallest trees; shrubs are woodland bushes (below). A hash of the placement picks
  one of the entry's three individuals and a lighter or darker, warmer or cooler tint; the kit's
  model is scaled 0.8 to 1.15 by worldgen-core's tree scale.
- **Levels of detail.** Each level switches at its descriptor's `referenceMaxDistance` (90 and
  300 m for an unscaled tree at 60°; the bushes 40 and 120 m), scaled by the instance and the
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
- **Shadows.** A tree casts itself into the two nearest sun cascades and, from the third on
  (about 27 m of the default four over 200 m), through its last level's trunk and crown shell
  (render-engine `ShadowCasting::proxies`); its cards cast into the near ones only. Fewer, smoother
  crown shadows at distance, and cheaper. Bushes cast into the near cascades only.
- **Reflections.** Each part links to the same part of the next level
  (`World::set_coarser_level`), so the water reflections draw one level coarser; leaf cards past
  the last level's shell are dropped there.
- **Litter.** Each tree lays leaf litter on the ground under its crown
  (`worldgen_forest::canopy`, the benchmark's litter colour, full at the trunk and gone at the
  crown's reach, at most 5.5 m so it never crosses a chunk's border), before the grass field's
  ground tint: the trees sit in their own shade and fall. Where the grass is dense its tint covers
  most of it.
- **Crown volume** (#172, render-engine#342: `StandardMaterial::foliage_volume`, three-lighting's
  `foliageVolume`). Each model's crown is the ellipsoid its kit's descriptor declares
  (asset-tooling#1023, `crown`), else the one inscribed in its finest cards' box (the nature kit's
  bushes declare none). The cards lean towards the crown's normal with distance, so a crown lights
  as one mass; its interior takes less sky light; the sun's path through it makes the rim glow
  and the core dark against a low sun; a faint sheen lies on its sunlit side. The last level's
  hull takes the same; the bark of the nearer levels takes only the interior's shade. Natively and
  on WebGPU render-engine's kit reader reads the declared crowns (`Piece::crown`); on WebGL 2 `forestLayer.ts`'s `crownOf` applies the same rule. It costs
  0.1 to 0.2 ms of GPU time per view natively, 0.1 to 0.4 on WebGPU and 0.4 to 1.5 ms of wall
  time on WebGL 2, likely because without a masked depth prepass there every overdrawn leaf
  fragment pays for it ([browser](browser-render-engine.md#capability-boundaries)).
- **Far woods** (#152) keep their simplified canopy beyond the streamed ring.

## Bushes, old growth and the forest floor

Four more of asset-tooling's kits fill what the tree kits leave out: the owner judged the
forest "2005" quality, an empty, uniform floor under trees all the same size
(asset-tooling#974).

- **Kits.** `woodland-bushes` (hazel, holly, bramble, hawthorn, juniper and elder, two
  variants each), `greyhaven-old-growth` (ancient oak, beech and yew; surface roots, mossy
  branches, hart's-tongue and polypody ferns), `greyhaven-forest-floor` (ferns, bracken,
  bluebells, wood anemones, mushrooms, leaf litter) and `greyhaven-deadwood` (logs, stumps, a
  root plate, branch piles). `fetch-forest-kits.sh` fetches them with the others. The old-growth
  kit's boulders, mossy stones and pebbles are left to the rocks.
- **Bushes by their trees** (`worldgen_forest::plant_shrub`). Each shrub takes the bush of the
  nearest tree within 9 m: juniper or holly under conifers, elder or hazel by alders (damp
  ground), hazel or bramble by birches, holly or hazel under oaks and beeches, and hawthorn,
  bramble or elder in the open. The nature kit's bushes stay entries but no shrub takes them.
- **Ancient trees** (`plant_tree`). About one in six of the largest fifth of oaks and beeches is
  an ancient oak, beech or (a third of the beeches) yew, drawn at 0.62 to 0.82 of the kit's
  16–25 m so its crown stands among its neighbours'. Their levels come from the kit's
  `lodChain` (90, 300 and 450 m, the impostor left out); they shade the grass as deeply as
  beeches and spruces. Placement, scale and collision stay worldgen-core's.
- **Understory** (`worldgen_forest::understory`). Per tree, a hash of its position lays two or
  three cover patches 1.2 to 4.5 m from the trunk by species (spring flowers, litter and ferns
  under oaks and beeches; big ferns and hart's-tongue by alders; bracken by birches; big ferns,
  bracken and polypody under conifers), surface roots round the foot of two grown broadleaves
  in five, and for one tree in eight a log, stump, root plate or branches, oak or pine by the
  tree. Pieces are set on the chunk's drawn ground (its lattice, split along the `b`–`c`
  diagonal like the indices and the heightfield): litter, roots, branches and logs tilt with
  it, the rest stand upright. None lie on steep ground, more than 1.2 m below their tree's
  foot, or in a building's clearing. Only the two nearer rings' chunks (lattice step up to 4 m)
  carry an understory; ground cover ends at the kits' 60 m anyway.
- **The grass gives way.** Each piece clears the core (60 %) of its footprint of grass
  (`floor_clearings`, the buildings' clearing rule), and lays full leaf litter there, fading
  out over 1.7 times its extents (`floor_canopy`, never on a chunk's border, so neighbours
  agree). Without it the knee-high sward hid every fern and log. The litter is a little
  stronger than before (0.88 of the ground's colour, was 0.7) so the cleared ground reads as
  litter, not bare sand.
- **How they draw** (`worldgen_forest::Role`). Trees keep the foliage treatment above; bushes
  their crown volume and near shadows. Ground cover has no crown: its cards flutter on the
  height bend, its roots, stems and mushrooms stay still. Dead wood is bark without wind, with
  the broadleaf bark detail and moss. Both cast into the near cascades only. A scatter piece
  whose kit gives a `maxDistance` (60 m) ends there: an empty last level takes over, so it
  dissolves over the cross-fade band and is not drawn beyond (`KitModel::end_at`, `endAt`).
- **Collision.** None, as for the trees in the browser (`docs/terrain-collision.md`): the
  deadwood kit's `collisionMesh`es are a follow-up.

## Lanes

- **Native** (`apps/wgpu-viewer`): render-engine's kit reader reads the kits
  (`worldgen-scene`'s `ForestKit::load`), `worldgen-scene`'s chunk scene keeps each shown
  chunk's plants as retained instances (`ShownForest`) and updates their levels each frame
  (`ChunkScene::update_forest`). `--no-forest` draws the primitives. The interactive window
  compiles pipelines in the background (`Renderer::set_async_pipelines`, render-engine #339); the
  route warms the forests' materials up before it flies.
- **WebGPU** (`apps/web-render`): the same layer, its kits read in the wasm by the same reader
  over the files the page fetches as it asks (`kitNeeds`, #193); the generation worker plants
  each chunk (`worldgen-wasm` packs
  `ChunkSnapshot.plants`, `worldgen_forest::pack`).
- **WebGL 2** (`src/render/forestLayer.ts`): three-lighting's `LitMaterial` with its `foliage`
  preset (`@moritzbrantner/three-lighting/kits`), one `InstancedMesh` per model level part for the
  whole lane, written again when a plant's level or fade step changes, the shells as far cascades'
  `shadowGeometry`. Its mirror of the crate's levels and litter is checked against
  `crates/worldgen-forest/fixtures/forest.json` (`tests/forest.test.ts`). Shadows draw whole under
  the fade; the water has no reflections on WebGL 2. The fallback switches levels at the medium
  profile's distances: it has no masked depth prepass, and at the high profile's its flight frames
  took 9.7 ms (p50) against 2.5 with the primitives, at the medium's 6.0.

`?forest=off` keeps the primitives in both browser lanes.

**The kit reader** (#172, #193). render-engine's shared kit reader (`render-engine-kits`,
render-engine#347) reads the kits natively and on WebGPU: its `Loader` uploads every level into
the `World` with the materials as the kits state them, so the cards take their normal maps and
the trees' baked levels their object-space normal maps and occlusion on `TEXCOORD_1`, which the
old readers skipped. It reads the chain a descriptor declares (`lodChain` before `lods`), so the
nature kit's bushes switch at its chain's 60, 180 and 240 m over four levels; that kit's release
ships no `descriptor.json`, and `fetch-forest-kits.sh` writes its manifest's descriptor there for
the WebGL 2 lane's `forestKit.ts`, which reads the chain first too. The WebGL 2 lane keeps that
TypeScript reader (base colour only) until it draws `worldgen-scene`'s composition (#193 part 3).

## Evidence

The [scene acceptance route](scene-acceptance.md) on seed `green hills` at 1920 × 1080, quality
high, daylight, RTX 3060 Ti, before (`--no-forest`, `?forest=off`: the primitives) and after, in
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
