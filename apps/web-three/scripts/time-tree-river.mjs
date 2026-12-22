// The river route on WebGPU as a time tree: its startup, and a walk of 600 frames through the
// streamed world (docs/browser-render-engine.md, "Time tree"). Run by render-engine's
// scripts/time-tree/run.mjs, whose rules name the engine's part.
const engine = process.env.RENDER_ENGINE ?? new URL("../../../../render-engine", import.meta.url).pathname;
const { FRAME, KITS } = await import(`${engine}/scripts/time-tree/rules.mjs`);

export const query = "route=river&routeHold=1&renderer=webgpu";
export const ready =
  "window.__worldgenRoute && !['loading', 'settling'].includes(window.__worldgenRoute.phase)";
export const frames = 600;
export const rules = [
  {
    name: "engine frame",
    match: "^render_engine_web::draw",
    children: [
      {
        name: "composition update",
        match: "Page as render_engine_web::App>::frame",
        children: [
          ...FRAME,
          { name: "levels of detail", match: "Composition>::update|::update" },
          { name: "light and view", match: "frame_scene|view_settings|set_view" },
        ],
      },
      ...FRAME,
    ],
  },
  { name: "kits", match: "Composition>::(kit_needs|add_kit)|kitNeeds|addKit", children: KITS },
  { name: "chunk uploads", match: "addChunk|removeChunk|setFarPart|add_chunk" },
  { name: "device and lane start", match: "WorldRenderer.*start|render_engine_web::start|warm_up" },
  { name: "benchmark's own views", match: "acceptance_views|acceptanceViews|river_route" },
  { name: "generation wasm on the page", match: "worldgen_(core|wasm)::" },
  { name: "ground tint and chunk meshes", match: "tint|terrainMesh|packChunk|chunkArrays|payloadOf" },
  { name: "map", match: "fitCanvas|drawMap|worldMap" },
  { name: "physics", match: "[Rr]apier|rawworld|heightfield" },
  { name: "React", match: "performWorkUntilDeadline|performWorkOnRoot|flushPassiveEffects|beginWork" },
];
