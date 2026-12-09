# Forests from the Greyhaven kits (#155)

The viewers draw worldgen-core's trees and shrubs from asset-tooling's Greyhaven kits with
render-engine's foliage treatment, as render-engine's vegetation benchmark
(`examples/vegetation.rs`) draws worldgen's synthetic valley. Before, every tree was a cylinder and
a cone and every shrub a sphere, four meshes the whole world shared.

- **Kits.** `greyhaven-trees` (broadleaves grown by space colonisation with twig-cluster crowns,
  asset-tooling#1015, #1020), `greyhaven-pines` (whorled conifers with sprig sprays, #1016) and
  `greyhaven-nature`'s bushes. `apps/web-three/scripts/fetch-forest-kits.sh` fetches their rolling
  releases into `public/kits/<release>`, which the page serves and the native viewer reads. A kit
  that is not fetched leaves its trees or bushes to the primitive shapes.
- **Species.** `worldgen_core::tree_species` gives each tree a species from the ground's ecology:
  conifers on thin soil (steep or rugged ground), in the cold, the mountains and the drylands;
  broadleaves on deeper soil. Scots pines take the dry and thinnest ground, spruces the cold and
  damp, alders the low banks near the water's level, birches the poorer and colder ground, beeches
  the forests and oaks the open country. Two unused lanes of the cell's hashes mix species at the
  edges of their grounds. On the river route's seed, 45 % of the trees are conifers, 21 % of the
  plains' trees and 77 % of those on steep ground. Placement, scale and collision are unchanged
  (the golden hashes hold).
- **Plants** (`crates/worldgen-forest`). Each species maps to a kit entry, its young or windswept
  entry for the smallest trees; shrubs are one of the three bushes. A hash of the placement picks
  one of the entry's three individuals and a lighter or darker, warmer or cooler tint; the kit's
  model is scaled 0.8 to 1.15 by worldgen-core's tree scale.
- **Levels of detail.** Each level switches at its descriptor's `referenceMaxDistance` (90 and
  300 m for an unscaled tree at 60°; the bushes 40 and 120 m), scaled by the instance and the
  quality profile (`low` 0.5, `medium` 0.7, `high` 1). Over the last 8 % before each switch the
  outgoing level dissolves into the incoming one: render-engine's dithered `Appearance::fade`
  (three-lighting's `instanceFade`), in 16 steps, so a camera standing still edits nothing.
- **Materials** (`worldgen_forest::render::foliage_material`). render-engine's kit preset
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
  on WebGPU `forest_kit.rs` and the page's `forestKit.ts` read the declared crowns
  (`setForestCrown`); on WebGL 2 `forestLayer.ts`'s `crownOf` applies the same rule. It costs
  0.1 to 0.2 ms of GPU time per view natively, 0.1 to 0.4 on WebGPU and 0.4 to 1.5 ms of wall
  time on WebGL 2, likely because without a masked depth prepass there every overdrawn leaf
  fragment pays for it ([browser](browser-render-engine.md#capability-boundaries)).
- **Far woods** (#152) keep their simplified canopy beyond the streamed ring.

## Lanes

- **Native** (`apps/wgpu-viewer`): `forest_kit.rs` reads the kits, `scene.rs` keeps each shown
  chunk's plants as retained instances (`ShownForest`) and updates their levels each frame
  (`ChunkScene::update_forest`). `--no-forest` draws the primitives. The interactive window
  compiles pipelines in the background (`Renderer::set_async_pipelines`, render-engine #339); the
  route warms the forests' materials up before it flies.
- **WebGPU** (`apps/web-render`): the same layer. The page fetches the kits
  (`src/render/forestKit.ts`) and hands them over piece by piece (`addForestPart`,
  `finishForestKit`); the generation worker plants each chunk (`worldgen-wasm` packs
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

**The kit reader** (#172). worldgen takes render-engine's shared kit reader (`render-engine-kits`,
render-engine#347) for its presets only. The kits are still read by `forest_kit.rs` natively and
by `forestKit.ts` in the page: both fill one CPU-side `ForestKit` that the shared layer uploads,
and the page's reader feeds the WebGL 2 lane as well, while the reader's `Loader` uploads into a
`World` itself and would bring the kits' normal maps to one lane only.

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

**Not done here.** Height fog and light shafts (#279) for depth: worldgen's presets are metered
against Bevy's atmosphere, which already adds aerial perspective, so a haze layer needs its
colour and density per preset and hour, and WebGL 2 has no shafts; a follow-up.
