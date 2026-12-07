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
 * - `auto`: WebGPU first, WebGL 2 when WebGPU cannot start (`selectBackend`'s order), with the
 *   reason kept for the diagnostics.
 */
export type RendererPreference = "auto" | "webgpu" | "webgl2";

export const RENDERER_PREFERENCES: readonly RendererPreference[] = ["auto", "webgpu", "webgl2"];

/** The backends a preference tries, in order. */
export function backendOrder(preference: RendererPreference): readonly Backend[] {
  switch (preference) {
    case "auto":
      return ["webgpu", "webgl2"];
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
  return selectBackend(init, { ...probes, backends: backendOrder(preference) });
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

/** What the player reads when no backend started: what was tried, why, and what to do. */
export function backendFailureText(
  preference: RendererPreference,
  attempts: readonly Attempt[],
): string {
  const advice =
    preference === "webgpu"
      ? "Retry, or choose WebGL 2 or Automatic in the settings (?renderer=webgl2)."
      : "Turn on hardware acceleration in the browser settings, or restart the browser, then retry.";
  return `This browser could not start the world's graphics. ${attemptsText(attempts)}. ${advice}`;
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
