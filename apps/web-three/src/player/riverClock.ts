/** Worldgen's river route runs at this rate on both native and web. */
export const ROUTE_FPS = 60;

/** Match the native capture clock. Waiting for streaming, timing or the
 * screenshot must not advance wind, water or moving shadows at a still. */
export function stillSeconds(frame: number | null, routeFrames: number): number {
  return (frame ?? routeFrames) / ROUTE_FPS;
}
