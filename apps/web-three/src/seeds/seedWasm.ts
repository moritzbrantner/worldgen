import { loadWasm } from "../world/loadWorld";
import type {
  AppliedEdit,
  EditReview,
  Layer,
  ReviewLedger,
  SeedSpec,
  SpecInspection,
} from "./types";

type WasmModule = Awaited<ReturnType<typeof loadWasm>>;

function call<T>(run: () => string): T {
  try {
    return JSON.parse(run()) as T;
  } catch (reason) {
    throw reason instanceof Error ? reason : new Error(String(reason));
  }
}

/**
 * The seed rules of `worldgen-core` over WASM: resolution, impact review,
 * application and locks. Inputs and outputs are the saved JSON documents.
 */
export class SeedTools {
  constructor(private readonly wasm: WasmModule) {}

  /** The saved spec of a text-seeded world, which generates exactly that world. */
  fromText(seed: string): SeedSpec {
    return call(() => this.wasm.seed_spec_from_text(seed));
  }

  ledgerAccepting(spec: SeedSpec): ReviewLedger {
    return call(() => this.wasm.seed_ledger_accepting(JSON.stringify(spec)));
  }

  inspect(spec: SeedSpec, ledger: ReviewLedger): SpecInspection {
    return call(() => this.wasm.inspect_seed_spec(JSON.stringify(spec), JSON.stringify(ledger)));
  }

  review(applied: SeedSpec, draft: SeedSpec, ledger: ReviewLedger): EditReview {
    return call(() =>
      this.wasm.review_seed_edit(
        JSON.stringify(applied),
        JSON.stringify(draft),
        JSON.stringify(ledger),
      ),
    );
  }

  apply(applied: SeedSpec, draft: SeedSpec, ledger: ReviewLedger): AppliedEdit {
    return call(() =>
      this.wasm.apply_seed_edit(
        JSON.stringify(applied),
        JSON.stringify(draft),
        JSON.stringify(ledger),
      ),
    );
  }

  setLock(ledger: ReviewLedger, node: string, layer: Layer, locked: boolean): ReviewLedger {
    return call(() =>
      this.wasm.set_seed_artifact_lock(JSON.stringify(ledger), node, layer, locked),
    );
  }
}

let tools: Promise<SeedTools> | undefined;

export function loadSeedTools(): Promise<SeedTools> {
  tools ??= loadWasm().then((wasm) => new SeedTools(wasm));
  return tools;
}
