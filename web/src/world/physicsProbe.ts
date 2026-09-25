import init, { PhysicsProbe } from "../generated/worldgen_wasm/worldgen_wasm.js";

let modulePromise: Promise<void> | undefined;

export type PhysicsProbeHandle = PhysicsProbe;

export async function createPhysicsProbe(): Promise<PhysicsProbeHandle> {
  modulePromise ??= init().then(() => undefined);
  await modulePromise;
  return new PhysicsProbe();
}
