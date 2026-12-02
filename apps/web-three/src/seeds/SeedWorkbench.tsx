import { useEffect, useId, useMemo, useRef, useState, type ReactNode } from "react";
import {
  addArea,
  describeArea,
  findNode,
  formatSeed,
  parseSeedInput,
  regionAreas,
  removeArea,
  sameSpec,
  setLayerPin,
  setNodeSeed,
  type SavedSeedSpec,
  type SeedSpecStore,
  type SeedSpecStoreSnapshot,
} from "./seedSpecs";
import { loadSeedTools, type SeedTools } from "./seedWasm";
import {
  LAYERS,
  SCALES,
  type ArtifactStatus,
  type Bounds,
  type EditReview,
  type Layer,
  type PlanEntry,
  type ResolvedNode,
  type ResolvedSeed,
  type Scale,
  type SeedSpec,
  type SpecInspection,
} from "./types";
import type { WorldBounds } from "../world/types";

type SeedWorkbenchProps = {
  store: SeedSpecStore;
  snapshot: SeedSpecStoreSnapshot;
  /** The saved spec generating the world; empty while the text seed does. */
  activeId: string;
  textSeed: string;
  onActivate: (id: string) => void;
  /** An edit was applied: regenerate the chunks touching `areas`. */
  onApplied: (areas: WorldBounds[]) => void;
  onClose: () => void;
};

const STATUS_LABEL: Record<ArtifactStatus, string> = {
  new: "new",
  current: "accepted",
  stale: "stale",
  lockedConflict: "locked conflict",
};

function errorText(reason: unknown): string {
  return reason instanceof Error ? reason.message : String(reason);
}

function keyOf(node: string, layer: Layer): string {
  return `${node}/${layer}`;
}

function attempt<T>(run: () => T): { value?: T; error?: string } {
  try {
    return { value: run() };
  } catch (reason) {
    return { error: errorText(reason) };
  }
}

const button =
  "rounded-md border border-white/15 px-2 py-1 text-xs transition hover:bg-white/10 focus-visible:ring-2 focus-visible:ring-sky-300 focus-visible:outline-none disabled:cursor-not-allowed disabled:opacity-40";
const primaryButton =
  "rounded-md bg-white px-3 py-1.5 text-sm font-semibold text-slate-950 transition hover:bg-slate-200 disabled:cursor-not-allowed disabled:opacity-40";
const input =
  "h-7 rounded-md border border-white/15 bg-white/10 px-2 font-mono text-xs text-white outline-none focus:border-white/40";

function OriginBadge({ seed }: { seed: ResolvedSeed }) {
  const pinned = seed.origin === "pinned";
  return (
    <span
      className={`rounded-full border px-1.5 py-px text-[10px] ${
        pinned ? "border-sky-300/50 text-sky-200" : "border-white/15 text-slate-400"
      }`}
      data-origin={seed.origin}
    >
      {pinned ? "pinned" : "inherited"}
    </span>
  );
}

function SeedPinEditor({
  label,
  seed,
  canClear,
  onPin,
  onClear,
}: {
  label: string;
  seed: ResolvedSeed;
  canClear: boolean;
  onPin: (value: number) => void;
  onClear: () => void;
}) {
  const [text, setText] = useState("");
  const value = parseSeedInput(text);
  return (
    <form
      className="flex items-center gap-1"
      onSubmit={(event) => {
        event.preventDefault();
        if (value === undefined) return;
        onPin(value);
        setText("");
      }}
    >
      <input
        aria-label={`Pin ${label} seed`}
        placeholder={formatSeed(seed.value)}
        value={text}
        onChange={(event) => setText(event.currentTarget.value)}
        className={`${input} w-28`}
        spellCheck={false}
        autoComplete="off"
        aria-invalid={text !== "" && value === undefined}
      />
      <button type="submit" disabled={value === undefined} className={button}>
        Pin
      </button>
      <button
        type="button"
        disabled={!canClear || seed.origin !== "pinned"}
        onClick={onClear}
        className={button}
        title="Clear the pin: inherit from the parent again"
      >
        Clear
      </button>
    </form>
  );
}

function AreaForm({
  parent,
  existing,
  onAdd,
}: {
  parent: ResolvedNode;
  existing: readonly ResolvedNode[];
  onAdd: (area: { id: string; scale: Scale; bounds: Bounds }) => void;
}) {
  const finer = SCALES.slice(SCALES.indexOf(parent.scale) + 1);
  const outer = parent.bounds ?? { min: [0, 0], max: [512, 512] };
  const [id, setId] = useState("");
  const [scale, setScale] = useState<Scale | undefined>(finer[0]);
  const [corners, setCorners] = useState([
    outer.min[0],
    outer.min[1],
    outer.min[0] + Math.max(1, Math.floor((outer.max[0] - outer.min[0]) / 2)),
    outer.min[1] + Math.max(1, Math.floor((outer.max[1] - outer.min[1]) / 2)),
  ]);
  if (!scale) return null;
  const taken = existing.some((node) => node.id === id);
  const valid = /^[a-z0-9][a-z0-9_.-]{0,63}$/.test(id) && !taken;
  const labels = ["min x", "min z", "max x", "max z"];
  return (
    <form
      className="mt-2 grid gap-2 rounded-lg border border-dashed border-white/15 p-2"
      onSubmit={(event) => {
        event.preventDefault();
        if (!valid) return;
        onAdd({
          id,
          scale,
          bounds: {
            min: [corners[0] ?? 0, corners[1] ?? 0],
            max: [corners[2] ?? 0, corners[3] ?? 0],
          },
        });
        setId("");
      }}
    >
      <div className="flex flex-wrap items-center gap-1.5 text-xs">
        <input
          aria-label="New area id"
          placeholder="new-area-id"
          value={id}
          onChange={(event) => setId(event.currentTarget.value)}
          className={`${input} w-32`}
          spellCheck={false}
          autoComplete="off"
        />
        <select
          aria-label="New area scale"
          value={scale}
          onChange={(event) => setScale(event.currentTarget.value as Scale)}
          className={`${input} font-sans`}
        >
          {finer.map((option) => (
            <option key={option} value={option} className="bg-slate-900">
              {option}
            </option>
          ))}
        </select>
        {corners.map((value, index) => (
          <input
            key={labels[index]}
            aria-label={`New area ${labels[index]}`}
            title={labels[index]}
            type="number"
            step={1}
            value={value}
            onChange={(event) => {
              const next = [...corners];
              next[index] = Math.trunc(Number(event.currentTarget.value));
              setCorners(next);
            }}
            className={`${input} w-20`}
          />
        ))}
        <button type="submit" disabled={!valid} className={button}>
          Add area
        </button>
      </div>
      <p className="text-[11px] text-slate-500">
        Area inside {parent.id}, in whole world units (min inclusive, max exclusive).
        {taken && " That id is taken."}
      </p>
    </form>
  );
}

function Section({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="space-y-2">
      <h4 className="text-[11px] font-semibold uppercase tracking-[0.16em] text-slate-400">
        {title}
      </h4>
      {children}
    </section>
  );
}

function ImpactReview({
  review,
  entries,
  onUnlock,
  onApply,
  onBack,
}: {
  review: EditReview;
  entries: ReadonlyMap<string, PlanEntry>;
  onUnlock: (node: string, layer: Layer) => void;
  onApply: () => void;
  onBack: () => void;
}) {
  const blocked = review.locked.length > 0;
  const byNode = new Map<string, { layer: Layer; change: string }[]>();
  for (const entry of review.impact) {
    const list = byNode.get(entry.key.node) ?? [];
    list.push({ layer: entry.key.layer, change: entry.change });
    byNode.set(entry.key.node, list);
  }
  return (
    <div className="space-y-4" data-impact-review>
      <Section title={`Affected outputs · ${review.impact.length}`}>
        {review.impact.length === 0 ? (
          <p className="text-xs text-slate-400">No output changes.</p>
        ) : (
          <ul className="space-y-1 text-xs">
            {[...byNode].map(([node, layers]) => (
              <li key={node} className="flex flex-wrap items-center gap-1.5">
                <span className="w-28 truncate font-mono text-slate-200">{node}</span>
                {layers.map(({ layer, change }) => {
                  const plan = entries.get(keyOf(node, layer));
                  const locked = review.locked.some(
                    (key) => key.node === node && key.layer === layer,
                  );
                  return (
                    <span
                      key={layer}
                      className={`rounded border px-1.5 py-px ${
                        locked
                          ? "border-amber-300/60 bg-amber-950/40 text-amber-100"
                          : "border-white/15 text-slate-300"
                      }`}
                      data-impact={`${node}/${layer}`}
                    >
                      {locked && "🔒 "}
                      {layer} · {change}
                      {plan && plan.status !== "new" && !locked ? ` · replaces accepted` : ""}
                    </span>
                  );
                })}
              </li>
            ))}
          </ul>
        )}
      </Section>

      <Section title={`Regenerated areas · ${review.regions.length}`}>
        {review.regions.length === 0 ? (
          <p className="text-xs text-slate-400">
            Nothing in the world generates differently; no chunk is rebuilt.
          </p>
        ) : (
          <ul className="grid gap-0.5 font-mono text-[11px] text-slate-300">
            {review.regions.map((region) => (
              <li key={`${region.layer}:${describeArea(region.area)}`}>
                {region.layer.padEnd(8, " ")} {describeArea(region.area)}
              </li>
            ))}
          </ul>
        )}
        <p className="text-[11px] text-slate-500">
          Only chunks touching these areas are generated again; the rest of the world is kept.
        </p>
      </Section>

      {blocked && (
        <div
          role="alert"
          className="space-y-2 rounded-lg border border-amber-300/40 bg-amber-950/30 p-3 text-xs text-amber-100"
        >
          <p>
            This edit would replace locked output. Locked output is never replaced silently: unlock
            it explicitly to accept the regenerated result, or go back and change the edit.
          </p>
          <ul className="flex flex-wrap gap-1.5">
            {review.locked.map((key) => (
              <li key={keyOf(key.node, key.layer)}>
                <button
                  type="button"
                  className={button}
                  onClick={() => onUnlock(key.node, key.layer)}
                >
                  Unlock {key.node}/{key.layer}
                </button>
              </li>
            ))}
          </ul>
        </div>
      )}

      <div className="flex justify-end gap-2">
        <button type="button" onClick={onBack} className={button}>
          Back to editing
        </button>
        <button type="button" disabled={blocked} onClick={onApply} className={primaryButton}>
          Apply &amp; regenerate
        </button>
      </div>
    </div>
  );
}

/**
 * Hierarchical seed controls (#87) over the saved spec store: the area tree,
 * effective seeds per layer, pins, locks, impact preview and scoped
 * regeneration. Edits form a draft; nothing changes the world or the saved
 * spec until the author reviews the impact and applies it.
 */
export function SeedWorkbench({
  store,
  snapshot,
  activeId,
  textSeed,
  onActivate,
  onApplied,
  onClose,
}: SeedWorkbenchProps) {
  const baseId = useId();
  const closeButton = useRef<HTMLButtonElement>(null);
  const [tools, setTools] = useState<SeedTools>();
  const [toolsError, setToolsError] = useState<string>();
  const active: SavedSeedSpec | undefined = snapshot.specs.find((spec) => spec.id === activeId);
  const [draft, setDraft] = useState<SeedSpec | undefined>(active?.spec);
  const [selected, setSelected] = useState<string>(active?.spec.world.id ?? "world");
  const [reviewing, setReviewing] = useState(false);
  const [message, setMessage] = useState<string>();
  const [error, setError] = useState<string>();
  const [importText, setImportText] = useState<string>();
  const [exportOpen, setExportOpen] = useState(false);

  useEffect(() => {
    let cancelled = false;
    loadSeedTools()
      .then((loaded) => !cancelled && setTools(loaded))
      .catch((reason: unknown) => !cancelled && setToolsError(errorText(reason)));
    return () => {
      cancelled = true;
    };
  }, []);

  useEffect(() => {
    closeButton.current?.focus();
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        onClose();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [onClose]);

  // A different active spec starts a fresh draft.
  useEffect(() => {
    setDraft(active?.spec);
    setSelected(active?.spec.world.id ?? "world");
    setReviewing(false);
    setError(undefined);
  }, [active?.id]);

  const applied = active?.spec;
  const ledger = active?.ledger;
  const dirty = !!(applied && draft && !sameSpec(applied, draft));

  const appliedInspection = useMemo(
    () => (tools && applied && ledger ? attempt(() => tools.inspect(applied, ledger)) : {}),
    [tools, applied, ledger],
  );
  const draftInspection = useMemo(
    () =>
      tools && draft && ledger
        ? dirty
          ? attempt(() => tools.inspect(draft, ledger))
          : appliedInspection
        : {},
    [tools, draft, ledger, dirty, appliedInspection],
  );
  const review = useMemo(
    () =>
      tools && applied && draft && ledger && dirty && draftInspection.value
        ? attempt(() => tools.review(applied, draft, ledger))
        : {},
    [tools, applied, draft, ledger, dirty, draftInspection.value],
  );

  const shownTree: SpecInspection | undefined = draftInspection.value;
  const appliedEntries = useMemo(
    () =>
      new Map(
        (appliedInspection.value?.plan.entries ?? []).map((entry) => [
          keyOf(entry.key.node, entry.key.layer),
          entry,
        ]),
      ),
    [appliedInspection.value],
  );
  const appliedNodes = useMemo(
    () => new Map((appliedInspection.value?.tree.nodes ?? []).map((node) => [node.id, node])),
    [appliedInspection.value],
  );
  const impacted = useMemo(
    () =>
      new Set((review.value?.impact ?? []).map((entry) => keyOf(entry.key.node, entry.key.layer))),
    [review.value],
  );

  const nodes = shownTree?.tree.nodes ?? [];
  const depth = new Map<string, number>();
  for (const node of nodes) depth.set(node.id, node.parent ? (depth.get(node.parent) ?? 0) + 1 : 0);
  const current = nodes.find((node) => node.id === selected) ?? nodes[0];

  const editDraft = (change: (spec: SeedSpec) => SeedSpec) => {
    if (!draft) return;
    const result = attempt(() => change(draft));
    if (result.value) {
      setDraft(result.value);
      setReviewing(false);
      setMessage(undefined);
      setError(undefined);
    } else setError(result.error);
  };

  const saveLedger = (next: SavedSeedSpec["ledger"]) => {
    if (active) store.save({ ...active, ledger: next });
  };

  const setLock = (node: string, layer: Layer, locked: boolean) => {
    if (!tools || !ledger) return;
    const result = attempt(() => tools.setLock(ledger, node, layer, locked));
    if (result.value) saveLedger(result.value);
    else setError(result.error);
  };

  const createFromText = () => {
    if (!tools) return;
    const result = attempt(() => {
      const spec = tools.fromText(textSeed);
      const id = store.freshId(textSeed);
      store.save({ id, name: `Seed “${textSeed}”`, spec, ledger: tools.ledgerAccepting(spec) });
      return id;
    });
    if (result.value) onActivate(result.value);
    else setError(result.error);
  };

  const importSpec = () => {
    if (!tools || importText === undefined) return;
    const result = attempt(() => {
      const spec = JSON.parse(importText) as SeedSpec;
      const ledgerForSpec = tools.ledgerAccepting(spec);
      const id = store.freshId(`imported-${spec.world?.id ?? "spec"}`);
      store.save({ id, name: `Imported ${spec.world.id}`, spec, ledger: ledgerForSpec });
      return id;
    });
    if (result.value) {
      setImportText(undefined);
      onActivate(result.value);
    } else setError(result.error);
  };

  const apply = () => {
    if (!tools || !active || !draft) return;
    const result = attempt(() => tools.apply(active.spec, draft, active.ledger));
    if (!result.value) {
      setError(result.error);
      return;
    }
    const { ledger: nextLedger, review: appliedReview } = result.value;
    store.save({ ...active, spec: draft, ledger: nextLedger });
    onApplied(regionAreas(appliedReview.regions));
    setReviewing(false);
    setMessage(
      `Applied: ${appliedReview.impact.length} outputs accepted, ${appliedReview.regions.length} areas regenerating.`,
    );
  };

  const layerRows = current
    ? LAYERS.map((layer, index) => {
        const seed = current.layers[index]!;
        const plan = appliedEntries.get(keyOf(current.id, layer));
        const before = appliedNodes.get(current.id)?.layers[index];
        return { layer, seed, plan, changed: !before || before.value !== seed.value };
      })
    : [];

  return (
    <div
      className="absolute inset-0 z-40 flex justify-end bg-slate-950/55 backdrop-blur-[2px]"
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) onClose();
      }}
      data-seed-workbench
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-labelledby={`${baseId}-title`}
        className="flex h-full w-full max-w-4xl flex-col border-l border-white/15 bg-slate-950/95 text-white shadow-2xl"
      >
        <header className="flex flex-wrap items-center justify-between gap-2 border-b border-white/10 px-4 py-3">
          <div className="flex min-w-0 flex-wrap items-center gap-2">
            <h2 id={`${baseId}-title`} className="text-base font-semibold">
              World seeds
            </h2>
            <select
              aria-label="Seed spec generating the world"
              value={activeId}
              onChange={(event) => onActivate(event.currentTarget.value)}
              className={`${input} h-8 font-sans text-sm`}
              disabled={dirty}
              title={dirty ? "Apply or discard the pending edit first" : undefined}
            >
              <option value="" className="bg-slate-900">
                Text seed “{textSeed}”
              </option>
              {snapshot.specs.map((spec) => (
                <option key={spec.id} value={spec.id} className="bg-slate-900">
                  {spec.name}
                </option>
              ))}
            </select>
          </div>
          <div className="flex flex-wrap items-center gap-1.5">
            <button
              type="button"
              className={button}
              disabled={!tools}
              onClick={() => setImportText(importText === undefined ? "" : undefined)}
            >
              Import JSON
            </button>
            {active && (
              <>
                <button type="button" className={button} onClick={() => setExportOpen(!exportOpen)}>
                  Export JSON
                </button>
                <button
                  type="button"
                  className={button}
                  disabled={dirty}
                  onClick={() => {
                    store.remove(active.id);
                    onActivate("");
                  }}
                >
                  Delete spec
                </button>
              </>
            )}
            <button
              ref={closeButton}
              type="button"
              onClick={onClose}
              className="rounded-lg border border-white/15 px-3 py-1.5 text-sm transition hover:bg-white/10 focus-visible:ring-2 focus-visible:ring-sky-300 focus-visible:outline-none"
            >
              Close
            </button>
          </div>
        </header>

        <div className="flex-1 overflow-y-auto px-4 py-4">
          {(toolsError || snapshot.notices.length > 0) && (
            <ul className="mb-3 space-y-1 rounded-lg border border-amber-300/30 bg-amber-950/30 p-3 text-xs text-amber-100">
              {toolsError && <li>Seed tools could not load ({toolsError}).</li>}
              {snapshot.notices.map((notice) => (
                <li key={notice}>{notice}</li>
              ))}
            </ul>
          )}
          {error && (
            <p
              role="alert"
              className="mb-3 rounded-lg border border-red-400/30 bg-red-950/30 p-2 text-xs text-red-100"
            >
              {error}
            </p>
          )}
          {message && (
            <p role="status" className="mb-3 text-xs text-emerald-200" data-seed-message>
              {message}
            </p>
          )}

          {importText !== undefined && (
            <div className="mb-4 space-y-2">
              <textarea
                aria-label="Seed spec JSON to import"
                value={importText}
                onChange={(event) => setImportText(event.currentTarget.value)}
                placeholder='{"version": 1, "world": {"id": "world", "scale": "world", "seed": 1}}'
                className="h-32 w-full rounded-lg border border-white/15 bg-white/5 p-2 font-mono text-xs"
              />
              <button type="button" className={button} onClick={importSpec}>
                Import as a new spec
              </button>
            </div>
          )}
          {exportOpen && active && (
            <textarea
              aria-label="Applied seed spec JSON"
              readOnly
              value={JSON.stringify(active.spec, null, 2)}
              className="mb-4 h-40 w-full rounded-lg border border-white/15 bg-white/5 p-2 font-mono text-xs"
            />
          )}

          {!active ? (
            <div className="max-w-lg space-y-3 text-sm text-slate-300">
              <p>
                The world generates from the text seed <strong>“{textSeed}”</strong>, one seed for
                every area and layer.
              </p>
              <p className="text-xs text-slate-400">
                A seed spec gives the world a tree of continents, regions and subregions with their
                own seeds per layer. Created from the current seed, it generates exactly the same
                world until you change it.
              </p>
              <button
                type="button"
                className={primaryButton}
                disabled={!tools}
                onClick={createFromText}
              >
                Create a seed spec from “{textSeed}”
              </button>
            </div>
          ) : (
            <div className="grid gap-4 md:grid-cols-[15rem_1fr]">
              <nav aria-label="Area tree" className="space-y-0.5">
                {nodes.map((node) => {
                  const pinned =
                    node.seed.origin === "pinned" ||
                    node.layers.some((seed) => seed.origin === "pinned");
                  const locked = LAYERS.some(
                    (layer) => appliedEntries.get(keyOf(node.id, layer))?.locked,
                  );
                  const touched = LAYERS.some((layer) => impacted.has(keyOf(node.id, layer)));
                  return (
                    <button
                      key={node.id}
                      type="button"
                      onClick={() => setSelected(node.id)}
                      aria-current={node.id === current?.id}
                      data-area={node.id}
                      className={`flex w-full items-center gap-1.5 rounded-md px-2 py-1 text-left text-xs transition ${
                        node.id === current?.id ? "bg-sky-400/20 text-white" : "hover:bg-white/10"
                      }`}
                      style={{ paddingLeft: `${0.5 + (depth.get(node.id) ?? 0) * 0.9}rem` }}
                    >
                      <span className="truncate font-mono">{node.id}</span>
                      <span className="text-[10px] text-slate-500">{node.scale}</span>
                      <span className="ml-auto flex gap-1 text-[10px]">
                        {touched && (
                          <span className="text-amber-300" title="Changed by the pending edit">
                            ●
                          </span>
                        )}
                        {pinned && (
                          <span className="text-sky-300" title="Has a seed pin">
                            pin
                          </span>
                        )}
                        {locked && <span title="Has locked output">🔒</span>}
                      </span>
                    </button>
                  );
                })}
                {draftInspection.error && (
                  <p role="alert" className="mt-2 text-xs text-red-200">
                    The edited spec is invalid: {draftInspection.error}
                  </p>
                )}
              </nav>

              {current && draft && (
                <div className="space-y-4" data-area-details={current.id}>
                  <div>
                    <div className="flex flex-wrap items-baseline gap-2">
                      <h3 className="font-mono text-sm font-semibold">{current.id}</h3>
                      <span className="text-xs text-slate-400">{current.scale}</span>
                      <span className="text-xs text-slate-500">
                        {current.bounds ? describeArea(current.bounds) : "unbounded"}
                      </span>
                    </div>
                    <p className="mt-1 text-[11px] text-slate-500">
                      Pins fix a seed; locks protect accepted output. A pinned area can still change
                      when shared world context changes, and locked output is never replaced without
                      unlocking it.
                    </p>
                  </div>

                  <Section title="Area seed">
                    <div className="flex flex-wrap items-center gap-2 text-xs">
                      <span className="font-mono">{formatSeed(current.seed.value)}</span>
                      <OriginBadge seed={current.seed} />
                      <SeedPinEditor
                        label={`${current.id} area`}
                        seed={current.seed}
                        canClear={current.scale !== "world"}
                        onPin={(value) => editDraft((spec) => setNodeSeed(spec, current.id, value))}
                        onClear={() =>
                          editDraft((spec) => setNodeSeed(spec, current.id, undefined))
                        }
                      />
                    </div>
                    <p className="text-[11px] text-slate-500">
                      Without layer pins, every layer of this area and the areas inside it derives
                      from this seed.
                    </p>
                  </Section>

                  <Section title="Layers">
                    <table className="w-full text-xs">
                      <thead className="text-left text-[10px] uppercase tracking-wider text-slate-500">
                        <tr>
                          <th className="py-1 font-medium">Layer</th>
                          <th className="font-medium">Effective seed</th>
                          <th className="font-medium">Pin</th>
                          <th className="font-medium">Output</th>
                        </tr>
                      </thead>
                      <tbody>
                        {layerRows.map(({ layer, seed, plan, changed }) => (
                          <tr
                            key={layer}
                            className="border-t border-white/5 align-middle"
                            data-layer-row={layer}
                          >
                            <td className="py-1.5 pr-2 font-medium">{layer}</td>
                            <td className="pr-2">
                              <div className="flex items-center gap-1.5">
                                <span className="font-mono" data-effective-seed>
                                  {formatSeed(seed.value)}
                                </span>
                                <OriginBadge seed={seed} />
                                {dirty && changed && (
                                  <span className="text-[10px] text-amber-300">edited</span>
                                )}
                              </div>
                            </td>
                            <td className="pr-2">
                              <SeedPinEditor
                                label={`${current.id} ${layer}`}
                                seed={seed}
                                canClear
                                onPin={(value) =>
                                  editDraft((spec) => setLayerPin(spec, current.id, layer, value))
                                }
                                onClear={() =>
                                  editDraft((spec) =>
                                    setLayerPin(spec, current.id, layer, undefined),
                                  )
                                }
                              />
                            </td>
                            <td>
                              {plan ? (
                                <div className="flex items-center gap-1.5">
                                  <span
                                    className={`text-[11px] ${
                                      plan.locked ? "text-amber-200" : "text-slate-400"
                                    }`}
                                    data-output-status={plan.status}
                                  >
                                    {plan.locked ? "🔒 locked" : STATUS_LABEL[plan.status]}
                                  </span>
                                  {plan.status !== "new" && (
                                    <button
                                      type="button"
                                      className={button}
                                      onClick={() => setLock(current.id, layer, !plan.locked)}
                                      aria-pressed={plan.locked}
                                    >
                                      {plan.locked ? "Unlock" : "Lock"}
                                    </button>
                                  )}
                                </div>
                              ) : (
                                <span className="text-[11px] text-slate-500">not applied yet</span>
                              )}
                            </td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  </Section>

                  <Section title="Areas inside">
                    <AreaForm
                      key={current.id}
                      parent={current}
                      existing={nodes}
                      onAdd={(area) => editDraft((spec) => addArea(spec, current.id, area))}
                    />
                    {current.scale !== "world" && findNode(draft, current.id) && (
                      <button
                        type="button"
                        className={button}
                        onClick={() => {
                          editDraft((spec) => removeArea(spec, current.id));
                          setSelected(current.parent ?? draft.world.id);
                        }}
                      >
                        Remove {current.id} and the areas inside it
                      </button>
                    )}
                  </Section>
                </div>
              )}
            </div>
          )}
        </div>

        {active && dirty && (
          <div className="border-t border-amber-300/20 bg-slate-900/95 px-4 py-3" data-pending-edit>
            {reviewing && review.value ? (
              <ImpactReview
                review={review.value}
                entries={appliedEntries}
                onUnlock={(node, layer) => setLock(node, layer, false)}
                onApply={apply}
                onBack={() => setReviewing(false)}
              />
            ) : (
              <div className="flex flex-wrap items-center justify-between gap-2">
                <span className="text-xs text-amber-100">
                  {review.value
                    ? `Pending edit: ${review.value.impact.length} outputs affected, ${review.value.regions.length} areas to regenerate${
                        review.value.locked.length > 0
                          ? `, ${review.value.locked.length} locked`
                          : ""
                      }. Nothing changes until you apply it.`
                    : (review.error ?? "Pending edit is invalid; fix or discard it.")}
                </span>
                <div className="flex gap-2">
                  <button
                    type="button"
                    className={button}
                    onClick={() => {
                      setDraft(active.spec);
                      setError(undefined);
                    }}
                  >
                    Discard
                  </button>
                  <button
                    type="button"
                    className={primaryButton}
                    disabled={!review.value}
                    onClick={() => setReviewing(true)}
                  >
                    Preview impact
                  </button>
                </div>
              </div>
            )}
          </div>
        )}

        <footer className="border-t border-white/10 px-4 py-2 text-[11px] text-slate-500">
          {snapshot.persistent
            ? "Seed specs are saved on this device in the docs/seeds.md format; settings keep only which one is active."
            : "Seed specs are not saved: browser storage is unavailable."}
        </footer>
      </div>
    </div>
  );
}
