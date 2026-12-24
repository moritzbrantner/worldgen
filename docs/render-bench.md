# Rendering and gameplay benchmarks

Use the [route matrix](../scripts/render-bench.json) to answer three questions.
Does the renderer keep up with a 60 Hz frame? Do chunks arrive in time?
Does a player standing still, turning or sprinting see the same cost as a
fast camera flight? Inspect both the absolute budget and the change from a
known build. A stable regression baseline can itself miss the frame target.

## Reference result

On Worldgen `a646eed` at 1080p with an RTX 3060 Ti and Ryzen 7 5700X,
the WebGPU river flight missed the 16.67 ms target in both runs
(22.3–23.8 ms p95 callback interval). WebGL 2 straddled it at 16.6–17.4 ms.
Both browser renderers exceeded the CPU budget on the flight. Expect
`--strict` to fail on that reference. Native river GPU p95 stayed below
6.8 ms, but 71–72 of 1,800 poses had outstanding chunks. Check streaming
separately before treating GPU headroom as smooth traversal.

## Workloads

| Case | Input | What it exercises |
| --- | --- | --- |
| `river-field` | Native High, medium grass field | Outdoor lighting, streamed terrain, vegetation, water and buildings |
| `river-kit` | Same poses with kit patches | Coverage and cost of the alternate vegetation path |
| `valley-1m` | Native geological valley, one million source triangles | Terrain LOD, retained meshes, worker and upload pressure under plain lighting |
| `webgpu`, `webgl2` | Chromium, medium field grass | The river route through each browser renderer, with separate browser startup and stills |
| `webgpu-orbit`, `webgl2-orbit` | Stationary player, two turns in 16 s | Visibility changes without crossing a chunk boundary |
| `webgpu-reverse`, `webgl2-reverse` | 12 s sprint, direction switches every 6 s | Actual player, Rapier, chunk changes and revisiting the same ground |

The first five cases are the default. The [scene acceptance route](scene-acceptance.md)
and [valley route](valley-route.md) provide 1,800 deterministic poses each at
1920 × 1080. The ordinary world adds 120 samples each at water, grass, rock,
house, landscape and a close forest floor at `-100,-80,180,-14`. The browser
also measures the four flight stills. The house camera moved in #247 to show the
nearest building through a clear sightline. Start a fresh reference with
both rounds on the new camera before comparing timings or pixels. The
archived `routes.json` predates recorded browser poses. The comparison
rejects changed or unmatched camera data. The separate player cases are
unaffected.

The player cases drive the [existing input routes](../apps/web-three/src/player/benchmarkRoutes.ts)
on green hills. After the player is released and a four-second warmup,
the script reads frame work once per animation callback and samples the
diagnostic HUD roughly four times a second. Elapsed time drives input.
Collision and load time can change the exact path. Check path length
before attributing a speedup to a renderer change. A sprint must cover more than 10 m in each direction. An orbit must
stay within 1 m of travel and vary its draw count.

## Run locally

Use Linux with an NVIDIA GPU, `nvidia-smi`, `heavy`, the sibling Render Engine
[timing lease](https://github.com/moritzbrantner/render-engine/blob/main/scripts/gpu-timing.sh)
and the [fetched game kits](scene-acceptance.md). Build from a clean checkout
with the same inputs for both applications. Keep the results outside the
repository. From the Worldgen root run

```sh
cargo build --release -p worldgen-wgpu-viewer
uv run --with playwright python -m playwright install chromium
(cd apps/web-three && bun install --frozen-lockfile && bun run build)
(cd apps/web-three && bun node_modules/vite/bin/vite.js preview --host 127.0.0.1 --port 4173 --strictPort)
```

Leave Vite running in that terminal. Use another terminal at the same root.
The collector acquires both GPU locks **for each case**. Run the collector
directly to avoid taking either lock twice. The browser runner uses the
cached Playwright installation offline. Each subprocess has a six-minute
timeout after acquiring the locks.

```sh
out=$(mktemp -d)
url=http://127.0.0.1:4173/
python3 scripts/render-bench.py "$out/routes" --url "$url"
python3 scripts/render-bench.py "$out/player" --url "$url" \
  --cases webgpu-reverse webgpu-orbit webgl2-orbit webgl2-reverse
```

For native-only work omit the browser setup and select `--cases river-field
river-kit valley-1m`. Use `--binary` for a different release executable.
The run directory must be new. A contaminated timing, a failed browser
lane, missing counters or incomplete samples stop collection. Preserve
the failed case directory elsewhere and repeat the original command with
`--resume`. Previously completed cases must pass validation and the input
record must match. Rebuild and start a fresh run if the app changed.

The timing lease lists compute clients before and after each job. Keep
the desktop idle. The checked-in reference used the timing script’s
desktop exclusions plus Signal Desktop’s GPU process. The exact
`GPU_TIMING_IGNORE` expression is recorded in each reference. Differences
in that filter are reported when comparing. Never exclude another workload.
The lease cannot detect a job that starts and stops entirely between probes.

## GPU timing on a shared machine

Several agents in different repositories share the development machine's GPU, and timings taken
while another session renders are not comparable (runs swung by up to 60 % on 2026-12-08). Every
GPU timing, whether frame times, route timings or an A/B run, therefore takes the machine-wide
lease that render-engine's `scripts/gpu-timing.sh` takes (render-engine#349). The collector above
takes it itself. For any other command, build first and then wrap only what is measured:

```sh
flock "$HOME/.cache/gpu-timing.lock" <command>
```

- Renders, builds and tests take no lease.
- Before and after, list the GPU's other compute apps with
  `nvidia-smi --query-compute-apps=pid,process_name --format=csv,noheader`. If any besides the
  desktop's ran, report the numbers as contaminated.
- Alternate before and after runs, and quote the fastest of each side with the spread.

## Review and compare

Keep `inputs.json`, the per-round commands, logs, CSV files and route reports
together. Browser PNGs remain local. The compact [route baseline](benchmarks/routes.json)
and [player baseline](benchmarks/player.json) store both rounds, the hardware,
browser version, engine pins, asset manifest digests and workload definitions.
The first round follows the selected order and the second reverses it.
Use the same order and the same desktop workload across builds. For a close
A/B decision, alternate builds as well and repeat. These are local measurements,
not portable performance guarantees.

```sh
# Capture the reference separately with the same cameras, build settings and cases.
python3 scripts/render-bench.py "$out/routes" --report-only --baseline "$reference/routes/summary.json"
python3 scripts/render-bench.py "$out/player" --report-only --baseline docs/benchmarks/player.json
python3 scripts/render-bench.py "$out/routes" --report-only --strict
```

- `summary.md` shows best and worst readings. `summary.json` retains each
  round. `comparison.json` contains fastest-to-fastest deltas in original
  units. Costs are lower-is-better. Coverage, path length and callback
  counts are context, not optimization goals.
- A comparison requires identical cases, device, CPU, driver, browser,
  plan and budget. Use `--allow-kit-changes` **only** for intentional asset
  changes. Inspect the changed kit list and coverage before interpreting
  the timings. Never silently replace a reference after a failure.
- Exit 2 means invalid evidence or invocation. Exit 1 means a regression,
  or an absolute warning with `--strict`. Exit 0 without `--strict` can
  include absolute warnings. Regression thresholds in `limits` are pairs of
  relative fraction and absolute floor. Both must be exceeded by the
  fastest candidate relative to the slowest baseline round. These initial
  noise tolerances are review choices. Recalibrate with repeated clean runs
  on the reference machine. Hosted CI tests the comparison logic only.
- Native CPU and timestamp GPU p95 each have a 16.67 ms budget. The native
  river cases also use the existing [vegetation limits](grass-lab.md),
  including minimum forest and grass coverage. CPU and GPU can overlap.
  Adding their p95s does not produce frame latency.
- Browser CPU is renderer work. Flight intervals cover **all** uncapped
  animation callbacks, including callbacks between paced poses. Pose CSVs
  contain one sample per route pose. WebGPU still costs are timestamp
  measurements. WebGL 2 still costs are synchronized wall time. Native
  close-view costs are medians. Keep each comparison within its own lane.
- Missing frames count poses with at least one requested chunk unavailable.
  A fallback may already cover the ground. Inspect the CSV and captures
  before concluding there was a visible hole. Player counters check the
  49 active, 96 cached and 9 collider limits at sampled instants. Queue
  maxima alone cannot establish sustained growth.
- Startup, worker latency, upload, RSS and resident upload bytes have distinct
  meanings. Neither upload bytes nor RSS measures total VRAM. Inspect each
  raw report for device-specific memory counters and pass timings.

## Check native terrain coverage

Run the timed matrix with `--cases river-field river-kit valley-1m --strict`.
Read each round’s `frames.csv` in order. A settled `--capture` drains the queue
before readback and cannot establish coverage in flight.

| Counter | What each position means |
|---|---|
| `missing_chunks` | No resident LOD for the desired position. |
| `fallback_chunks` | A different near LOD is on screen there. |
| `absent_chunks` | No near LOD is drawn there, including a ready chunk waiting for the far mesh to change. |
| `uncovered_chunks` | Neither mesh covers the footprint. This includes outgoing holes in the uploaded far mesh, even outside the new desired set. |
| `resident_chunks` | All cached meshes, including inactive ones. |

These counts overlap. A nonzero uncovered count fails strict mode. The check
uses the uploaded far mesh’s cutouts and extent before frustum culling. It
does not measure individual triangles, seam cracks or perceptual popping.
Old archives without coverage columns support timing comparisons only.
The GPU test `handover_keeps_ground_under_the_uploaded_cutout` removes both
near LODs, checks the exposed clear pixel and verifies the far mesh fills it.

The runtime warms one ring only when the edge is visual and the profile
budget fits it. Native cache entries own mesh resources. Selection activates
instances only for the displayed footprint. When the far worker trails a
move, preserve its border resolutions until the replacement mesh arrives.
Use `--no-prefetch` on a native route to isolate that handover from warming.
Watch initial load, total uploads and fallback frames too. Cold starts,
teleports and sustained motion faster than generation can still exhaust
available coverage.

## Diagnose slow moving frames

Open the lane’s `frames.csv` alongside the route report. Filter the rows
where `cpuMs` or `intervalMs` exceeds 1000/60 and inspect the same rows
across stages. A slow submission can move between API calls when the GPU
queue backs up. Check the end-to-end interval after every change.

- WebGPU splits CPU work into scene and view updates (`composeMs`), renderer
  preparation (`prepareMs`) and encoding through submission (`encodeMs`).
  `instanceUploads` counts destination ranges. `uploadBytes` counts the
  renderer's tracked uploads including clean rows between edits. These are
  separate from streamed chunk handover in the report's `uploads`.
  Check both. In #245, staging instance edits brought frame times under
  budget while mesh writes still blocked chunk handover. The engine now
  stages large mesh transfers across vertex streams and indices as well.
- WebGL 2 records mirror edits (`applyMs`), upload and program preparation
  (`prepareMs`) and drawing (`renderMs`). Inspect `heldUploadBytes`,
  `grassPending` and `compiles` before attributing a spike to a layer.

Keep every camera pose and compare the number of animation callbacks and
drawn frames. A faster callback that only repeats the previous image can
misrepresent player experience. See the [coverage check](#reproduce-grass-coverage-at-a-still).

## Extend coverage

Add a named case to the matrix using an existing route and change one
workload dimension at a time. For a new player input, first expose it in the
player route catalog, then register its duration and motion check in the
collector. Keep the same environment checks and comparison path. Bump
the plan version when metric semantics change. Run the CPU controls with
`python3 -B -m unittest discover -s scripts -p 'test_render_bench.py'`,
exercise the actual new route and retain the prior baseline for review.

## Reproduce grass coverage at a still

Run the browser matrix above with `--cases webgpu webgl2`. Open the two
rounds of each lane separately in [Studio](https://github.com/moritzbrantner/procgen-studio/blob/main/docs/visual-inspection.md).
Inspect the shadowed slope near (608, 800) in the 1080p rock view and the
forest floor. Use fresh captures on both sides. Older screenshots sampled
wall time, so differences in load time could look like changes to grass.

Browser stills now use the [native route clock](../apps/wgpu-viewer/src/route.rs)
through settling, measurement and capture. Each still records `sceneSeconds`
(frame / 60, or 30 seconds for the final inspection poses). A settle timeout
fails the route. Flight and regular play keep animating.

For WebGPU field flights the harness adds `?grassProbe=1`. After each timed
batch it reads the [engine's placed blades](https://github.com/moritzbrantner/render-engine/blob/7af9a8f7d50793f17160ccc6ebf6562241bd97fb/src/renderer/grass.rs)
and records `stills[].measure.grassRoots` in the lane report. Check
`results.webgpu.grassRoots` in the summary. Repeated rounds must agree on
both count and a fingerprint of sorted root coordinates. This detects a
missing patch even if the tile total or overall blade count stays constant.
Use the fingerprint only within the same device, build, pose and settings.
It includes occluded roots and excludes the outer 2.5% on each side to avoid
jitter at the frustum edge. Inspect the pixels too, especially on WebGL 2
where the check is visual.

To revisit a spot after the other poses, pass its x, z, yaw and pitch
(angles in degrees) as the optional final view of the existing route.
For the green hills rock pose, with the production preview running, use

```sh
heavy --gpu bash ../render-engine/scripts/gpu-timing.sh run -- \
  uv run --offline --with playwright python apps/web-three/scripts/river-route.py \
  --url 'http://127.0.0.1:4173/?grassProbe=1' --out "$out/revisit" \
  --lanes webgpu --grass medium --grass-source field \
  --view=90.45820617675781,1.1454010009765625,165.44093769869724,-3.3569459829508834
```

Compare the `rock` and `view` samples and images from that run.
