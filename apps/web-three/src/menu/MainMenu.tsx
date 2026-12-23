import { useEffect, useRef, useState } from "react";
import {
  localize,
  presentationOf,
  definitionOf,
  SETTING_IDS,
  choiceValue,
  type SettingId,
} from "../settings/definitions";
import type { SettingsSnapshot, WorldgenSettings } from "../settings/worldgenSettings";
import {
  nextStep,
  progress,
  showsWorld,
  STEP_TEXT,
  type LoadSample,
  type LoadStep,
} from "./readiness";

/** How often the menu asks how far the world is (ms). */
const SAMPLE_MS = 200;

/** The settings worth a choice before playing; the settings menu has the rest. */
const QUICK_SETTINGS: readonly SettingId[] = [SETTING_IDS.lightPreset, SETTING_IDS.grassQuality];

const button =
  "h-11 rounded-lg border border-white/15 bg-white/10 px-4 text-sm font-medium transition hover:bg-white/20 focus-visible:ring-2 focus-visible:ring-sky-300 focus-visible:outline-none";

/** One setting with a few choices, applied at once to the world behind the menu. */
function QuickChoice({
  id,
  settings,
  snapshot,
}: {
  id: SettingId;
  settings: WorldgenSettings;
  snapshot: SettingsSnapshot;
}) {
  const definition = definitionOf(id);
  const metadata = presentationOf(id);
  const state = snapshot.states.get(id);
  if (definition?.kind.type !== "choice" || !metadata || state?.value.type !== "choice")
    return null;
  const prefix = metadata.label_key.replace(/\.label$/, "");
  const fixed =
    state.provenance.type === "command_line_override" || state.availability.status !== "available";
  return (
    <label className="grid gap-1 text-xs text-slate-300">
      {localize(metadata.label_key)}
      <select
        value={state.value.value}
        disabled={fixed}
        onChange={(event) => settings.set(id, choiceValue(event.currentTarget.value))}
        data-quick-setting={id}
        className="h-10 w-full rounded-lg border border-white/15 bg-white/10 px-2 text-sm text-white outline-none focus:border-white/40 disabled:opacity-50"
      >
        {definition.kind.options.map((option) => (
          <option key={option} value={option} className="bg-slate-900">
            {localize(`${prefix}.choice.${option}`).split(":")[0]}
          </option>
        ))}
      </select>
    </label>
  );
}

type MainMenuProps = {
  /** How far the world is, asked a few times a second. */
  sample: () => LoadSample;
  /** The world shown behind the menu; a new one loads from the first step. */
  worldKey: string;
  worldLabel: string;
  /** A saved seed spec makes the world, so there is no text seed to type. */
  fromSpec: boolean;
  seed: string;
  onSeed: (seed: string) => void;
  onRandomSeed: () => void;
  /** Play was entered before: the menu was opened again from the world. */
  resumed: boolean;
  settings?: WorldgenSettings;
  snapshot?: SettingsSnapshot;
  onOpenSettings: () => void;
  onOpenSeeds: () => void;
  onPlay: () => void;
};

/**
 * The page's first screen: the world loads behind it while the player picks a seed and settings.
 * Play pressed too soon waits until nothing is missing from the picture; pressed again, it enters
 * at once.
 */
export function MainMenu({
  sample,
  worldKey,
  worldLabel,
  fromSpec,
  seed,
  onSeed,
  onRandomSeed,
  resumed,
  settings,
  snapshot,
  onOpenSettings,
  onOpenSeeds,
  onPlay,
}: MainMenuProps) {
  const [load, setLoad] = useState<{ key: string; step: LoadStep }>({
    key: worldKey,
    step: "world",
  });
  const [waiting, setWaiting] = useState(false);
  const [draft, setDraft] = useState(seed);
  const play = useRef<HTMLButtonElement>(null);
  const step = load.key === worldKey ? load.step : "world";

  useEffect(() => setDraft(seed), [seed]);
  useEffect(() => play.current?.focus(), []);
  useEffect(() => {
    const timer = window.setInterval(() => {
      setLoad((current) => {
        const before = current.key === worldKey ? current.step : "world";
        const after = nextStep(before, sample());
        return current.key === worldKey && after === before
          ? current
          : { key: worldKey, step: after };
      });
    }, SAMPLE_MS);
    return () => window.clearInterval(timer);
  }, [worldKey, sample]);
  useEffect(() => {
    if (waiting && step === "ready") onPlay();
  }, [waiting, step, onPlay]);

  /** Starts the typed seed's world; true if it differs from the one behind the menu. */
  const commitSeed = () => {
    const typed = draft.trim();
    if (!typed || typed === seed) {
      setDraft(seed);
      return false;
    }
    onSeed(typed);
    return true;
  };
  const start = () => {
    const changed = !fromSpec && commitSeed();
    if (!changed && (step === "ready" || waiting || resumed)) onPlay();
    else setWaiting(true);
  };

  return (
    <div
      data-main-menu
      data-load-step={step}
      className="absolute inset-0 z-20 overflow-y-auto text-white"
    >
      {/* The land's place until it is drawn, then a shade for the text over it. */}
      <div
        aria-hidden
        className={`fixed inset-0 bg-[radial-gradient(circle_at_70%_40%,_#1e3a5f_0%,_#0b1220_65%)] transition-opacity duration-1000 ${
          showsWorld(step) ? "opacity-0" : "opacity-100"
        }`}
      />
      <div
        aria-hidden
        className="fixed inset-0 bg-gradient-to-r from-slate-950/90 via-slate-950/50 to-transparent"
      />

      <form
        className="relative flex min-h-full w-full max-w-md flex-col justify-center gap-6 px-6 py-10 sm:pl-12"
        onSubmit={(event) => {
          event.preventDefault();
          start();
        }}
      >
        <header>
          <h1 className="text-5xl font-semibold tracking-tight">worldgen</h1>
          <p className="mt-2 text-sm text-slate-300">
            {fromSpec
              ? `A world from the seed spec “${worldLabel}”.`
              : "Every seed is a world of its own. Pick one and walk in."}
          </p>
        </header>

        {!fromSpec && (
          <div>
            <label htmlFor="menu-seed" className="text-xs text-slate-300">
              World seed
            </label>
            <div className="mt-1 flex gap-2">
              <input
                id="menu-seed"
                value={draft}
                onChange={(event) => setDraft(event.currentTarget.value)}
                onBlur={commitSeed}
                autoComplete="off"
                spellCheck={false}
                className="h-11 min-w-0 flex-1 rounded-lg border border-white/15 bg-white/10 px-3 text-sm outline-none focus:border-white/40"
              />
              <button type="button" onClick={onRandomSeed} className={button}>
                Random
              </button>
            </div>
          </div>
        )}

        <div>
          <button
            ref={play}
            type="submit"
            data-play
            className="h-14 w-full rounded-xl bg-white text-lg font-semibold text-slate-950 transition hover:bg-slate-200 focus-visible:ring-4 focus-visible:ring-sky-300 focus-visible:outline-none"
          >
            {waiting ? "Enter now" : resumed ? "Continue" : "Play"}
          </button>
          <div
            role="progressbar"
            aria-label="Loading the world"
            aria-valuemin={0}
            aria-valuemax={100}
            aria-valuenow={Math.round(progress(step) * 100)}
            className="mt-3 h-1 overflow-hidden rounded-full bg-white/15"
          >
            <div
              className="h-full origin-left rounded-full bg-sky-300 transition-transform duration-700"
              style={{ transform: `scaleX(${Math.max(0.04, progress(step))})` }}
            />
          </div>
          <p aria-live="polite" className="mt-2 text-xs text-slate-300">
            {STEP_TEXT[step]}
            {step === "ready" ? "" : waiting ? "… you enter as soon as it is ready." : "…"}
          </p>
        </div>

        {settings && snapshot && (
          <div className="grid gap-3 sm:grid-cols-2">
            {QUICK_SETTINGS.map((id) => (
              <QuickChoice key={id} id={id} settings={settings} snapshot={snapshot} />
            ))}
          </div>
        )}

        <div className="flex gap-2">
          <button type="button" onClick={onOpenSettings} aria-haspopup="dialog" className={button}>
            All settings
          </button>
          <button type="button" onClick={onOpenSeeds} aria-haspopup="dialog" className={button}>
            Seed workbench
          </button>
        </div>

        <p className="text-xs text-slate-400">
          WASD to walk · mouse to look · Shift to sprint · Space to jump · M for the map · Esc frees
          the mouse
        </p>
      </form>
    </div>
  );
}
