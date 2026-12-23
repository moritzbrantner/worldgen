# Minimap and map

The page shows a minimap in its bottom-right corner, and `M` opens a large map of the terrain
the player has explored (#195). Both lanes show it the same way, because it is 2D UI over the
canvas and draws nothing in the 3D frame. The native viewer has no map.

## What it shows

- **Tiles from generation.** Each 64 m streamed chunk has a 32 × 32 map tile (2 m a pixel),
  drawn in Rust by `worldgen_core::TerrainSurface::map_tile` (`crates/worldgen-core/src/map.rs`)
  from the same sources the chunk snapshot uses: the surface sampler (height, slope, biome,
  water), the scenery lattice's trees and the chunk's building. The colours are:
  - ground: rock, snow and sand by the mesh's own height and slope rules, and the shore's gravel;
    elsewhere the biome, in the colours of the grass the world grows on it;
  - hillshade from the surface normal, lit from the north-west;
  - water, shallow to deep, wherever the snapshot has water;
  - tree crowns, broadleaf or conifer, for every tree the snapshot places;
  - the settlements' plan (#259): the ways by surface (#266: gravel light grey-beige, trodden
    earth brown, a grass track's middle track green), and the plots by use, house plots sand,
    gardens light green, meadow mid green, the village green bright green, each plot's edge a
    shade darker;
  - every house's footprint, in its roof's colour, whichever chunk owns the house.

  A tile is a pure function of the world, the chunk and the tile size. It does not depend on the
  chunk's level of detail, so the map is the same at every distance it was streamed at.
  `worldgen-wasm` exposes it as `map_tile` (text seeds) and `SeededChunkGenerator.map_tile`
  (seed specs). Tests check that tiles are deterministic and do not depend on order, that a
  pixel is water exactly where the snapshot's vertex at its centre is, that every tree and
  building of the snapshot appears on the tile and a roof only where a house stands, that a
  village's roads, plots and houses appear, and that neighbouring tiles meet without a seam.
  `cargo run --release -p worldgen-core --example settlement_map -- OUT.png` stitches the tiles
  of a region into one picture ([settlements](settlements.md#first-look-259)) through
  `TerrainSurface::map_image`, as the [Studio producer](studio-producer.md) does.
- **Explored chunks in the page.** The chunks within two chunks (Chebyshev) of the camera's
  chunk count as explored. That is the 5 × 5 square streamed at resolution 16 or better. The
  page keeps them per world key (`seed:<text>` or `spec:<id>`) in `localStorage`
  (`worldgen.map.explored.v1:<key>`), saving every 2 s and when the world changes. A reload
  keeps them; a new seed starts dark. Benchmark runs do not save them. A seed edit keeps the
  exploration and draws the tiles again. Unexplored ground stays dark, and an explored chunk
  whose tile is still being drawn is grey.
- **Minimap.** North-up, 2 m a CSS pixel (about 350 m across), with the player's position and
  heading as an arrow, a north mark and a scale bar.
- **Map (`M`).** Opens centred on the player, zoomed to fit the explored area. Drag to pan, use
  the wheel or `+`/`−` to zoom (0.25 to 16 m a pixel), and Centre returns to the player. `M` or
  `Esc` closes it. `M` works with the pointer locked: the map frees the pointer while it is
  open, and closing it with `M` locks the pointer again. `M` does nothing while a text field
  (the seed input) or the settings or seed dialog has the focus, or while it is held down.

## How it runs

- A worker of its own (`src/map/mapTile.worker.ts`) draws the tiles, nearest to the player
  first, with two requests at a time. The chunk generation worker and its queue are untouched.
- `MapPose` copies the camera's ground position and heading into a plain object once a frame.
  The minimap reveals chunks, asks for tiles and redraws at 5 Hz on a 2D canvas. The open map
  redraws when it is dragged or zoomed, or when the pose or tiles changed at that rate. None of
  this state is React state.
- The diagnostics overlay (`?diagnostics=1`) has a `map:` line: tiles drawn of the explored
  chunks, and the worker's median milliseconds per tile.

## Cost

Measured on 2026-12-12 on the development machine (RTX 3060 Ti, headless Chromium, 1280 × 720,
seed `green hills`):

- **Tile generation, per chunk.** Natively (`cargo run --release -p worldgen-core --example
  map_tiles`, the 49 chunks around the origin), a tile takes 6.3 ms median and 8.6 ms p90 on one
  thread. Generating the same chunk at resolution 32, the nearest band, takes 7.7 ms median and
  14.4 ms p90. In the page's wasm worker (`map-smoke.py`, 128 tiles each), it takes 5.3 ms median
  and 7.2 ms p90 on the WebGPU run, and 5.5 ms median and 10.4 ms p90 on the WebGL 2 run. The
  worker is not the generation worker, so streaming does not wait for tiles.
- **Frame time.** The frame intervals over the river route's flight
  (`?route=river&routeHold=1`, uncapped: `--disable-gpu-vsync --disable-frame-rate-limit`), with
  `main` before this change and with the map, which revealed and drew about 140 tiles during
  the flight. Runs alternated before and after under the GPU lease, two rounds per lane.

  | Lane | Before, median per round | After, median per round |
  | --- | ---: | ---: |
  | WebGPU | 2.8, 2.6 ms | 2.9, 2.7 ms |
  | WebGL 2 | 10.0, 7.2 ms | 6.9, 8.6 ms |

  The fastest runs are 2.6 ms before and 2.7 ms after on WebGPU, and 7.2 ms before and 6.9 ms
  after on WebGL 2. Each spread (0.2 ms, and 1.7 to 2.8 ms) is wider than the difference, so
  frame time is unchanged within noise. The numbers are **contaminated**: Brave's GPU process
  and Blender were using the GPU before and after the runs.

## Evidence

`apps/web-three/scripts/map-smoke.py` checks, on both lanes and on seed `green hills`, that
exploring reveals tiles, that `M` and `Esc` open and close the map, that `M` is ignored in the
seed input, that a reload keeps the exploration and that a new seed starts dark. It saves the
screenshots in [acceptance/minimap](acceptance/minimap). The exploration is the river route's
flight up to the `house` acceptance view (`?route=river&routeHold=1`), which reaches the views
in a repeatable time; walking from the spawn is `scripts/walk-smoke.py`'s check (#200).
