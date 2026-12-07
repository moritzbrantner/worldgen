# Grass Lab (#78), first slice

A dense, terrain-following meadow as a showcase and test bench for grass rendering. It replaces the synthetic 384-cone compute ground-cover experiment (#12). Generation is untouched: the meadow is a renderer-owned visual expansion of the streamed chunk snapshots (`apps/web-three/src/world/meadowBlades.ts`, drawn by `Meadow.tsx`). It reads only the drawn surface and the ecological fields `worldgen-core` already emits.

## Placement

- **Tufts on a world-space grid.** Candidates sit on a grid of 4 × 4 cells per m², each a tuft of four blades, so densities run up to 64 blades per m². A cell's position jitter, rank, yaw and size are hashed from its global integer index. A tuft is therefore the same whatever chunk LOD, build order or density produced it, and every cell belongs to exactly one chunk.
- **Coverage from the snapshot.** It is the biome (plains full, forest floor, tundra, drylands, alpine progressively sparser), scaled by moisture, zero under water and thinning above about 35° of slope. It is interpolated across each lattice cell, so sparse and dense patches blend.
- **Nested density.** A candidate with rank `r` exists at density `D` where `r < D / 64 × coverage`. Lower densities and sparser patches are subsets of denser ones, never different tufts.
- **Terrain-following.** A tuft's root is the drawn mesh's height. That is the chunk's own lattice, split along the same `b`–`c` diagonal as its triangles, so tufts stand on what is drawn at that LOD.

## Near, mid and far fields

- **Fields.** Measured from the player's feet, not the camera (the MMORPG #1039 lesson), the fields end at 35 %, 70 % and 100 % of the coverage distance. They keep all, 45 % and 18 % of the tufts, then none.
- **Transitions.** Each transition is a smoothstep across the transition width. A tuft's local rank `u = r / (D / 64 × coverage)` is the share at which it leaves, so the fields nest: moving away only removes tufts, in a fixed order.
- **No pops.** A leaving tuft dissolves over a narrow rank band with a screen-door dither. It never shrinks or sinks, which was the #930 / #1040 lesson.
- **Coverage kept.** Blades left in a thinner field widen (up to 2.4×), so ground coverage reads the same. Far blades flatten toward the turf's colour.
- **Per-chunk prefixes.** Each chunk keeps its tufts sorted by `u` and draws the prefix its nearest point can show (`drawnBlades`). The shader thins the rest per tuft.
- **Bounded builds.** Chunks are built nearest first, at most two per frame, once they come within coverage. They are released when they leave the plan, change density, or move 24 m beyond reach.

Roots take the ground's colour and tips a lighter green. Wind bends blades quadratically toward a fixed direction, with gusts travelling across the field.

## Settings

All of these are session-scoped and live under **Grass Lab** in the settings menu (#77):

| Setting | Range | Baseline | Applies |
| --- | --- | ---: | --- |
| Grass | on / off | on | at once |
| Blade density (blades/m²) | 2–64 | 24 | staged, **Apply** rebuilds every chunk |
| Blade height (cm) | 10–120 | 45 | at once (uniform) |
| Coverage distance (m) | 12–90 | 45 | at once (uniforms, incremental builds) |
| LOD transition width (m) | 2–30 | 10 | at once (uniform) |
| Wind (m/s) | 0–15 | 3 | at once (uniform) |
| Diagnostic view | on / off | off | at once: frozen wind, tufts coloured by field (near green, mid yellow, far red) |

- **Presets.** Performance is 12 blades/m², 40 cm, 30 m and 8 m; baseline is 24, 45, 45 and 10; quality is 48, 50, 70 and 14. A preset applies atomically with `preset` provenance.
- **URL switches.** `?grass=off|on|performance|baseline|quality|diagnostic` pins the meadow for one page load. `?look=yaw,pitch` (degrees) sets a repeatable view direction.
- **Diagnostics.** `?diagnostics=1` shows the path, resident chunks, blades drawn of blades built, and the last and largest chunk build time.
- **Compute path.** There is no compute-path control: only instancing is implemented, and it draws on WebGPU and WebGL 2 alike. GPU-driven expansion and culling wait until profiling shows instancing is the limit (below).

## Measurements

`apps/web-three/scripts/grass-lab.py` against the built app, headless Chromium 159 on the RTX 3060 Ti (Vulkan), 1280 × 720, frame rate uncapped. It runs the square benchmark route: 13 m/s across chunk edges, turning at the corners, the camera 6° down. Two interleaved rounds of 40 s per case, 2026-12-07, on a machine shared with other agents' builds:

| Case | Frame p50 (ms) | Frame p95 (ms) | Blades drawn (p50) | Blades built (max) | Resident chunks | Largest chunk build (ms) |
| --- | --- | --- | ---: | ---: | ---: | ---: |
| WebGPU, meadow off | 1.7, 2.0 | 9.7, 9.3 | 0 | 0 | 0 | — |
| WebGPU performance | 1.5, 1.6 | 2.5, 9.7 | 57 k | 294 k | 8 | 15.8–17.4 |
| WebGPU baseline | 1.7, 1.5 | 10.8, 9.8 | 192–198 k | 688 k | 9 | 31.0–36.1 |
| WebGPU quality | 2.2, 1.7 | 10.1, 9.3 | 651–658 k | 2.01 M | 14 | 66.2–66.4 |
| WebGL 2, meadow off | 3.7, 1.3 | 12.5, 13.4 | 0 | 0 | 0 | — |
| WebGL 2 baseline | 1.6, 1.3 | 6.6, 8.5 | 200–201 k | 688 k | 9 | 23.3–38.0 |

- **Frame time.** At this resolution the meadow's own cost is within the noise. Medians stay at 1.3–2.2 ms with and without it, even at 650 k drawn blades (about 2 M triangles), so isolated GPU time could not be separated from the frame. The p95s come from the shared machine. The whole scene stays far inside the 16.7 ms of 60 FPS on this GPU, a development goal and not a guarantee.
- **Generation and upload are the cost.** A chunk's tufts are built on the main thread: 16–17 ms per chunk at performance, 31–36 ms at baseline, 66 ms at quality. At most two builds run per frame, so streaming into new chunks gives single long frames. That is the next thing to move: into the generation worker, or spread over frames.
- **Memory.** A tuft takes 36 bytes of instance data. Baseline holds 172 k tufts (688 k blades, about 6 MB); quality holds 502 k tufts (2.0 M blades, about 18 MB) in 14 resident chunks.
- **Streaming.** The world cache stayed at 96 and the generation queue drained in every run. A queue of 19–20 appeared in one sample at a diagonal crossing, as without the meadow.
- **Stability.** Standing at the spawn, turning the camera to 0°, 90°, 180° and 270° drew exactly 189 880 of 641 172 blades each time. Two reloads gave the same counts: the fields follow the player, and placement is deterministic.
- **Captures.** Near, mid, far and horizon views are captured on WebGPU, WebGL 2 and in the diagnostic view, plus a 24 s route video. They are evidence, not in git (`artifacts-wg/78/lab/` on the development machine). The two backends draw the same meadow.

`tests/meadow.test.ts` checks determinism and identical tufts at any chunk LOD, that blades stay inside their own chunk, nested densities and sparse patches, roots on the drawn `b`–`c` triangles, water and slope clearing, rank order, and that the distance fields never grow and change smoothly. `tests/settings.test.ts` covers staged density, live values, bounds, presets and the URL switch.

## Not in this slice

- Building tufts off the main thread, the measured cost above.
- GPU-driven expansion and culling, which profiling has not yet justified at these counts.
- Sprint, reversal and walking measured separately rather than as the one benchmark route.
- A real-browser hand check of motion; the route video is headless.
- Tuning the look against the terrain palette: the plains turf is pale, so the meadow reads pale green.
- Any reusable render-engine slice. No reusable renderer work was demonstrated yet, so none is proposed.
