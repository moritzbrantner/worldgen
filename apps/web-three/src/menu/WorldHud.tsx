import { useEffect, useState, type ReactNode } from "react";
import { usePointerLocked } from "../player/input";
import { Keys } from "./Keys";
import { showsWorld, STEP_TEXT } from "./readiness";
import type { Load } from "./useLoadStep";

/** How long the keys stay on screen once the world has the mouse (ms). */
const KEYS_MS = 12_000;

const button =
  "h-10 rounded-lg border border-white/15 bg-white/10 px-3 text-sm font-medium transition hover:bg-white/20 focus-visible:ring-2 focus-visible:ring-sky-300 focus-visible:outline-none";
const panel = "rounded-xl border border-white/15 bg-slate-950/80 shadow-lg backdrop-blur-md";

type WorldHudProps = {
  worldLabel: string;
  /** How far the world is; none for a scripted flight or benchmark. */
  load: Load | null;
  /** The device has the mouse the player needs. */
  canWalk: boolean;
  /** A dialog is open over the page. */
  inert: boolean;
  seedInput: string;
  onSeedInput: (seed: string) => void;
  onSeed: (seed: string) => void;
  onRandomSeed: () => void;
  onOpenSeeds: () => void;
  onOpenMenu: () => void;
  onOpenSettings: () => void;
};

/** The one line at the bottom: what to do now, clear of the minimap on narrow screens. */
function Hint({ children }: { children: ReactNode }) {
  return (
    <div className="pointer-events-none absolute bottom-5 left-4 right-40 z-10 flex sm:right-4 sm:justify-center">
      <div role="status" className={`px-4 py-2 text-xs text-slate-100 sm:max-w-md ${panel}`}>
        {children}
      </div>
    </div>
  );
}

/**
 * The page over the world. The buttons need the mouse, so they make room for the view while the
 * world has it, and come back with Esc.
 */
export function WorldHud({
  worldLabel,
  load,
  canWalk,
  inert,
  seedInput,
  onSeedInput,
  onSeed,
  onRandomSeed,
  onOpenSeeds,
  onOpenMenu,
  onOpenSettings,
}: WorldHudProps) {
  const locked = usePointerLocked();
  const [knowsKeys, setKnowsKeys] = useState(false);
  useEffect(() => {
    if (!locked || knowsKeys) return;
    const timer = window.setTimeout(() => setKnowsKeys(true), KEYS_MS);
    return () => window.clearTimeout(timer);
  }, [locked, knowsKeys]);

  const loading = load !== null && load.step !== "ready";

  return (
    <div inert={inert} className="contents">
      <section className="pointer-events-none absolute inset-x-0 top-0 z-10 flex p-4">
        {locked ? (
          <p className={`px-3 py-2 text-xs text-slate-200 ${panel}`}>
            <span className="font-medium text-white">{worldLabel}</span> · Esc frees the mouse
          </p>
        ) : (
          <div className={`pointer-events-auto p-3 ${panel}`}>
            <p className="mb-2 max-w-80 truncate text-xs text-slate-300">
              World <span className="font-medium text-white">{worldLabel}</span>
            </p>
            <div className="flex flex-wrap items-center gap-2">
              {canWalk && (
                <form
                  className="flex gap-2"
                  onSubmit={(event) => {
                    event.preventDefault();
                    const trimmed = seedInput.trim();
                    if (trimmed) onSeed(trimmed);
                  }}
                >
                  <label className="sr-only" htmlFor="seed">
                    World seed: any word or number
                  </label>
                  <input
                    id="seed"
                    value={seedInput}
                    onChange={(event) => onSeedInput(event.currentTarget.value)}
                    className="h-10 w-44 rounded-lg border border-white/15 bg-white/10 px-3 text-sm text-white outline-none transition focus:border-sky-300"
                    autoComplete="off"
                    spellCheck={false}
                  />
                  <button
                    type="submit"
                    className="h-10 rounded-lg bg-white px-3 text-sm font-semibold text-slate-950 transition hover:bg-slate-200 focus-visible:ring-4 focus-visible:ring-sky-300 focus-visible:outline-none"
                  >
                    Generate
                  </button>
                </form>
              )}
              <button
                type="button"
                onClick={onRandomSeed}
                title="Generate a world from a random seed"
                className={button}
              >
                Random
              </button>
              {canWalk && (
                <button
                  type="button"
                  onClick={onOpenSeeds}
                  aria-haspopup="dialog"
                  title="Give each region of the world its own seeds"
                  className={button}
                >
                  Seeds
                </button>
              )}
              <button type="button" onClick={onOpenMenu} className={button}>
                Menu
              </button>
              <button
                type="button"
                onClick={onOpenSettings}
                aria-haspopup="dialog"
                className={button}
              >
                Settings
              </button>
            </div>
          </div>
        )}
      </section>

      {loading && !showsWorld(load.step) ? (
        <div className="pointer-events-none absolute inset-0 z-10 grid place-items-center p-6">
          <div role="status" className={`px-4 py-3 text-center text-sm ${panel}`}>
            <p className="font-medium">{STEP_TEXT[load.step]}…</p>
            <p className="mt-1 text-xs text-slate-300">
              {load.slow ? "This takes longer than usual. Reload if nothing changes." : worldLabel}
            </p>
          </div>
        </div>
      ) : loading ? (
        <Hint>
          {STEP_TEXT[load.step]}…
          {load.slow && " This takes longer than usual. Reload if nothing changes."}
        </Hint>
      ) : !canWalk ? (
        <Hint>Walking needs a computer with a keyboard and a mouse.</Hint>
      ) : !locked ? (
        <Hint>Click the world to walk and look around.</Hint>
      ) : (
        !knowsKeys && (
          <Hint>
            <Keys className="sm:justify-center" />
          </Hint>
        )
      )}
    </div>
  );
}
