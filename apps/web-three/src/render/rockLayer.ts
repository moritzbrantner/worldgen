import { LitMaterial, type LitMaterialParameters } from "@moritzbrantner/three-lighting";
import {
  BufferAttribute,
  BufferGeometry,
  Group,
  InstancedMesh,
  type DataTexture,
  type Material,
} from "three";
import type { RockKit, RockMaterial } from "./rockKit";
import {
  rockLevel,
  rockMatrix,
  rockOrigin,
  unpackRocks,
  type PackedRock,
  type RockTable,
} from "./rocks";

/**
 * The rocks on WebGL 2 (`docs/rocks.md`): the rock kits' pieces on three-lighting's `LitMaterial`
 * with the rocks' treatment (`worldgen_rocks::render::rock_material`: the kit's colour, normal and
 * roughness maps, the `stone-rough` detail normals at the kit's metres per UV, moss on the
 * limestone and crag tops), at the levels of detail the camera's distance keeps, as
 * `worldgen-rocks`' layer draws them on WebGPU and natively. One `InstancedMesh` per piece level
 * part for the whole lane: each frame where a rock's level changed, every shown rock's instances
 * are written again from the chunk's packed transforms. A piece whose kit is not here draws its
 * stand-in, per chunk ({@link rockStandIns}).
 */

/** The stone detail map (`surface-detail`'s `stone-rough`): its texture, repeat and fade. */
export type RockDetail = {
  texture: DataTexture;
  tileMetres: number;
  strength: number;
  fade: [number, number];
};

/**
 * `worldgen_rocks::render::metres_per_uv`: the metres one UV unit covers on `parts`' surface, the
 * square root of their area over their UV area; null without UV area.
 */
export function metresPerUv(
  parts: Iterable<{ positions: Float32Array; uvs: Float32Array; indices: Uint32Array }>,
): number | null {
  let area = 0;
  let uvArea = 0;
  for (const { positions: p, uvs: t, indices } of parts) {
    if (t.length / 2 !== p.length / 3) continue;
    for (let i = 0; i + 2 < indices.length; i += 3) {
      const [a = 0, b = 0, c = 0] = [indices[i], indices[i + 1], indices[i + 2]];
      const e1 = [0, 1, 2].map((k) => (p[b * 3 + k] ?? 0) - (p[a * 3 + k] ?? 0));
      const e2 = [0, 1, 2].map((k) => (p[c * 3 + k] ?? 0) - (p[a * 3 + k] ?? 0));
      const [x1 = 0, y1 = 0, z1 = 0] = e1;
      const [x2 = 0, y2 = 0, z2 = 0] = e2;
      area += Math.hypot(y1 * z2 - z1 * y2, z1 * x2 - x1 * z2, x1 * y2 - y1 * x2) * 0.5;
      const u = [(t[b * 2] ?? 0) - (t[a * 2] ?? 0), (t[b * 2 + 1] ?? 0) - (t[a * 2 + 1] ?? 0)];
      const v = [(t[c * 2] ?? 0) - (t[a * 2] ?? 0), (t[c * 2 + 1] ?? 0) - (t[a * 2 + 1] ?? 0)];
      uvArea += Math.abs((u[0] ?? 0) * (v[1] ?? 0) - (u[1] ?? 0) * (v[0] ?? 0)) * 0.5;
    }
  }
  return uvArea > 1e-9 ? Math.sqrt(area / uvArea) : null;
}

/** Moss on the bare limestone and crag tops (`worldgen_rocks::render::rock_material`). */
const ROCK_MOSS = { amount: 0.4, facing: 0.84, softness: 0.12 };

/** `worldgen_rocks::render::rock_material`'s values for a kit material. */
export function rockParameters(
  material: RockMaterial,
  textures: readonly DataTexture[],
  detail: RockDetail | null,
  metres: number | null,
  mossy: boolean,
): LitMaterialParameters {
  const texture = (index: number | null) => (index === null ? null : (textures[index] ?? null));
  return {
    baseColor: [material.baseColor[0], material.baseColor[1], material.baseColor[2]],
    baseColorTexture: texture(material.baseColorTexture),
    metallicRoughnessTexture: texture(material.metallicRoughnessTexture),
    normalMapTexture: texture(material.normalTexture),
    normalMapSpace: material.objectSpace ? "object" : "tangent",
    metallic: material.metallic,
    perceptualRoughness: material.roughness,
    doubleSided: material.doubleSided,
    detailNormal:
      detail && metres !== null
        ? {
            texture: detail.texture,
            uvScale: metres / Math.max(detail.tileMetres, 1e-3),
            strength: detail.strength,
            fadeStart: detail.fade[0],
            fadeEnd: detail.fade[1],
          }
        : null,
    moss: mossy ? ROCK_MOSS : null,
  };
}

/** The first sun cascade a solid rock casts into through its last level; debris stays out. */
const FAR_SHADOW_CASCADE = 2;

type Part = {
  geometry: BufferGeometry;
  material: number;
  mesh: InstancedMesh;
  count: number;
};

type Piece = { levels: Part[][]; switch: number[]; maxDistance: number | null };

/** A shown chunk's rocks the layer draws, and the level each was shown at (null: not drawn). */
export type RockChunk = { packed: Float32Array; rocks: PackedRock[]; levels: (number | null)[] };

const INITIAL_CAPACITY = 16;

export class RockLayer {
  readonly group = new Group();
  readonly bytes: number;
  #pieces = new Map<number, Piece>();
  #materials: { material: LitMaterial; source: RockMaterial; metres: number | null }[] = [];
  #textures: DataTexture[];
  #table: RockTable;
  #lodScale: number;
  #dirty = true;
  /** The last update's rocks per level (the last counting every coarser one) and instances. */
  readonly work = { levels: [0, 0, 0, 0], hidden: 0, instances: 0, rebuilt: 0 };

  constructor(
    kit: RockKit,
    textures: DataTexture[],
    table: RockTable,
    detail: RockDetail | null,
    lodScale: number,
  ) {
    this.group.name = "rocks";
    this.#textures = textures;
    this.#table = table;
    this.#lodScale = lodScale;
    const mossy = new Map(table.pieces.map((p) => [p.release, p.mossy]));
    kit.materials.forEach((source, index) => {
      // The pieces' finest levels on it, whose density the bake follows.
      const metres = metresPerUv(
        kit.pieces.flatMap((p) => (p.levels[0] ?? []).filter((part) => part.material === index)),
      );
      const material = new LitMaterial(
        rockParameters(source, textures, detail, metres, mossy.get(source.release) ?? false),
      );
      this.#materials.push({ material, source, metres });
    });
    let bytes = 0;
    for (const source of kit.pieces) {
      const solid = table.pieces[source.piece]?.solid ?? false;
      const levels = source.levels.map((parts) =>
        parts.flatMap((part) => {
          const material = this.#materials[part.material]?.material;
          if (!material) return [];
          const geometry = new BufferGeometry();
          geometry.setAttribute("position", new BufferAttribute(part.positions, 3));
          geometry.setAttribute("normal", new BufferAttribute(part.normals, 3));
          geometry.setAttribute("uv", new BufferAttribute(part.uvs, 2));
          if (part.tangents.length > 0)
            geometry.setAttribute("tangent", new BufferAttribute(part.tangents, 4));
          if (part.colors.length > 0)
            geometry.setAttribute("color", new BufferAttribute(part.colors, 4));
          geometry.setIndex(new BufferAttribute(part.indices, 1));
          geometry.computeBoundingSphere();
          for (const attribute of Object.values(geometry.attributes))
            bytes += attribute.array.byteLength;
          bytes += part.indices.byteLength;
          const mesh = instancedPart(geometry, material, INITIAL_CAPACITY);
          this.group.add(mesh);
          return [{ geometry, material: part.material, mesh, count: 0 }];
        }),
      );
      // The far cascades take a solid rock's last level, and no debris.
      const last = levels.length - 1;
      levels.forEach((parts, level) => {
        for (const part of parts) {
          if (!solid) {
            part.mesh.userData.shadowCascades = FAR_SHADOW_CASCADE;
          } else if (level < last) {
            const hull = levels[last]?.find((p) => p.material === part.material);
            if (hull) {
              const own = Array.from({ length: FAR_SHADOW_CASCADE }, () => part.geometry);
              part.mesh.userData.shadowGeometry = [...own, hull.geometry];
            } else {
              part.mesh.userData.shadowCascades = FAR_SHADOW_CASCADE;
            }
          }
        }
      });
      if (levels.some((parts) => parts.length > 0)) {
        this.#pieces.set(source.piece, {
          levels,
          switch: source.switch,
          maxDistance: source.maxDistance,
        });
      }
    }
    this.bytes = bytes;
  }

  /** Whether the layer draws piece `piece` (its kit was read). */
  draws(piece: number): boolean {
    return this.#pieces.has(piece);
  }

  get pieces(): number {
    return this.#pieces.size;
  }

  /** The rocks of a chunk's packed `rockPlacements` the layer draws, ready for {@link update}. */
  chunk(packed: Float32Array): RockChunk {
    const rocks = unpackRocks(packed, this.#table.pieces.length).filter((r) => this.draws(r.piece));
    this.#dirty = true;
    return { packed, rocks, levels: rocks.map(() => null) };
  }

  /** A chunk stopped showing: its rocks go at the next update. */
  forget(): void {
    this.#dirty = true;
  }

  setLodScale(lodScale: number): void {
    this.#lodScale = lodScale;
  }

  /** Draws with `detail`'s stone normals (they may arrive after the kits). */
  setDetail(detail: RockDetail | null): void {
    const mossy = new Map(this.#table.pieces.map((p) => [p.release, p.mossy]));
    for (const entry of this.#materials) {
      const next = new LitMaterial(
        rockParameters(
          entry.source,
          this.#textures,
          detail,
          entry.metres,
          mossy.get(entry.source.release) ?? false,
        ),
      );
      for (const piece of this.#pieces.values()) {
        for (const part of piece.levels.flat()) {
          if (part.mesh.material === entry.material) part.mesh.material = next;
        }
      }
      entry.material.dispose();
      entry.material = next;
    }
  }

  /** The level `rock` draws at from `eye`, null beyond its scatter distance. */
  #level(piece: Piece, chunk: RockChunk, rock: PackedRock, eye: readonly number[]): number | null {
    const [x, y, z] = rockOrigin(chunk.packed, rock);
    const distance = Math.hypot(x - (eye[0] ?? 0), y - (eye[1] ?? 0), z - (eye[2] ?? 0));
    if (piece.maxDistance !== null && distance > piece.maxDistance) return null;
    const scale = Math.max(rock.scale * this.#lodScale, 1e-3);
    return rockLevel(piece.switch, piece.levels.length, distance / scale);
  }

  /**
   * Shows `chunks`' rocks at their levels seen from `eye`; writes the instances again only when a
   * rock's level changed (or a chunk came or went).
   */
  update(chunks: Iterable<RockChunk>, eye: readonly [number, number, number]): void {
    let changed = this.#dirty;
    const shown: RockChunk[] = [];
    for (const chunk of chunks) {
      shown.push(chunk);
      chunk.rocks.forEach((rock, i) => {
        const piece = this.#pieces.get(rock.piece);
        if (!piece) return;
        const level = this.#level(piece, chunk, rock, eye);
        if (chunk.levels[i] !== level) {
          chunk.levels[i] = level;
          changed = true;
        }
      });
    }
    if (!changed) return;
    this.#dirty = false;
    this.work.rebuilt += 1;
    const levels = [0, 0, 0, 0];
    let hidden = 0;
    for (const piece of this.#pieces.values())
      for (const part of piece.levels.flat()) part.count = 0;
    for (const chunk of shown) {
      chunk.rocks.forEach((rock, i) => {
        const level = chunk.levels[i];
        if (level === null || level === undefined) return;
        for (const part of this.#pieces.get(rock.piece)?.levels[level] ?? []) part.count += 1;
      });
    }
    for (const piece of this.#pieces.values()) {
      for (const part of piece.levels.flat()) {
        if (part.count > part.mesh.instanceMatrix.count) this.#grow(part);
        part.mesh.count = 0;
      }
    }
    let instances = 0;
    for (const chunk of shown) {
      chunk.rocks.forEach((rock, i) => {
        const level = chunk.levels[i];
        if (level === null || level === undefined) {
          hidden += 1;
          return;
        }
        levels[Math.min(level, 3)] = (levels[Math.min(level, 3)] ?? 0) + 1;
        const matrix = rockMatrix(chunk.packed, rock);
        for (const part of this.#pieces.get(rock.piece)?.levels[level] ?? []) {
          const index = part.mesh.count++;
          (part.mesh.instanceMatrix.array as Float32Array).set(matrix, index * 16);
          instances += 1;
        }
      });
    }
    for (const piece of this.#pieces.values()) {
      for (const part of piece.levels.flat()) {
        part.mesh.visible = part.mesh.count > 0;
        if (part.mesh.count === 0) continue;
        part.mesh.instanceMatrix.clearUpdateRanges();
        part.mesh.instanceMatrix.addUpdateRange(0, part.mesh.count * 16);
        part.mesh.instanceMatrix.needsUpdate = true;
      }
    }
    this.work.levels = levels;
    this.work.hidden = hidden;
    this.work.instances = instances;
  }

  /** Replaces `part`'s mesh by one with room for twice its instances. */
  #grow(part: Part): void {
    let capacity = part.mesh.instanceMatrix.count;
    while (capacity < part.count) capacity *= 2;
    const { shadowCascades, shadowGeometry } = part.mesh.userData;
    this.group.remove(part.mesh);
    part.mesh.dispose();
    part.mesh = instancedPart(part.geometry, part.mesh.material as Material, capacity);
    if (shadowCascades !== undefined) part.mesh.userData.shadowCascades = shadowCascades;
    if (shadowGeometry !== undefined) part.mesh.userData.shadowGeometry = shadowGeometry;
    this.group.add(part.mesh);
  }

  dispose(): void {
    this.group.removeFromParent();
    for (const piece of this.#pieces.values()) {
      for (const part of piece.levels.flat()) {
        part.mesh.dispose();
        part.geometry.dispose();
      }
    }
    for (const { material } of this.#materials) material.dispose();
    for (const texture of this.#textures) texture.dispose();
  }
}

function instancedPart(geometry: BufferGeometry, material: Material, capacity: number) {
  const mesh = new InstancedMesh(geometry, material, capacity);
  mesh.name = "rocks";
  mesh.count = 0;
  // The layer spans the whole ring: its meshes are not culled as one.
  mesh.frustumCulled = false;
  return mesh;
}

/** Each piece's stand-in geometry (`worldgen_rocks::primitive`), by piece. */
export function standInGeometries(table: RockTable): BufferGeometry[] {
  return table.pieces.map(({ primitive }) => {
    const geometry = new BufferGeometry();
    geometry.setAttribute(
      "position",
      new BufferAttribute(new Float32Array(primitive.positions), 3),
    );
    geometry.setAttribute("normal", new BufferAttribute(new Float32Array(primitive.normals), 3));
    geometry.setIndex(new BufferAttribute(new Uint32Array(primitive.indices), 1));
    geometry.computeBoundingSphere();
    return geometry;
  });
}

/**
 * A chunk's rocks whose piece `layer` does not draw, as their stand-ins in the rock material: one
 * `InstancedMesh` per piece, debris out of the far cascades.
 */
export function rockStandIns(
  packed: Float32Array | undefined,
  table: RockTable,
  geometries: readonly BufferGeometry[],
  material: Material,
  layer: RockLayer | null,
): InstancedMesh[] {
  if (!packed) return [];
  const byPiece = new Map<number, PackedRock[]>();
  for (const rock of unpackRocks(packed, table.pieces.length)) {
    if (layer?.draws(rock.piece)) continue;
    byPiece.set(rock.piece, [...(byPiece.get(rock.piece) ?? []), rock]);
  }
  const meshes: InstancedMesh[] = [];
  for (const [piece, rocks] of byPiece) {
    const geometry = geometries[piece];
    if (!geometry) continue;
    const mesh = new InstancedMesh(geometry, material, rocks.length);
    rocks.forEach((rock, i) =>
      (mesh.instanceMatrix.array as Float32Array).set(rockMatrix(packed, rock), i * 16),
    );
    mesh.instanceMatrix.needsUpdate = true;
    mesh.computeBoundingSphere();
    mesh.name = "rock";
    // Small scenery stays out of the far cascades, as the primitive rocks did.
    mesh.userData.shadowCascades = FAR_SHADOW_CASCADE;
    meshes.push(mesh);
  }
  return meshes;
}
