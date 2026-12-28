import { Vector3 } from "three";
import { ConvexHull } from "three/examples/jsm/math/ConvexHull.js";

/** What of a Rapier shape its edges are drawn from (`Collider.shape`). */
export type EdgedShape = {
  /** A mesh's or a hull's; Rapier names no triangles for a hull. */
  vertices?: Float32Array;
  indices?: Uint32Array | null;
  /** A heightfield's. */
  nrows?: number;
  ncols?: number;
  heights?: Float32Array;
  scale?: { x: number; y: number; z: number };
};

/** Faces this near to one plane share no edge worth a line (the cosine between them). */
const FLAT = 0.999;

/** A mesh's edges where its faces turn, and its open ones, six floats each. */
export function meshEdges(vertices: Float32Array, indices: Uint32Array): Float32Array {
  // By place, not index: kits split their vertices.
  const key = (i: number) =>
    [0, 1, 2].map((axis) => Math.round((vertices[i * 3 + axis] ?? 0) * 1000)).join(",");
  const names = new Map<number, string>();
  const name = (i: number) => {
    let known = names.get(i);
    if (known === undefined) names.set(i, (known = key(i)));
    return known;
  };
  const edges = new Map<string, { a: number; b: number; normals: [number, number, number][] }>();
  const at = (i: number): [number, number, number] => [
    vertices[i * 3] ?? 0,
    vertices[i * 3 + 1] ?? 0,
    vertices[i * 3 + 2] ?? 0,
  ];
  for (let t = 0; t + 3 <= indices.length; t += 3) {
    const corners = [indices[t] ?? 0, indices[t + 1] ?? 0, indices[t + 2] ?? 0] as const;
    const [p, q, r] = [at(corners[0]), at(corners[1]), at(corners[2])];
    const u = [q[0] - p[0], q[1] - p[1], q[2] - p[2]] as const;
    const v = [r[0] - p[0], r[1] - p[1], r[2] - p[2]] as const;
    const n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
    const length = Math.hypot(n[0]!, n[1]!, n[2]!);
    if (length < 1e-9) continue;
    const normal: [number, number, number] = [n[0]! / length, n[1]! / length, n[2]! / length];
    for (const [a, b] of [
      [corners[0], corners[1]],
      [corners[1], corners[2]],
      [corners[2], corners[0]],
    ] as const) {
      const [first, second] = [name(a), name(b)];
      const id = first < second ? `${first}|${second}` : `${second}|${first}`;
      const edge = edges.get(id);
      if (edge) edge.normals.push(normal);
      else edges.set(id, { a, b, normals: [normal] });
    }
  }
  const out: number[] = [];
  for (const { a, b, normals } of edges.values()) {
    const [first, ...others] = normals;
    const flat =
      first !== undefined &&
      others.length > 0 &&
      others.every((n) => Math.abs(first[0] * n[0] + first[1] * n[1] + first[2] * n[2]) > FLAT);
    if (!flat) out.push(...at(a), ...at(b));
  }
  return new Float32Array(out);
}

/** A heightfield's lattice lines and the diagonals its cells are split along, six floats each. */
export function heightfieldEdges(
  rows: number,
  columns: number,
  heights: Float32Array,
  scale: { x: number; y: number; z: number },
): Float32Array {
  const point = (row: number, column: number) => [
    (column / columns - 0.5) * scale.x,
    (heights[row + column * (rows + 1)] ?? 0) * scale.y,
    (row / rows - 0.5) * scale.z,
  ];
  const out: number[] = [];
  for (let column = 0; column <= columns; column += 1) {
    for (let row = 0; row <= rows; row += 1) {
      if (row < rows) out.push(...point(row, column), ...point(row + 1, column));
      if (column < columns) out.push(...point(row, column), ...point(row, column + 1));
      if (row < rows && column < columns) {
        out.push(...point(row + 1, column), ...point(row, column + 1));
      }
    }
  }
  return new Float32Array(out);
}

/** The edges of the hull round `vertices`, six floats each. */
export function hullEdges(vertices: Float32Array): Float32Array {
  const points: Vector3[] = [];
  for (let i = 0; i + 3 <= vertices.length; i += 3) {
    points.push(new Vector3().fromArray(vertices, i));
  }
  if (points.length < 4) return new Float32Array();
  const corners: number[] = [];
  for (const face of new ConvexHull().setFromPoints(points).faces) {
    let edge = face.edge;
    do {
      corners.push(...edge.head().point.toArray());
      edge = edge.next;
    } while (edge !== face.edge);
  }
  return meshEdges(
    new Float32Array(corners),
    Uint32Array.from(corners, (_, i) => i).subarray(0, corners.length / 3),
  );
}

/** The lines of a collider's shape in its own frame; none for a shape with no mesh. */
export function shapeEdges(shape: EdgedShape | object): Float32Array {
  const { vertices, indices, nrows, ncols, heights, scale } = shape as EdgedShape;
  if (heights && nrows && ncols && scale) return heightfieldEdges(nrows, ncols, heights, scale);
  if (vertices) return indices ? meshEdges(vertices, indices) : hullEdges(vertices);
  return new Float32Array();
}
