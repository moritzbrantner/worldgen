# Proven techniques: what we build on

The owner's rule (2026-12-13): **do not reinvent the wheel.** Each visible feature of the tech
demo is built from a technique or tool that others have already shown to work: a talk, a paper,
an open-source tool or a well-known tutorial. Novelty is not a goal. Before designing a feature:

1. **Look it up.** Look here first; then search talks (GDC, SIGGRAPH Advances), YouTube tutorials,
   papers and open-source tools.
2. **Name and follow it.** Name the reference in the issue or brief, and follow it. Deviate only
   where our stack forces it, and say why.
3. **Add new references here.**

Ownership still holds ([ownership](ownership.md)): models and their recipes are asset-tooling's,
drawing is render-engine's, placement and composition are worldgen's. A reference names the
technique; the owner of that part adopts it.

## The map

| Feature | Reference technique or tool | Where we are | What to do |
| --- | --- | --- | --- |
| Biome relief | [libnoise tutorial 5, selecting terrain with edge falloff](https://libnoise.sourceforge.net/tutorials/tutorial5.html) | The climate fields blend the height and detail of adjacent biomes in the shared surface. | Keep [height transitions](seeds.md) continuous when adding a climate rule. |
| Rendering measurements | [Scene acceptance](scene-acceptance.md), [geological valley](valley-route.md) and the [shared timing lease](https://github.com/moritzbrantner/render-engine/blob/main/scripts/gpu-timing.sh) | [Benchmark matrix](render-bench.md) reuses the timed routes and measures real player movement separately. | Compare the same cases and device. Keep coverage and frame pacing visible together. |
| Browser submissions | [Render Engine mapped instance uploads](https://github.com/moritzbrantner/render-engine/pull/587), [streamed mesh uploads](https://github.com/moritzbrantner/render-engine/pull/589) and [WebGL flush](https://developer.mozilla.org/en-US/docs/Web/API/WebGLRenderingContext/flush) | WebGPU packs substantial instance edits or a mesh’s streams into one mapped buffer per batch. WebGL 2 hands off completed scene passes while the CPU prepares later passes. | [Compare full flights](render-bench.md#diagnose-slow-moving-frames) at identical settings. Measure callback spacing as well as time inside the renderer. |
| Grass repeatability | [Native route clock](../apps/wgpu-viewer/src/route.rs) and [Render Engine blade readback](https://github.com/moritzbrantner/render-engine/blob/7af9a8f7d50793f17160ccc6ebf6562241bd97fb/src/renderer/grass.rs) | [Browser stills](render-bench.md#reproduce-grass-coverage-at-a-still) hold animation time and compare actual root positions after timing. | Withhold coverage from a visible tile. Equal tile totals must still fail the root check. |
| Terrain streaming at chunk boundaries | [Unreal World Partition streaming sources](https://dev.epicgames.com/documentation/en-us/unreal-engine/world-partition-in-unreal-engine) distinguish loading cells from activating them. | The runtime warms one outer ring. Native rendering matches near instances to the uploaded far cutouts until their replacement arrives. | Compare [browser prefetch](browser-render-engine.md#boundary-prefetch) and [native coverage](render-bench.md#check-native-terrain-coverage) at crossings. |
| Retained forest and rock LODs | Robert Nystrom, [Data Locality](https://github.com/munificent/game-programming-patterns/blob/master/book/data-locality.markdown) and [Dirty Flag](https://github.com/munificent/game-programming-patterns/blob/master/book/dirty-flag.markdown) | Index uploaded plants by kit entry and individual. Revisit [distance selection](forests.md#measuring-level-selection) only when the eye, quality or retained placements change. |
| Distant sun shadow updates | [CRYENGINE cached shadows](https://www.cryengine.com/docs/static/engines/cryengine-5/categories/23756816/pages/26215322) reuse distant cascades. | The [shared outdoor light](browser-render-engine.md#sun-shadow-updates) uses render-engine’s staggered updates to bound the delay for moving trees. | Check the river route’s sun passes and image stability at fixed time. |
| Sun shadow cost | [Unreal Engine proxy geometry shadows](https://dev.epicgames.com/documentation/unreal-engine/proxy-geometry-shadows-in-unreal-engine) | Forest and rock kit parts share render-engine's cascade proxies through `transition::link_part`. | Reuse a coarser authored part with a compatible material. Compare shadow triangles and daylight captures while keeping camera LODs fixed. |
| Vegetation cards and kit memory | [HDRP double-sided normal modes](https://docs.unity3d.com/Packages/com.unity.render-pipelines.high-definition@10.5/manual/Double-Sided.html) and [three.js KTX2Loader](https://threejs.org/docs/pages/KTX2Loader.html) | Meadow cards use render-engine's `BackFaceNormals::Keep`. The shared kit loader and meadow select BC7 when supported. | Keep one winding for upward-lit cards. Measure upload bytes and setup time together when changing encoding. |
| Trees: shape, mesh, UVs | **MTree / Modular Tree**: node-based growth (trunk, branches, growth nodes; phyllotaxis, gravitropism, apical dominance). Branches grow out of the trunk as one mesh, with UVs, and leaves are scattered by Geometry Nodes. Add-on GPLv3; C++ core MIT, on PyPI as `modular-tree` with pybind11 bindings ([repo](https://github.com/GoodPie/modular_tree), [Blender extension](https://extensions.blender.org/add-ons/modular-tree/)). Shown in Cinematic Cookie's [photoreal trees tutorial](https://www.youtube.com/watch?v=gD_AbaqzBl8). Browser-side alternative: [EZ-Tree](https://github.com/dgreenheck/ez-tree) (MIT, three.js, LODs, GLB export). | asset-tooling grows the Greyhaven trees with its own recipes (`greyhaven_trees.py`, the pines' whorls). A home-grown Geometry Nodes "TreeGen" is in review (asset-tooling#1104, #1105, #1115). | **MTree is the golden standard** (owner, 2026-12-13). asset-tooling grows the kits' trees with MTree in its Blender pipeline. TreeGen is brought up to MTree's capabilities later; it is not used for the kits first. The kit contract (levels, crowns, `_WIND`, impostors) stays as it is. |
| Trees: close-up bark | The same tutorial: PBR bark from [ambientCG](https://ambientcg.com) or [Poly Haven](https://polyhaven.com) (CC0), and displacement of the trunk base only. A spherical gradient around the foot masks the displacement, which is subdivided and faded into the undisplaced mesh. | Bark comes from the kits' own maps. | Bake the trunk-base displacement into the top level's mesh and normal map in asset-tooling; the coarser levels keep the normal map. |
| Trees: leaf-card shading | Spherified (crown-hull) normals on leaf cards: normals transferred from a hull around the crown, with two-sided foliage shading ([forum workflow](https://forums.unrealengine.com/t/leaves-cards-too-flat/74192), [Foliage Normals add-on](https://www.artstation.com/marketplace/p/npm21/blender-addon-foliage-normals)). | Done in render-engine as the crown volume (#342). | Keep it. |
| Trees: wind | Hierarchical per-branch wind: Crytek's vegetation animation ([GPU Gems 3 ch. 16](https://developer.nvidia.com/gpugems/gpugems3/part-iii-rendering/chapter-16-vegetation-procedural-animation-and-shading-crysis)) and Pivot Painter 2.0 ([Epic docs](https://dev.epicgames.com/documentation/unreal-engine/pivot-painter-tool-2.0-in-unreal-engine)). MTree exports Pivot Painter data. | Kits carry `_WIND` weights, and render-engine plays them back. | When trees move to MTree, derive `_WIND` from MTree's branch hierarchy rather than from new heuristics. |
| Trees: far levels | Octahedral impostors (Brucks 2018, used in Fortnite). | Done (render-engine#388, the kits' impostor levels). | Keep it. |
| Grass | Ghost of Tsushima's procedural grass: GPU-generated blades, per-blade shape and wind, view-space widening of edge-on blades ([GDC 2021, Eric Wohllaib](https://gdcvault.com/play/1027214/), [Stylized Station breakdown](https://www.youtube.com/watch?v=G8HH_pMKOhk)). | Done: render-engine's grass field follows it (`docs/vegetation.md` there). Medium by default (#208). | Keep it. |
| Rocks | **Scanned CC0 rocks**: Poly Haven's photogrammetry rocks, boulders and cliffs (the Namaqualand library and others, CC0, retopologised, with PBR maps; [polyhaven.com](https://polyhaven.com/models)). Use procedural rock generators only where no scan fits. | asset-tooling sculpts rocks procedurally (`nature_rock.py`, `crag.py`, the limestone rocks in Geometry Nodes, asset-tooling#1124), textured with Poly Haven maps. | asset-tooling builds the rock kits from Poly Haven scans (levels, collision, impostors) first. Procedural sculpting stays for shapes no scan has. |
| Moss on rocks and wood | Material moss: an up-facing world-normal mask times a moss mask, with triplanar moss maps, as in Unity's production-ready rock sample, where a "Deposition Moss" module puts moss on rock tops ([Unity sample](https://docs.unity3d.com/Packages/com.unity.shadergraph@17.2/manual/Shader-Graph-Sample-Production-Ready-Rock.html), [Godot shader](https://godotshaders.com/shader/triplanar-normal-mix-shader-detail-option/)). | render-engine has it (`StandardMaterial::moss`, #314). worldgen places moss patch meshes on rocks (#211). | #212: moss on rocks through the material, driven by worldgen's damp and shade fields. |
| Ivy | Thomas Luft's **IvyGen** growth algorithm: ivy grows over the target mesh, clinging and climbing ([Blender's IvyGen add-on](https://docs.blender.org/manual/en/4.0/addons/add_curve/ivy_gen.html), free). [Ivy Generator Controller](https://github.com/alexustexus/ivy-generator) is a free Geometry Nodes version (MIT). | asset-tooling's `ivy` kit has generic pieces (wall, corner, column), which worldgen fits onto buildings and trunks (#211). | If ivy should hug a particular building, asset-tooling grows it with IvyGen on that building's mesh and ships it with the building. |
| Vegetation placement | Horizon Zero Dawn's GPU procedural placement: layered density maps per asset type, ecotopes, dithered discretisation and footprints; data-driven, deterministic and locally stable ([GDC 2017 slides](https://www.guerrilla-games.com/media/News/Files/GDC2017_VanMuijden_GPUBasedProceduralPlacementInHorizonZeroDawn.pdf)). | Deterministic Rust placement in `worldgen-core` / `worldgen-forest` from the world's fields, with per-feature rules. | New placement (flowers, overgrowth, settlement dressing) is written as density layers plus a dithered or threshold pick in that style, not as new ad-hoc rules. |
| Tended land (lawns, later parks and squares) | Horizon Zero Dawn's density layers (above): one land-use layer the placement reads, fed by every source; Ghost of Tsushima's grass types as parameter sets over one blade system (Wohllaib, GDC 2021, above) for the lawn. | `worldgen-core`'s `land_use`: a tended value per lattice vertex (`ChunkSnapshot::tended`) from the houses' gardens; the grass field grows render-engine's `GrassSpecies::LAWN` there ([grass lab](grass-lab.md#mown-lawns-in-house-gardens-255)). | A settlement's parks, squares and yards add `TendedArea`s to `tended_areas`; no second grass renderer or per-source grass rule. |
| Terrain erosion | Stream-power fluvial erosion with thermal relaxation (Cordonnier et al. 2016, *Large Scale Terrain Generation from Tectonic Uplift and Fluvial Erosion*); real-time GPU hydraulic erosion on the virtual-pipe model (Mei et al. 2007, [Št'ava et al. 2008](https://www.cs.purdue.edu/homes/bbenes/papers/Stava08SCA.pdf)). | `worldgen-core`'s offline erosion is stream-power incision plus thermal relaxation (`docs/erosion.md`). | Keep it. A runtime variant follows the virtual-pipe papers. |
| WebGL 2 hitches: shader compiles and streamed uploads | Compile what a material can need when it loads, not at first draw: Unreal Engine 5's PSO precaching (UE 5.1+ docs, "PSO Precaching") and Unity's `ShaderVariantCollection.WarmUp`. Stream big buffers in slices within a per-frame byte budget, with a ring of staging buffers if needed ([OpenGL wiki, Buffer Object Streaming](https://www.khronos.org/opengl/wiki/Buffer_Object_Streaming)). | The mirror holds batches until their programs link and their uploads fit a per-frame budget (render-engine#558, #564, #571); worldgen sets 2 MiB a frame (docs/acceptance/mirror-upload-budget). Forest variants still link mid-flight, and a new grass page still goes up whole. | render-engine#575. |
| Ground texturing | Hex-tiled (stochastic) texturing, from Heitz and Neyret 2018 and Mikkelsen's practical hex tiling (2022). | Done (render-engine#550, #563; worldgen#204). | Keep it. |
| Rivers | Flow-advected water: two phase-offset flow layers, foam where depth meets the shore, and wave particles for rapids (Naughty Dog, *Rendering Rapids in Uncharted 4*, SIGGRAPH 2016; Vlachos, *Water Flow in Portal 2*, SIGGRAPH 2010). | render-engine's water (`docs/water.md` there) and worldgen's river surfaces. | Follow these talks for river work, for example foam along currents and rapids. |
| Settlements | Villages on arbitrary terrain: a road skeleton, interest maps, and parcels conquered along roads and slopes ([Emilien et al. 2012](https://perso.liris.cnrs.fr/egalin/Articles/2012-villages.pdf)). Building massing from modules with wave function collapse or model synthesis, as in Townscaper ([how Townscaper works](https://www.gamedeveloper.com/game-platforms/how-townscaper-works-a-story-four-games-in-the-making)). | Houses come from the outpost kit's compositions, placed by `worldgen-core`. | The settlements slice follows Emilien et al. for layout and the kits' modules for buildings. |

## Golden-standard tools per asset type

The owner (2026-12-13): "I don't want to start at 0. That time is over."
- **The baseline.** For each kind of asset, a recognised existing tool or Geometry Nodes setup is the starting point. asset-tooling runs it in its pipeline, and the kit contract stays the same for worldgen.
- **Our own tooling** improves on that tool afterwards; it never replaces it from scratch.
- **Picking a tool.** Prefer free or open-source tools that can be scripted headless in Blender. A GPL add-on is fine: what it generates is not GPL. The license has to allow shipping what it generates.
- **No paid tools** (owner, 2026-12-13). Free and open tools only. A paid tool may still serve as a visual reference, but we don't buy it or ship its output.
- **Golden tests.** An asset library we cannot ship (unclear or non-commercial licence) may serve as a golden test: we compare what our pipeline makes against it. We then replicate the look with free tools, or find other sources. Its files never go into a kit.

| Asset | Golden standard | Licence and cost | Notes |
| --- | --- | --- | --- |
| Trees | [MTree / Modular Tree](https://github.com/GoodPie/modular_tree) | Add-on GPLv3, core MIT (`modular-tree` on PyPI); free | Chosen. Oak, pine and willow presets; procedural leaves (superformula outline, space-colonised veins); Pivot Painter 2 wind export. LODs, glTF export and UVs are not documented: check them before relying on them. Reference outside Blender: [EZ-Tree](https://github.com/dgreenheck/ez-tree) (MIT; LODs, GLB). |
| Bushes, shrubs, hedges | MTree (short trunk, dense branching), with Kammerbild's [customisable bush in Geometry Nodes](https://80.lv/articles/tutorial-generating-a-customizable-bush-with-geometry-nodes) (free project file) and [BushDraw](https://blenderartists.org/t/bushdraw-thread-a-geometrynodes-tool-for-quick-shrubs-and-hedges/1387466) for hedges (free version) | Free | Hedgerows (#203) come from BushDraw-style strokes. |
| Ferns | 5agado's (Alex Martinelli) [procedural fern Geometry Nodes](https://80.lv/articles/generate-procedural-fern-like-plants-in-blender) | Name your price, no stated restrictions; check the Gumroad page | Recursive fronds, leaf roll and noise. |
| Grass tufts and meadow clumps (kits) | Blender Studio's grass tuft generator in [Geometry Nodes From Scratch](https://studio.blender.org/training/geometry-nodes-from-scratch) | Free, official Blender training | The kit's clumps only. Field grass stays render-engine's Ghost of Tsushima field. |
| Leaves and leaf cards | MTree's procedural leaves; [Leaf Gen](https://extensions.blender.org/add-ons/leaf-gen/) for cards from scanned leaves | Free (Blender extensions are GPL) | Leaf textures from Poly Haven or ambientCG scans. |
| Flowers and small plants | Poly Haven's CC0 plant scans first; otherwise a Geometry Nodes flower setup built on the fern and grass-tuft graphs | CC0 | Graswald's free library (145 ground-cover species, [CG Channel](https://www.cgchannel.com/2024/04/download-all-of-graswalds-3d-plants-for-free/)) is a **golden test only**, because its commercial licence is contested. Compare our flowers and ground plants against it, then replicate them with free tools or find CC0 sources. None of its files ship. |
| Ivy and vines | Thomas Luft's **IvyGen** algorithm, via [Blender's IvyGen add-on](https://docs.blender.org/manual/en/4.0/addons/add_curve/ivy_gen.html), and [Ivy Generator Controller](https://github.com/alexustexus/ivy-generator) (MIT, Geometry Nodes) | Free | The kits' ivy pieces, and ivy grown on the building kits. Baga Ivy, the paid community standard, serves as a visual reference only. |
| Moss (geometry, close-ups) | Mossify's [free demo](https://80.lv/articles/mossify-a-free-procedural-moss-generator-for-blender) (Geometry Nodes, by Nino DefoQ) | Free demo only; check its terms before shipping its output | Only for hero close-ups. Moss at a distance is material moss (render-engine #314, worldgen#212). |
| Rocks, boulders, cliffs | **Scans:** [Poly Haven](https://polyhaven.com/models) (CC0, including the Namaqualand library), [OpenGameArt's CC0 photogrammetric rock](https://opengameart.org/content/free-photogrammetric-rock) and the [CC0 "Scanned Rocks" pack](https://bazaar.blendernation.com/listing/scanned-rocks-asset-pack/) | CC0 | No open-source procedural rock generator stands out. The free Geometry Nodes ones are stylised or low-poly (ToastyCat's, YASRG), so scans are the standard and procedural sculpting fills gaps only. |
| Bark, ground and stone materials | [Poly Haven](https://polyhaven.com/textures), [ambientCG](https://ambientcg.com) | CC0 | Already used (Poly Haven rock and fir maps in asset-tooling). |
| Levels of detail | [meshoptimizer](https://github.com/zeux/meshoptimizer) simplification | MIT | Already in asset-tooling. |
| Impostors | Ryan Brucks' octahedral impostors ([shaderbits, 2018](https://shaderbits.com/blog/octahedral-impostors)), as in Epic's Impostor Baker and the open [Godot Octahedral Impostors](https://github.com/SIsilicon/Godot-Octahedral-Impostors) | Reference | render-engine draws Brucks' layout; asset-tooling bakes it (`lod_impostor.py`). |
| Scattering inside an asset (a rock with moss and plants, a hedge) | [Gscatter](https://bazaar.blendernation.com/listing/gscatter-by-graswald/) (free Geometry Nodes scatter add-on) | Free | Only for building composite kits. World placement is worldgen's, following Horizon Zero Dawn (above). |

## Free asset sources (CC0)

Use these before modelling something by hand:
- [Poly Haven](https://polyhaven.com): models, textures and HDRIs, CC0, including scanned rocks and plants.
- [ambientCG](https://ambientcg.com): PBR materials, CC0.

Record where each asset comes from in its kit's `lineage.json` (asset-tooling).

## Local Studio previews

The [Studio workflow](https://github.com/moritzbrantner/procgen-studio/tree/main/projects/geometry) uses [IRCSS French Houses](https://github.com/IRCSS/Blender-Geometry-Node-French-Houses) for the building, [Modular Tree](https://github.com/GoodPie/modular_tree) for branches and leaves and [Infinigen2 presets](https://github.com/princeton-vl/infinigen/tree/3a33ea7191a9cece395eb572ee6136643b3c2a80/src/infinigen2/objects) with [A.N.T. Landscape](https://github.com/blender/blender-addons/tree/main/ant_landscape) for the boulder, cliff, riverbed and mountain. These previews leave the rolling kits and runtime terrain generation unchanged.

For optimized runs, asset-tooling combines [Blender Decimate](https://docs.blender.org/manual/en/latest/modeling/modifiers/generate/decimate.html) and [meshoptimizer](https://github.com/zeux/meshoptimizer) with its [kit LOD policy](https://github.com/moritzbrantner/asset-tooling/blob/main/docs/levels-of-detail.md). The viewer uses render-engine's projected bounding sphere thresholds and the same complementary dither transitions as worldgen-forest.

## Furnished buildings

The [ordinary buildings](buildings.md) use Asset Tooling's Outpost timber
floor and the [Studio garden workflow](https://github.com/moritzbrantner/procgen-studio/blob/main/projects/geometry/garden.workflow.json)
with [Infinigen](https://github.com/princeton-vl/infinigen) seating, tables
and plants. The snapshot uses furniture LOD1 and foliage LOD2. File hashes,
resource paths and licenses travel with the snapshot in
`apps/web-three/interior-kit`. Rebuild from adjacent producer checkouts
with the documented Blender and Infinigen prerequisites installed.

```bash
(cd ../asset-tooling && bun scripts/build-outpost-floor.ts --out /tmp/world-floor)
run=$(cd ../procgen-studio && bun src/cli.mjs bake --project projects/geometry/project.mjs \
  --workflow projects/geometry/garden.workflow.json --lods --out "$PWD/artifacts/world")
bun apps/web-three/scripts/interior-kit.ts import /tmp/world-floor/bundle "$run/lods"
# Use the fetched Outpost descriptor. Rebuild whenever the inputs change.
bun ../asset-tooling/scripts/kit-collision.ts apps/web-three/interior-kit/collision-recipe.json \
  apps/web-three/public/kits/outpost/descriptor.json apps/web-three/interior-kit \
  crates/worldgen-core/data/collision.json
bun apps/web-three/scripts/interior-kit.ts install apps/web-three/public/kits/outpost
```

The importer selects the producer variants and verifies their SHA-256 digests.
For a new furnishing, include its workflow key and selected variant there,
declare its shape strategy and axis in `collision-recipe.json`, then add its
key to `Furnishing` and place it in the shared plan. The installer checks the
descriptor, recipe and model manifest against the baked catalog before use. The kit reader handles meshes and materials in every renderer.
