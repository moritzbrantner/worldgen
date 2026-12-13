# Browser chunk transfer (#29)

How a chunk travels from `worldgen-core` to the renderer, and which copies remain.

## Ownership and copies

1. **WASM → worker.** `worldgen-wasm::chunk_to_js` returns the browser's `ChunkSnapshot`. Each per-vertex and index buffer (positions, normals, colours, climate channels, water, caves, indices, biomes) is copied once out of WASM linear memory into its own JS-owned typed array (`Float32Array`, `Uint32Array`, `Uint8Array`). This copy is the ownership boundary: the Rust `Vec`s are freed when the call returns, and a view into WASM memory would be invalidated by the next allocation that grows it. Coordinates, config and the instance lists (trees, shrubs, rocks) stay small `serde_wasm_bindgen` objects.
2. **Worker → main thread.** `generation.worker.ts` posts the snapshot as it is and transfers every typed array's buffer (`chunkBuffers`). Transfer moves the buffers without copying them.
3. **Main thread → render lane (#123).** Terrain needs its four LOD skirts appended, so `terrainMesh` copies positions, normals, colours and indices once into typed arrays sized for the skirts (and applies the `?debug=` colours there, never to the snapshot). On WebGPU (`webgpuLane.ts`) every array is copied once more into `apps/web-render`'s wasm memory (`Payload`), where render-engine builds the layer meshes (flat-shaded overhangs, water with its depth as vertex alpha) and uploads them, terrain as compact vertices. On WebGL 2 (`mirrorLane.ts`, #193) the arrays are posted (structured-clone copies) to the composition worker, which builds the same `Payload` into a mirrored `World`; its changes come back as one transferred buffer a frame, and three-lighting's `WorldMirror` copies them into three.js geometry, uploaded at the next draw. Before #123, three.js's `WebGPURenderer` drew the transferred water and overhang arrays as they were.

The snapshot's arrays are read-only after transfer. `activeChunks` reads positions for ground heights and the physics probe passes them to its own WASM module, which copies them in.

Before #29 the chain materialised every buffer three more times: `serde_wasm_bindgen` built a JS array of boxed numbers per buffer, the worker copied each into a new typed array, and `Terrain.tsx` turned positions, normals, colours and indices back into JS arrays with `Array.from` before building new typed arrays.

## Measured

`apps/web-three`'s path, both ways, run under Bun (JavaScriptCore, not a browser) with the two adapter builds side by side: 12 demo chunks (240 units, resolution 128) of seed `same seed`, interleaved rounds on the shared, thermally capped development machine, 2026-12-07. Medians per chunk, from the three quietest rounds of each path:

| Step | Before | Now |
| --- | ---: | ---: |
| WASM call (generation and conversion) | 75.1–76.8 ms | 62.6–63.1 ms |
| Worker typed-array conversion | 2.5–2.7 ms | none |
| Transfer (`structuredClone` with the buffers) | 0.54–0.59 ms | 0.58–0.62 ms |
| Main-thread terrain arrays with skirts | 6.1–6.5 ms | 0.51–0.66 ms |

So a demo chunk costs the worker about 13 ms less (the JS arrays `serde_wasm_bindgen` built) and the main thread about 6 ms less per integrated chunk. At resolution 32 the main-thread build falls from 0.47–0.49 to 0.03–0.06 ms. Contended rounds were up to twice as slow on both paths. The output is identical: the benchmark compares every field of both builds, and `tests/terrainMesh.test.ts` checks the skirt builder against the array-based one bit for bit.

The benchmark script and its output are evidence, not in git (`artifacts-wg/29/bench/` on the development machine).

## Remaining

- Generation itself dominates the WASM call; what is left of the conversion is one copy per buffer (`docs/terrain-surface.md` has the generation cost).
- Terrain collision is a Rapier heightfield built from the transferred positions ([terrain collision](terrain-collision.md)), no longer a trimesh of a geometry clone.
- Frame time in a real browser was not measured for this change.
