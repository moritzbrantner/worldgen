/** A kit piece's declared closed collision mesh (`collisionMesh`), in its frame. */
export type SceneryMesh = { vertices: Float32Array; triangles: Uint32Array; convex?: boolean };

/** The scenery kits' collision meshes by piece index, as the composition read them. */
export type SceneryMeshes = ReadonlyMap<string, SceneryMesh>;

let collisions: SceneryMeshes | null = null;
const listeners = new Set<(collisions: SceneryMeshes) => void>();

/** Only the collision geometry the enabled layers actually declare. */
export function publishSceneryMeshes(json: string): void {
  const parsed = JSON.parse(json) as Record<
    string,
    { vertices: number[]; triangles: number[]; convex?: boolean }
  >;
  collisions = new Map(
    Object.entries(parsed).map(([piece, mesh]) => [
      piece,
      {
        vertices: new Float32Array(mesh.vertices),
        triangles: new Uint32Array(mesh.triangles),
        convex: mesh.convex === true,
      },
    ]),
  );
  for (const listener of listeners) listener(collisions);
}

/** Calls `listener` with the scenery kits' collision meshes once they are read; returns its removal. */
export function onSceneryMeshes(listener: (collisions: SceneryMeshes) => void): () => void {
  listeners.add(listener);
  if (collisions) listener(collisions);
  return () => listeners.delete(listener);
}
