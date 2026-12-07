import { useEffect, useId, useRef, type ReactNode } from "react";
import type {
  SettingDefinition,
  SettingState,
  SettingValue,
} from "@moritzbrantner/settings-browser";
import {
  CATEGORY_DEVELOPER,
  CATEGORY_GRAPHICS,
  CATEGORY_GRASS,
  GRASS_PRESET_NAMES,
  GRASS_SETTING_IDS,
  CATEGORY_WORLD,
  DEVELOPER_SETTING_IDS,
  GRAPHICS_SETTING_IDS,
  localize,
  SETTING_DEFINITIONS,
  SETTING_IDS,
  SETTING_PRESENTATION,
  textValue,
  WORLD_SETTING_IDS,
  type SettingId,
} from "./definitions";
import type { SettingsSnapshot, WorldgenSettings } from "./worldgenSettings";
import type { RendererBackend } from "../world/types";
import type { SavedSeedSpec } from "../seeds/seedSpecs";

type SettingsMenuProps = {
  settings: WorldgenSettings;
  snapshot: SettingsSnapshot;
  activeBackend: RendererBackend;
  /** Saved seed specs the World section can activate. */
  seedSpecs: readonly SavedSeedSpec[];
  /** The text seed generating the world when no spec is active. */
  textSeed: string;
  onOpenSeeds: () => void;
  onClose: () => void;
};

const SECTIONS: { category: string; ids: readonly SettingId[]; reset: string }[] = [
  { category: CATEGORY_GRAPHICS, ids: GRAPHICS_SETTING_IDS, reset: "Reset graphics" },
  { category: CATEGORY_WORLD, ids: WORLD_SETTING_IDS, reset: "Reset world" },
  { category: CATEGORY_DEVELOPER, ids: DEVELOPER_SETTING_IDS, reset: "Reset developer settings" },
  { category: CATEGORY_GRASS, ids: GRASS_SETTING_IDS, reset: "Reset Grass Lab" },
];

const URL_SWITCH: Record<SettingId, string> = {
  [SETTING_IDS.rendererBackend]: "?renderer=",
  [SETTING_IDS.diagnostics]: "?diagnostics= / ?physics=probe",
  [SETTING_IDS.grassEnabled]: "?grass=",
  [SETTING_IDS.grassDensity]: "?grass=",
  [SETTING_IDS.grassHeight]: "?grass=",
  [SETTING_IDS.grassCoverage]: "?grass=",
  [SETTING_IDS.grassTransition]: "?grass=",
  [SETTING_IDS.grassWind]: "?grass=",
  [SETTING_IDS.grassDiagnostic]: "?grass=diagnostic",
  [SETTING_IDS.seedSpec]: "",
};

function activeBackendLabel(backend: RendererBackend): string {
  if (backend === "webgpu") return "WebGPU";
  if (backend === "webgl2") return "WebGL 2";
  return "initializing";
}

function definitionOf(id: string): SettingDefinition | undefined {
  return SETTING_DEFINITIONS.find((definition) => definition.id === id);
}

function presentationOf(id: string) {
  return SETTING_PRESENTATION.find((entry) => entry.id === id)?.metadata;
}

function provenanceLabel(state: SettingState): string {
  switch (state.provenance.type) {
    case "command_line_override":
      return "Set by URL";
    case "default":
      return "Default";
    default:
      return "Changed";
  }
}

function unavailableReason(state: SettingState, activeBackend: RendererBackend): string {
  if (state.availability.reasons.some((reason) => reason.type === "missing_capability")) {
    return "Waiting for the renderer to report its capabilities.";
  }
  return `Unavailable with the active renderer (${activeBackendLabel(activeBackend)}).`;
}

function Row({
  id,
  state,
  title,
  description,
  detail,
  children,
}: {
  id: string;
  state: SettingState;
  title: string;
  description?: string;
  detail?: ReactNode;
  children: ReactNode;
}) {
  const urlOverride = state.provenance.type === "command_line_override";
  return (
    <div
      className="rounded-lg border border-white/10 bg-white/[0.04] p-3"
      data-setting-row={state.id}
    >
      <div className="flex items-start justify-between gap-3">
        <div className="min-w-0">
          <div id={`${id}-label`} className="text-sm font-medium text-white">
            {title}
          </div>
          {description && (
            <p id={`${id}-description`} className="mt-0.5 text-xs text-slate-400">
              {description}
            </p>
          )}
        </div>
        <span
          className={`shrink-0 rounded-full border px-2 py-0.5 text-[11px] ${
            urlOverride
              ? "border-amber-300/40 text-amber-200"
              : state.provenance.type === "default"
                ? "border-white/15 text-slate-400"
                : "border-sky-300/40 text-sky-200"
          }`}
          data-provenance={state.provenance.type}
        >
          {provenanceLabel(state)}
        </span>
      </div>
      <div className="mt-2">{children}</div>
      {urlOverride && (
        <p className="mt-2 text-xs text-amber-200/80">
          The URL switch {URL_SWITCH[state.id as SettingId]} decides this value for this page load.
          Your choice is kept underneath and returns without the switch.
        </p>
      )}
      {detail}
    </div>
  );
}

function BoolControl({
  id,
  state,
  disabled,
  onChange,
}: {
  id: string;
  state: SettingState;
  disabled: boolean;
  onChange: (value: SettingValue) => void;
}) {
  const checked = state.value.type === "bool" && state.value.value;
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-labelledby={`${id}-label`}
      aria-describedby={`${id}-description`}
      disabled={disabled}
      onClick={() => onChange({ type: "bool", value: !checked })}
      className="group inline-flex items-center gap-2 rounded-full text-xs text-slate-200 outline-none focus-visible:ring-2 focus-visible:ring-sky-300 disabled:cursor-not-allowed disabled:opacity-50"
    >
      <span
        className={`relative h-5 w-9 rounded-full transition ${checked ? "bg-sky-400" : "bg-white/20"}`}
      >
        <span
          className={`absolute top-0.5 h-4 w-4 rounded-full bg-white shadow transition-all ${
            checked ? "left-[1.125rem]" : "left-0.5"
          }`}
        />
      </span>
      {checked ? "On" : "Off"}
    </button>
  );
}

/** A slider for `number` and `integer` settings, with the value beside it. */
function NumberControl({
  id,
  definition,
  state,
  disabled,
  onChange,
}: {
  id: string;
  definition: SettingDefinition;
  state: SettingState;
  disabled: boolean;
  onChange: (value: SettingValue) => void;
}) {
  const { kind } = definition;
  if (kind.type !== "number" && kind.type !== "integer") return null;
  const value =
    state.value.type === "number" || state.value.type === "integer" ? state.value.value : kind.min;
  const step = kind.type === "integer" ? 1 : kind.max - kind.min > 20 ? 1 : 0.5;
  return (
    <div className="flex items-center gap-3">
      <input
        type="range"
        min={kind.min}
        max={kind.max}
        step={step}
        value={value}
        disabled={disabled}
        aria-labelledby={`${id}-label`}
        aria-describedby={`${id}-description`}
        onChange={(event) => {
          const next = Number(event.currentTarget.value);
          onChange(
            kind.type === "integer"
              ? { type: "integer", value: Math.round(next) }
              : { type: "number", value: next },
          );
        }}
        className="w-full accent-sky-400 disabled:opacity-50"
      />
      <span className="w-12 shrink-0 text-right text-sm tabular-nums text-slate-200">{value}</span>
    </div>
  );
}

function ChoiceControl({
  id,
  definition,
  labelPrefix,
  state,
  disabled,
  onChange,
}: {
  id: string;
  definition: SettingDefinition;
  /** The label key without `.label`; option labels are `<prefix>.choice.<option>`. */
  labelPrefix: string;
  state: SettingState;
  disabled: boolean;
  onChange: (value: SettingValue) => void;
}) {
  if (definition.kind.type !== "choice") return null;
  const selected = state.value.type === "choice" ? state.value.value : undefined;
  return (
    <div
      role="radiogroup"
      aria-labelledby={`${id}-label`}
      aria-describedby={`${id}-description`}
      className="grid gap-1.5"
    >
      {definition.kind.options.map((option) => (
        <label
          key={option}
          className="flex cursor-pointer items-center gap-2 rounded-md px-1 py-0.5 text-sm text-slate-200 has-[:disabled]:cursor-not-allowed has-[:disabled]:opacity-50"
        >
          <input
            type="radio"
            name={id}
            value={option}
            checked={selected === option}
            disabled={disabled}
            onChange={() => onChange({ type: "choice", value: option })}
            className="accent-sky-400"
          />
          {localize(`${labelPrefix}.choice.${option}`)}
        </label>
      ))}
    </div>
  );
}

function SeedSpecControl({
  id,
  state,
  specs,
  textSeed,
  disabled,
  onChange,
  onOpenSeeds,
}: {
  id: string;
  state: SettingState;
  specs: readonly SavedSeedSpec[];
  textSeed: string;
  disabled: boolean;
  onChange: (value: SettingValue) => void;
  onOpenSeeds: () => void;
}) {
  const selected = state.value.type === "text" ? state.value.value : "";
  const missing = selected !== "" && !specs.some((spec) => spec.id === selected);
  return (
    <div className="flex flex-wrap items-center gap-2">
      <select
        aria-labelledby={`${id}-label`}
        aria-describedby={`${id}-description`}
        value={selected}
        disabled={disabled}
        onChange={(event) => onChange(textValue(event.currentTarget.value))}
        className="h-8 max-w-full rounded-md border border-white/15 bg-white/10 px-2 text-sm text-white outline-none focus:border-white/40"
      >
        <option value="" className="bg-slate-900">
          Text seed “{textSeed}”
        </option>
        {specs.map((spec) => (
          <option key={spec.id} value={spec.id} className="bg-slate-900">
            {spec.name}
          </option>
        ))}
        {missing && (
          <option value={selected} className="bg-slate-900">
            Missing spec {selected}
          </option>
        )}
      </select>
      <button
        type="button"
        onClick={onOpenSeeds}
        className="rounded-md border border-white/15 px-2 py-1 text-xs transition hover:bg-white/10 focus-visible:ring-2 focus-visible:ring-sky-300 focus-visible:outline-none"
      >
        Open seed workbench
      </button>
      {missing && (
        <p className="w-full text-xs text-amber-200">
          The saved spec {selected} no longer exists; the text seed generates the world.
        </p>
      )}
    </div>
  );
}

export function SettingsMenu({
  settings,
  snapshot,
  activeBackend,
  seedSpecs,
  textSeed,
  onOpenSeeds,
  onClose,
}: SettingsMenuProps) {
  const baseId = useId();
  const closeButton = useRef<HTMLButtonElement>(null);
  const { states, staged, notices, persistence } = snapshot;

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

  const change = (definition: SettingDefinition, value: SettingValue) => {
    const id = definition.id as SettingId;
    if (definition.apply_mode === "immediate") settings.set(id, value);
    else settings.stage(id, value);
  };

  const rendererState = states.get(SETTING_IDS.rendererBackend);
  const requested = rendererState?.value.type === "choice" ? rendererState.value.value : "auto";

  return (
    <div
      className="absolute inset-0 z-40 flex justify-end bg-slate-950/55 backdrop-blur-[2px]"
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) onClose();
      }}
      data-settings-menu
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-labelledby={`${baseId}-title`}
        className="flex h-full w-full max-w-md flex-col border-l border-white/15 bg-slate-950/95 text-white shadow-2xl"
      >
        <header className="flex items-center justify-between border-b border-white/10 px-4 py-3">
          <h2 id={`${baseId}-title`} className="text-base font-semibold">
            Settings
          </h2>
          <button
            ref={closeButton}
            type="button"
            onClick={onClose}
            className="rounded-lg border border-white/15 px-3 py-1.5 text-sm transition hover:bg-white/10 focus-visible:ring-2 focus-visible:ring-sky-300 focus-visible:outline-none"
          >
            Close
          </button>
        </header>

        <div className="flex-1 space-y-5 overflow-y-auto px-4 py-4">
          {notices.length > 0 && (
            <ul className="space-y-1 rounded-lg border border-amber-300/30 bg-amber-950/30 p-3 text-xs text-amber-100">
              {notices.map((notice) => (
                <li key={notice}>{notice}</li>
              ))}
            </ul>
          )}

          {SECTIONS.map(({ category, ids, reset }) => (
            <section key={category} aria-labelledby={`${baseId}-${category}`}>
              <div className="mb-2 flex items-center justify-between gap-2">
                <h3
                  id={`${baseId}-${category}`}
                  className="text-xs font-semibold uppercase tracking-[0.16em] text-slate-300"
                >
                  {localize(category)}
                </h3>
                <button
                  type="button"
                  onClick={() => settings.reset(ids)}
                  aria-label={reset}
                  className="shrink-0 rounded-md px-2 py-1 text-xs text-slate-300 transition hover:bg-white/10 hover:text-white focus-visible:ring-2 focus-visible:ring-sky-300 focus-visible:outline-none"
                >
                  Reset
                </button>
              </div>
              {category === CATEGORY_GRASS && (
                <p className="mb-2 text-xs text-amber-200/90" data-grass-not-drawn>
                  The meadow is not drawn while render-engine draws the world: it has no grass yet.
                  These settings are kept for its port.
                </p>
              )}
              {category === CATEGORY_GRASS && (
                <div className="mb-2 flex flex-wrap gap-1.5" data-grass-presets>
                  {GRASS_PRESET_NAMES.map((preset) => (
                    <button
                      key={preset}
                      type="button"
                      onClick={() => settings.applyGrassPreset(preset)}
                      className="rounded-md border border-white/15 px-2.5 py-1 text-xs capitalize text-slate-200 transition hover:bg-white/10 focus-visible:ring-2 focus-visible:ring-sky-300 focus-visible:outline-none"
                    >
                      {preset}
                    </button>
                  ))}
                </div>
              )}
              <div className="space-y-2">
                {ids.map((settingId) => {
                  const definition = definitionOf(settingId);
                  const metadata = presentationOf(settingId);
                  const state = states.get(settingId);
                  if (!definition || !metadata || !state) return null;
                  if (state.availability.status === "hidden") return null;
                  const rowId = `${baseId}-${settingId.replace(/\./g, "-")}`;
                  const urlOverride = state.provenance.type === "command_line_override";
                  const unavailable = state.availability.status !== "available";
                  const disabled = urlOverride || unavailable;
                  const onChange = (value: SettingValue) => change(definition, value);
                  const isRenderer = settingId === SETTING_IDS.rendererBackend;
                  return (
                    <Row
                      key={settingId}
                      id={rowId}
                      state={state}
                      title={localize(metadata.label_key)}
                      description={
                        metadata.description_key ? localize(metadata.description_key) : undefined
                      }
                      detail={
                        <>
                          {unavailable && !urlOverride && (
                            <p className="mt-2 text-xs text-slate-400">
                              {unavailableReason(state, activeBackend)}
                            </p>
                          )}
                          {isRenderer && (
                            <p className="mt-2 text-xs text-slate-400" data-active-backend>
                              Requested: {localize(`settings.renderer_backend.choice.${requested}`)}
                              {" · "}Active: {activeBackendLabel(activeBackend)}
                            </p>
                          )}
                        </>
                      }
                    >
                      {settingId === SETTING_IDS.seedSpec ? (
                        <SeedSpecControl
                          id={rowId}
                          state={state}
                          specs={seedSpecs}
                          textSeed={textSeed}
                          disabled={disabled}
                          onChange={onChange}
                          onOpenSeeds={onOpenSeeds}
                        />
                      ) : definition.kind.type === "bool" ? (
                        <BoolControl
                          id={rowId}
                          state={state}
                          disabled={disabled}
                          onChange={onChange}
                        />
                      ) : definition.kind.type === "number" ||
                        definition.kind.type === "integer" ? (
                        <NumberControl
                          id={rowId}
                          definition={definition}
                          state={state}
                          disabled={disabled}
                          onChange={onChange}
                        />
                      ) : (
                        <ChoiceControl
                          id={rowId}
                          definition={definition}
                          labelPrefix={metadata.label_key.replace(/\.label$/, "")}
                          state={state}
                          disabled={disabled}
                          onChange={onChange}
                        />
                      )}
                    </Row>
                  );
                })}
              </div>
            </section>
          ))}
        </div>

        {staged.length > 0 && (
          <div
            className="flex flex-wrap items-center justify-between gap-2 border-t border-sky-300/20 bg-sky-950/40 px-4 py-3"
            role="status"
          >
            <span className="text-xs text-sky-100">
              {staged.some((change) => change.apply_mode === "restart")
                ? "Applying restarts the renderer."
                : "Applying rebuilds the meadow."}
            </span>
            <div className="flex gap-2">
              <button
                type="button"
                onClick={() => settings.cancelStaged()}
                className="rounded-lg border border-white/15 px-3 py-1.5 text-sm transition hover:bg-white/10"
              >
                Cancel
              </button>
              <button
                type="button"
                onClick={() => settings.applyStaged()}
                className="rounded-lg bg-white px-3 py-1.5 text-sm font-semibold text-slate-950 transition hover:bg-slate-200"
              >
                {staged.some((change) => change.apply_mode === "restart")
                  ? "Apply & restart renderer"
                  : "Apply"}
              </button>
            </div>
          </div>
        )}

        <footer className="flex flex-wrap items-center justify-between gap-2 border-t border-white/10 px-4 py-3">
          <span className="text-xs text-slate-400" data-persistence={persistence}>
            {persistence === "local"
              ? "Graphics and world choices are saved on this device. Developer settings last this session."
              : persistence === "benchmark"
                ? "Benchmark mode: nothing is loaded or saved."
                : "Not saved: browser storage is unavailable."}
          </span>
          <button
            type="button"
            onClick={() => settings.resetAll()}
            className="rounded-lg border border-white/15 px-3 py-1.5 text-sm transition hover:bg-white/10 focus-visible:ring-2 focus-visible:ring-sky-300 focus-visible:outline-none"
          >
            Reset all
          </button>
        </footer>
      </div>
    </div>
  );
}
