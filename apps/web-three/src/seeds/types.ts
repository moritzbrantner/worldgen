/**
 * The JSON documents of `docs/seeds.md` (#87), as the browser stores and reads
 * them. Validation, derivation, fingerprints and review rules belong to
 * `worldgen-core`; the browser reaches them through `seedWasm.ts`.
 */

export const LAYERS = ["terrain", "erosion", "ecology", "scatter", "valley", "region"] as const;
export type Layer = (typeof LAYERS)[number];

export const SCALES = ["world", "continent", "region", "subregion"] as const;
export type Scale = (typeof SCALES)[number];

export type Bounds = { min: [number, number]; max: [number, number] };

/**
 * A saved seed: worldgen writes a `"0x…"` string of 16 hexadecimal digits (a 64-bit key);
 * it also reads a JSON number or a decimal string.
 */
export type SeedValue = number | string;

export type SeedNode = {
  id: string;
  scale: Scale;
  seed?: SeedValue;
  layers?: Partial<Record<Layer, SeedValue>>;
  bounds?: Bounds;
  children?: SeedNode[];
};

/** The saved, versioned seed spec (`version: 1`). */
export type SeedSpec = { version: number; world: SeedNode };

export type AcceptedArtifact = {
  node: string;
  layer: Layer;
  fingerprint: string;
  locked?: boolean;
};

/** The saved review ledger (`version: 1`): accepted artifacts and their locks. */
export type ReviewLedger = { version: number; artifacts: AcceptedArtifact[] };

export type SeedOrigin = "pinned" | "derived";
/** `value` is the 64-bit key as a `"0x…"` string of 16 hexadecimal digits. */
export type ResolvedSeed = { value: string; origin: SeedOrigin };

export type ResolvedNode = {
  id: string;
  scale: Scale;
  bounds?: Bounds;
  parent?: string;
  seed: ResolvedSeed;
  /** Indexed like `LAYERS`. */
  layers: [ResolvedSeed, ResolvedSeed, ResolvedSeed, ResolvedSeed, ResolvedSeed];
};

export type ResolvedTree = { nodes: ResolvedNode[] };

export type ArtifactKey = { node: string; layer: Layer };
export type ArtifactStatus = "new" | "current" | "stale" | "lockedConflict";

export type PlanEntry = {
  key: ArtifactKey;
  status: ArtifactStatus;
  fingerprint: string;
  accepted?: string;
  locked: boolean;
  inScope: boolean;
  candidate?: { key: ArtifactKey; fingerprint: string };
};

export type RegenerationPlan = { entries: PlanEntry[]; orphaned: AcceptedArtifact[] };

export type ImpactEntry = { key: ArtifactKey; change: "added" | "removed" | "changed" };

/** Where one layer's output can differ; `null` is the whole world. */
export type ChangedRegion = { layer: Layer; area: Bounds | null };

export type EditReview = {
  impact: ImpactEntry[];
  plan: RegenerationPlan;
  regions: ChangedRegion[];
  /** Locked artifacts the edit would change or remove; while any is listed it cannot apply. */
  locked: ArtifactKey[];
};

export type SpecInspection = { tree: ResolvedTree; plan: RegenerationPlan };

export type AppliedEdit = { ledger: ReviewLedger; review: EditReview };
