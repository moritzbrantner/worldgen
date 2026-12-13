/**
 * The plants' fit the forests' kits declare (#205): each forest model's footprint and fit, read in the
 * wasm composition through render-engine's kit reader (`worldgen_scene::forest::kit_footprints`)
 * and handed here as `worldgen_forest::PlantFit::to_floats`, opaque to the page. The generation
 * worker roots, litters and clears by it; it plants nothing until it has it, and an empty fit
 * (`?forest=off`, or a forest kit that could not be read, an error) plants no forests.
 */
let fit: Float32Array | null = null;
const listeners = new Set<(fit: Float32Array) => void>();

/** The lane's composition read the fit. */
export function publishPlantFit(next: Float32Array): void {
  fit = next;
  for (const listener of listeners) listener(next);
}

/** Calls `listener` with the fit once it is read, and again if a new lane reads it; returns its removal. */
export function onPlantFit(listener: (fit: Float32Array) => void): () => void {
  listeners.add(listener);
  if (fit) listener(fit);
  return () => listeners.delete(listener);
}
