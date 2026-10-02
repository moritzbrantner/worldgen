type PhysicsProbeModule =
  typeof import("../generated/worldgen_physics_probe_wasm/worldgen_physics_probe_wasm.js");

let modulePromise: Promise<PhysicsProbeModule> | undefined;

export type PhysicsProbeHandle = InstanceType<PhysicsProbeModule["PhysicsProbe"]>;

async function loadPhysicsProbeModule(): Promise<PhysicsProbeModule> {
  modulePromise ??=
    import("../generated/worldgen_physics_probe_wasm/worldgen_physics_probe_wasm.js").then(
      async (module) => {
        await module.default();
        return module;
      },
    );
  return modulePromise;
}

export async function createPhysicsProbe(): Promise<PhysicsProbeHandle> {
  const module = await loadPhysicsProbeModule();
  return new module.PhysicsProbe();
}
