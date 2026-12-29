/**
 * What a kit piece collides as, in its frame: the closed mesh it declares (`collisionMesh`) or,
 * where it has them, convex `pieces` (`collisionPieces`), each the hull of the vertices it names.
 */
export type SceneryMesh = {
  vertices: Float32Array;
  /** Empty with `pieces`. */
  triangles: Uint32Array;
  convex?: boolean;
  pieces?: readonly Uint32Array[];
};

/** The scenery kits' collision meshes by piece index, as the composition read them. */
export type SceneryMeshes = ReadonlyMap<string, SceneryMesh>;

let collisions: SceneryMeshes | null = null;
const listeners = new Set<(collisions: SceneryMeshes) => void>();

/** Only the collision geometry the enabled layers actually declare. */
export function publishSceneryMeshes(json: string): void {
  const parsed = JSON.parse(json) as Record<
    string,
    { vertices: number[]; triangles?: number[]; convex?: boolean; pieces?: number[][] }
  >;
  collisions = new Map(
    Object.entries(parsed).map(([piece, mesh]) => [
      piece,
      {
        vertices: new Float32Array(mesh.vertices),
        triangles: new Uint32Array(mesh.triangles ?? []),
        convex: mesh.convex === true,
        ...(mesh.pieces && { pieces: mesh.pieces.map((piece) => new Uint32Array(piece)) }),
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
