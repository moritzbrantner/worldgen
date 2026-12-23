/**
 * How far the world behind the main menu has loaded, and when play begins. Plain values, so the
 * menu's component only samples the page and draws.
 */

/** What the page knows about the world at one moment. */
export type LoadSample = {
  /** The renderer has started. */
  lane: boolean;
  /** Terrain is in view and the player stands on its collision. */
  land: boolean;
  /** Every kit the world draws has been read. */
  kits: boolean;
  /** Draws of the last frame. */
  draws: number;
  /** Draws it left out because their shaders were still compiling. */
  leftOut: number;
};

export type LoadStep = "world" | "shaders" | "scenery" | "ready";

/** The steps' order. A step reached is never taken back: chunks and shaders keep arriving. */
const STEPS: readonly LoadStep[] = ["world", "shaders", "scenery", "ready"];

/** What each step says while it runs. */
export const STEP_TEXT: Record<LoadStep, string> = {
  world: "Generating the land",
  shaders: "Preparing light and ground",
  scenery: "Planting trees and placing rocks",
  ready: "The world is ready",
};

/**
 * The share of a frame that may be missing from a finished picture: the last few draws are such
 * as reflections in water, and their shaders come seconds after all the rest.
 */
const MISSING = 0.05;
const MOSTLY = 0.8;

function stepOf({ lane, land, kits, draws, leftOut }: LoadSample): LoadStep {
  if (!lane || !land) return "world";
  const missing = leftOut / Math.max(1, draws + leftOut);
  // The ground is among the first things drawn: with most of the picture missing, so is it.
  if (missing > MOSTLY) return "shaders";
  if (missing > MISSING) return kits ? "scenery" : "shaders";
  return kits ? "ready" : "scenery";
}

/** The step after `sample`, given the one before it. */
export function nextStep(step: LoadStep, sample: LoadSample): LoadStep {
  const now = stepOf(sample);
  return STEPS.indexOf(now) > STEPS.indexOf(step) ? now : step;
}

/** The share of the steps done, 0 to 1. */
export function progress(step: LoadStep): number {
  return STEPS.indexOf(step) / (STEPS.length - 1);
}

/** The world can stand behind the menu: its land is drawn. */
export function showsWorld(step: LoadStep): boolean {
  return step === "scenery" || step === "ready";
}

/**
 * Whether a page opened with `search` starts at the menu. A page opened with any switch is a
 * capture, a test or a benchmark and goes straight in; `?menu=on` and `?menu=off` decide.
 */
export function startsAtMenu(search: string): boolean {
  const query = new URLSearchParams(search);
  const asked = query.get("menu");
  if (asked === "on") return true;
  if (asked === "off") return false;
  return query.size === 0;
}
