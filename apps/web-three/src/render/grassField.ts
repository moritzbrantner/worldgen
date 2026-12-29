/**
 * The meadow's grass as a field of blades (#142 natively, #156 in the page): render-engine's
 * procedural grass, which the composition draws on both lanes (`worldgen_scene::meadow`; on WebGL 2
 * as three-lighting's `GrassField` under `WorldMirror`), from the chunks' cover the generation
 * worker computes (`worldgen-wasm`'s `meadow_grass`). The kit then draws only its flowers.
 *
 * This module holds what the page still owns of it: the source switch and the ground under the
 * grass ({@link GroundTint}): the terrain both lanes draw is built here, tinted towards the field's
 * species' ground colour as `worldgen_scene::meadow::tint_ground` does, and the far terrain takes
 * the tinted colour where it meets a chunk, as the native viewer's scene does (#150).
 * `tests/grassField.test.ts` checks the species and tint against
 * `crates/worldgen-meadow/fixtures/grass-field.json`, which the crate's own test keeps in step with
 * the Rust values.
 */
import {
  GrassSpecies,
  grassGroundColor,
  type GrassSpeciesParams,
} from "@moritzbrantner/three-lighting";
import { tintLitter } from "./forest";
import { terrainMesh, type TerrainMesh } from "../world/terrainMesh";
import type { ChunkSnapshot, FarTerrainPart } from "../world/types";

/**
 * What draws the meadow's grass: render-engine's grass field (the default, as natively), or the
 * kit's patches (`?grassSource=kit`, the native viewer's `--grass-source kit`).
 */
export type GrassSource = "field" | "kit";

export const GRASS_SOURCES: readonly GrassSource[] = ["field", "kit"];

/** `?grassSource=field|kit`; the field otherwise. */
export function grassSource(search: string): GrassSource {
  return new URLSearchParams(search).get("grassSource") === "kit" ? "kit" : "field";
}

/**
 * The grass field's species in `worldgen_meadow::field::FieldSpecies` order (plains, short, dry,
 * bank, lawn), as `worldgen_scene::meadow::field_species` builds them from render-engine's presets.
 * A chunk's cover holds a byte per species, in this order.
 */
export const FIELD_SPECIES: readonly Readonly<GrassSpeciesParams>[] = [
  // Each species' trail (#254): how long it takes to stand up again and its laid tint.
  { ...GrassSpecies.MEADOW, recovery: 4, trailTint: [1.25, 1.2, 0.95] },
  // The forest floor's darker.
  {
    ...GrassSpecies.SHORT,
    height: [0.09, 0.24],
    clumpSize: 0.4,
    tipColor: [0.115, 0.235, 0.045],
    recovery: 2,
    trailTint: [1.1, 1.08, 1.0],
  },
  { ...GrassSpecies.TALL_DRY, height: [0.35, 0.85], recovery: 9, trailTint: [1.1, 1.05, 0.9] },
  // The banks' taller and lusher.
  {
    ...GrassSpecies.MEADOW,
    density: 450,
    height: [0.3, 0.75],
    width: 0.014,
    curvature: 0.65,
    lean: 0.25,
    clumpSize: 0.55,
    clumping: 0.7,
    rootColor: [0.024, 0.06, 0.018],
    tipColor: [0.12, 0.29, 0.065],
    dryness: 0.08,
    stiffness: 0.9,
    recovery: 6,
    trailTint: [1.15, 1.2, 1.05],
  },
  // The gardens' mown lawn (#255).
  GrassSpecies.LAWN,
];

/** How far the ground under full grass turns to the grass's ground colour. */
export const GROUND_TINT = 0.9;
/** How much darker the ground under full grass is: the shade at the blades' feet (#163). */
export const GROUND_SHADE = 0.4;
/** How far the ground's own brightness may lift or lower the grass's colour under it (#163). */
export const GROUND_VALUE: readonly [number, number] = [0.75, 1.15];

const luminance = (r: number, g: number, b: number): number => 0.2126 * r + 0.7152 * g + 0.0722 * b;

/** Each species' ground colour (render-engine's `GrassSpecies::ground_color`). */
const GROUNDS = FIELD_SPECIES.map((species) => grassGroundColor(species));

/**
 * Tints RGBA terrain colours (linear, `stride` floats a vertex) towards the field's ground colour by
 * the grass's cover at each vertex (a byte a vertex per {@link FIELD_SPECIES}), as
 * `worldgen_scene::meadow::tint_ground` does: the blades stand on ground of their own colour and
 * hand over to the terrain beyond the field's reach without a line. Under grass the ground takes the
 * grass's hue most of the way already at half cover, keeps its own brightness only as value around
 * the grass's, and darkens where the grass is dense (#163). `litter` (a byte a vertex) is the leaf
 * litter that will lie over it: the grass's ground counts there, in full from half the litter on, though the
 * grass is cleared. Lay the litter's own colour after ({@link tintLitter}).
 */
export function tintGround(
  colors: Float32Array,
  cover: Uint8Array,
  litter: Uint8Array | null = null,
  stride = 4,
): void {
  const kinds = FIELD_SPECIES.length;
  const vertices = Math.min(Math.floor(cover.length / kinds), Math.floor(colors.length / stride));
  for (let vertex = 0; vertex < vertices; vertex += 1) {
    let total = 0;
    let r = 0;
    let g = 0;
    let b = 0;
    let grown = 0;
    for (let species = 0; species < kinds; species += 1) {
      grown += (cover[vertex * kinds + species] ?? 0) / 255;
    }
    const cleared = Math.max(Math.min((litter?.[vertex] ?? 0) / 127.5, 1) - grown, 0);
    for (let species = 0; species < kinds; species += 1) {
      const weight = (cover[vertex * kinds + species] ?? 0) / 255 + (species === 0 ? cleared : 0);
      const ground = GROUNDS[species];
      if (weight <= 0 || !ground) continue;
      total += weight;
      r += ground[0] * weight;
      g += ground[1] * weight;
      b += ground[2] * weight;
    }
    if (total <= 0) continue;
    const dense = Math.min(total, 1);
    const at = vertex * stride;
    const [r0, g0, b0] = [colors[at] ?? 0, colors[at + 1] ?? 0, colors[at + 2] ?? 0];
    const [gr, gg, gb] = [r / total, g / total, b / total];
    const value = Math.min(
      Math.max(
        Math.sqrt(luminance(r0, g0, b0) / Math.max(luminance(gr, gg, gb), 1e-4)),
        GROUND_VALUE[0],
      ),
      GROUND_VALUE[1],
    );
    const t = GROUND_TINT * (1 - (1 - dense) * (1 - dense));
    const shade = 1 - GROUND_SHADE * dense;
    colors[at] = lerp(r0, gr * value, t) * shade;
    colors[at + 1] = lerp(g0, gg * value, t) * shade;
    colors[at + 2] = lerp(b0, gb * value, t) * shade;
  }
}

function lerp(a: number, b: number, t: number): number {
  return a + (b - a) * t;
}

/** A whole-metre world position as one number, for the border colours' lookup. */
function metreKey(x: number, z: number): number {
  return (x + 1_048_576) * 2_097_152 + (z + 1_048_576);
}

/**
 * The ground under the grass field, for one lane. While it is on (the field draws), every chunk's
 * terrain is tinted by its cover ({@link tintGround}), skirts included, and the far terrain's
 * vertices on a shown chunk's border take that chunk's colour, as the native viewer's scene does;
 * while it is off, both are exactly as without the field. Turning it on or off means the lane draws
 * its shown chunks' terrain and the far terrain again ({@link GroundTint.set}).
 */
export class GroundTint {
  #on: boolean;
  /** Per shown chunk, its terrain's colours on its border by whole-metre position. */
  #borders = new Map<number, Map<number, readonly [number, number, number]>>();
  /** The far terrain's parts as the worker built them, by index. */
  #far = new Map<number, FarTerrainPart>();

  /** Whether the kits' trees lay their leaf litter on the ground (#155). */
  #litter = false;

  constructor(on: boolean) {
    this.#on = on;
  }

  /** Lays the forests' litter under the kits' trees from now on; true when that changed anything. */
  setLitter(on: boolean): boolean {
    if (on === this.#litter) return false;
    this.#litter = on;
    return true;
  }

  get on(): boolean {
    return this.#on;
  }

  /** Tints from now on or stops; true when that changed what the lane must draw again. */
  set(on: boolean): boolean {
    if (on === this.#on) return false;
    this.#on = on;
    return true;
  }

  /** Chunk `id`'s terrain, tinted while on (not under `?debug=`), its border kept for the far terrain. */
  terrain(id: number, snapshot: ChunkSnapshot, debug: string | null): TerrainMesh {
    const cover = this.#on && !debug ? snapshot.grassCover : undefined;
    const grass = cover && cover.length > 0 ? cover : null;
    // Under the kits' trees their leaf litter over it (#155); it never reaches a chunk's border.
    const canopy = this.#litter && !debug && snapshot.canopy?.length ? snapshot.canopy : null;
    const mesh = terrainMesh(
      snapshot,
      debug,
      grass || canopy
        ? (colors) => {
            if (grass) tintGround(colors, grass, canopy);
            if (canopy) tintLitter(colors, canopy);
          }
        : undefined,
      // The same litter masks the textured ground's forest layer (#127).
      canopy,
    );
    if (cover && cover.length > 0) this.#borders.set(id, borderColors(snapshot, mesh.colors));
    else this.#borders.delete(id);
    return mesh;
  }

  /** Forgets a chunk the lane no longer shows. */
  forget(id: number): void {
    this.#borders.delete(id);
  }

  /** Forgets every chunk and far part (the lane was disposed or the far terrain cleared). */
  clear(): void {
    this.#borders.clear();
    this.#far.clear();
  }

  /** Forgets the far terrain's parts (`setFarTerrain(null)`). */
  clearFar(): void {
    this.#far.clear();
  }

  /**
   * `parts` as the lane draws them: kept as built, and, while on, copies whose vertices on a shown
   * chunk's border take that chunk's tinted colour.
   */
  far(parts: readonly FarTerrainPart[]): FarTerrainPart[] {
    for (const part of parts) this.#far.set(part.index, part);
    return this.#on ? this.#coloured(parts) : [...parts];
  }

  /** Every far part handed over so far, coloured as now: after {@link set} changed. */
  allFar(): FarTerrainPart[] {
    return this.#on ? this.#coloured([...this.#far.values()]) : [...this.#far.values()];
  }

  #coloured(parts: readonly FarTerrainPart[]): FarTerrainPart[] {
    if (this.#borders.size === 0) return [...parts];
    const border = new Map<number, readonly [number, number, number]>();
    for (const chunk of this.#borders.values()) {
      for (const [key, color] of chunk) border.set(key, color);
    }
    return parts.map((part) => {
      let colors: Float32Array | null = null;
      const vertices = part.positions.length / 3;
      for (let vertex = 0; vertex < vertices; vertex += 1) {
        const x = part.positions[vertex * 3] ?? 0.5;
        const z = part.positions[vertex * 3 + 2] ?? 0.5;
        if (!Number.isInteger(x) || !Number.isInteger(z)) continue;
        const drawn = border.get(metreKey(x, z));
        if (!drawn) continue;
        colors ??= part.colors.slice();
        colors.set(drawn, vertex * 3);
      }
      return colors ? { ...part, colors } : part;
    });
  }
}

/** The colours a chunk's terrain drew on its border (its outermost lattice vertices), by whole-metre position. */
function borderColors(
  snapshot: ChunkSnapshot,
  colors: Float32Array,
): Map<number, readonly [number, number, number]> {
  const side = snapshot.config.resolution + 1;
  const border = new Map<number, readonly [number, number, number]>();
  const keep = (vertex: number) => {
    const x = snapshot.positions[vertex * 3] ?? 0.5;
    const z = snapshot.positions[vertex * 3 + 2] ?? 0.5;
    if (!Number.isInteger(x) || !Number.isInteger(z)) return;
    border.set(metreKey(x, z), [
      colors[vertex * 4] ?? 0,
      colors[vertex * 4 + 1] ?? 0,
      colors[vertex * 4 + 2] ?? 0,
    ]);
  };
  for (let step = 0; step < side; step += 1) {
    keep(step);
    keep((side - 1) * side + step);
    keep(step * side);
    keep(step * side + side - 1);
  }
  return border;
}
