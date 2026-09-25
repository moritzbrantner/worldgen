# Agent rules

## Product boundary

This repository is a procedural-world generation tech demo, not a general game engine.

- `worldgen-core` owns deterministic world generation and must remain browser-agnostic.
- `worldgen-wasm` is an adapter only. Do not put generation rules there.
- The web app consumes generated snapshots. Do not duplicate the Rust generation algorithm in TypeScript.
- Rapier owns authoritative interactive runtime physics for the player and generated terrain.
- `worldgen-physics-probe` may run `physics-engine` as an explicitly non-authoritative diagnostic workload. Until the engine supports equivalent streamed terrain/cave collision shapes, probe state must not drive player movement, generation, or collision truth.
- Do not replace collisions with ad-hoc terrain-height snapping.
- Three.js/R3F owns rendering. Generation code must not depend on Three.js types.

## Rendering

- Prefer Three.js `WebGPURenderer`.
- Preserve the WebGL 2 fallback.
- Do not add WebGPU-only rendering/compute features without either a compatible fallback or an explicit capability boundary.
- Prefer instancing for repeated scenery.

## Frontend

- Use Bun for JavaScript/TypeScript scripts and dependencies.
- Use TypeScript, React, React Three Fiber, and Tailwind CSS.
- Use `oxfmt` for JS/TS formatting.
- Keep simulation/frame state out of React state where possible.

## Rust

- Keep generation deterministic for a given seed and configuration.
- Add tests for generation invariants and determinism.
- Keep the core crate usable natively even though the initial consumer is WASM.

## Pull requests

- Before considering a pull request green, run every job defined in the repository CI workflow locally.
- Local job results are the merge metric. Hosted CI status is diagnostic only and must not block a locally verified pull request.
