import {
  NoGraphicsBackendError,
  selectBackend,
  type Attempt,
  type Backend,
} from "@moritzbrantner/three-lighting/backend";

export type { Attempt, Backend };
export { NoGraphicsBackendError };

/**
 * Which lane draws the world (#123). render-engine draws both:
 *
 * - `webgpu`: render-engine on WebGPU (`apps/web-render` through render-engine-web), or nothing;
 *   a browser that cannot start it gets an error, not a silent fallback.
 * - `webgl2`: three-lighting, render-engine's WebGL 2 port, on three's `WebGLRenderer`.
 * - `auto`: try both backends in platform order, with the
 *   reason kept for the diagnostics.
 */
export type RendererPreference = "auto" | "webgpu" | "webgl2";

export const RENDERER_PREFERENCES: readonly RendererPreference[] = ["auto", "webgpu", "webgl2"];

/** The backends a preference tries, in order. */
export function backendOrder(preference: RendererPreference, userAgent = ""): readonly Backend[] {
  switch (preference) {
    case "auto":
      // Windows Firefox can start WebGPU yet draw foliage in place of the walker.
      // An adapter probe cannot detect that. Keep explicit choices for retesting.
      return /\bWindows NT\b/.test(userAgent) && /\bFirefox\//.test(userAgent)
        ? ["webgl2", "webgpu"]
        : ["webgpu", "webgl2"];
    case "webgpu":
      return ["webgpu"];
    case "webgl2":
      return ["webgl2"];
  }
}

/** What started, and every backend tried before it with the reason it did not start. */
export type StartedBackend<G, W> =
  | { backend: "webgpu"; value: G; attempts: readonly Attempt[] }
  | { backend: "webgl2"; value: W; attempts: readonly Attempt[] };

/**
 * Starts the first backend of `preference` that the browser has and that initialises, through
 * render-engine's `selectBackend`: a probe that fails or an initialiser that throws falls through
 * to the next. Rejects with its `NoGraphicsBackendError`, naming each backend's reason, when none
 * starts.
 */
export function startBackend<G, W>(
  preference: RendererPreference,
  init: { webgpu: () => Promise<G>; webgl2: () => Promise<W> },
  probes: Omit<NonNullable<Parameters<typeof selectBackend>[1]>, "backends"> = {},
): Promise<StartedBackend<G, W>> {
  const browser = probes.navigator ?? globalThis.navigator;
  const userAgent = browser && "userAgent" in browser ? browser.userAgent : "";
  return selectBackend(init, { ...probes, backends: backendOrder(preference, userAgent) });
}

export const BACKEND_LABELS: Readonly<Record<Backend, string>> = {
  webgpu: "WebGPU",
  webgl2: "WebGL 2",
};

/** One line for the diagnostics: each backend that did not start and why. */
export function attemptsText(attempts: readonly Attempt[]): string {
  return attempts
    .map((attempt) => `${BACKEND_LABELS[attempt.backend]}: ${attempt.reason}`)
    .join("; ");
}

/** What the visitor reads when the world cannot be drawn. */
export type BackendFailure = {
  title: string;
  text: string;
  steps: readonly string[];
  details: readonly string[];
};

/**
 * Says why nothing draws and what to try. `drew`: the world was drawn before, so the browser can
 * draw it and lost its graphics.
 */
export function backendFailure(
  preference: RendererPreference,
  attempts: readonly Attempt[],
  reason: string,
  drew: boolean,
): BackendFailure {
  const details = attempts.length > 0 ? [attemptsText(attempts)] : [reason];
  if (drew) {
    return {
      title: "The world stopped drawing",
      text: "The browser lost its graphics. This can follow a graphics driver reset, or too little graphics memory.",
      steps: ["Close other tabs and programs that use the graphics card, then reload."],
      details,
    };
  }
  if (preference !== "auto") {
    return {
      title: `${BACKEND_LABELS[preference]} did not start`,
      text: `The settings or the address ask for ${BACKEND_LABELS[preference]} alone, and this browser cannot start it.`,
      steps: ["Use the automatic renderer: it takes whichever of WebGPU and WebGL 2 works here."],
      details,
    };
  }
  return {
    title: "This browser cannot draw the world",
    text: "The world needs WebGPU or WebGL 2, and neither started here.",
    steps: [
      "Turn on hardware acceleration (also called graphics acceleration) in the browser's settings, then restart the browser.",
      "Or open the page in a current version of Chrome, Edge, Firefox or Safari.",
      "If it still fails, update the graphics driver or try another device.",
    ],
    details,
  };
}

/**
 * Whether a failed `auto` start should be retried on WebGL 2 alone with a fresh canvas: WebGPU got
 * as far as claiming the canvas (its surface failed), which leaves that canvas unusable for WebGL 2.
 */
export function retryOnFreshCanvas(
  preference: RendererPreference,
  attempts: readonly Attempt[],
): boolean {
  return (
    preference === "auto" &&
    attempts.some(
      (attempt) => attempt.backend === "webgpu" && /canvas surface/i.test(attempt.reason),
    )
  );
}
