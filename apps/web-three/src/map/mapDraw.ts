import type { MapPoseState } from "./pose";
import type { WorldMap } from "./worldMap";

/** What a map canvas shows: north up, `metresPerPixel` CSS pixels, centred on `(centerX, centerZ)`. */
export type MapView = {
  centerX: number;
  centerZ: number;
  metresPerPixel: number;
  /** CSS pixels. */
  width: number;
  height: number;
};

const UNEXPLORED = "#0b1220";
const LOADING = "#1e293b";
const SCALE_STEPS = [5, 10, 20, 25, 50, 100, 200, 250, 500, 1000, 2000, 5000, 10000];

/** The longest round length (m) whose bar stays within `maxPixels` at `metresPerPixel`. */
export function scaleBar(
  metresPerPixel: number,
  maxPixels: number,
): { metres: number; pixels: number } {
  let metres = SCALE_STEPS[0] as number;
  for (const step of SCALE_STEPS) {
    if (step / metresPerPixel <= maxPixels) metres = step;
  }
  return { metres, pixels: metres / metresPerPixel };
}

export function scaleLabel(metres: number): string {
  return metres >= 1000 ? `${metres / 1000} km` : `${metres} m`;
}

/** The CSS pixel of world `(x, z)` in `view`: +x right (east), +z down (south). */
export function toScreen(view: MapView, x: number, z: number): [number, number] {
  return [
    view.width / 2 + (x - view.centerX) / view.metresPerPixel,
    view.height / 2 + (z - view.centerZ) / view.metresPerPixel,
  ];
}

/** The world point under CSS pixel `(px, py)` of `view`. */
export function toWorld(view: MapView, px: number, py: number): [number, number] {
  return [
    view.centerX + (px - view.width / 2) * view.metresPerPixel,
    view.centerZ + (py - view.height / 2) * view.metresPerPixel,
  ];
}

/**
 * Draws the explored tiles of `map` in `view`, the player's marker and a scale bar. `context` is
 * scaled to CSS pixels already (device pixels are `ratio` times as many).
 */
export function drawMap(
  context: CanvasRenderingContext2D,
  map: WorldMap,
  view: MapView,
  pose: MapPoseState,
  ratio: number,
  options: { scaleMaxPixels: number; north?: boolean },
): void {
  context.save();
  context.fillStyle = UNEXPLORED;
  context.fillRect(0, 0, view.width, view.height);
  context.imageSmoothingEnabled = false;
  const size = map.chunkSize;
  const [west, north] = toWorld(view, 0, 0);
  const [east, south] = toWorld(view, view.width, view.height);
  const first = {
    x: Math.floor((west + size / 2) / size),
    z: Math.floor((north + size / 2) / size),
  };
  const last = {
    x: Math.floor((east + size / 2) / size),
    z: Math.floor((south + size / 2) / size),
  };
  // Device pixel edges, so neighbouring tiles share an edge without a hairline between them.
  const edge = (value: number) => Math.round(value * ratio) / ratio;
  for (let z = first.z; z <= last.z; z++) {
    for (let x = first.x; x <= last.x; x++) {
      if (!map.explored.has(x, z)) continue;
      const [left, top] = toScreen(view, x * size - size / 2, z * size - size / 2);
      const [right, bottom] = toScreen(view, x * size + size / 2, z * size + size / 2);
      const [l, t, r, b] = [edge(left), edge(top), edge(right), edge(bottom)];
      const tile = map.tile(x, z);
      if (tile) {
        context.drawImage(tile, l, t, r - l, b - t);
      } else {
        context.fillStyle = LOADING;
        context.fillRect(l, t, r - l, b - t);
      }
    }
  }
  if (pose.known) drawPlayer(context, view, pose);
  drawScale(context, view, options.scaleMaxPixels);
  if (options.north) drawNorth(context, view);
  context.restore();
}

function drawPlayer(context: CanvasRenderingContext2D, view: MapView, pose: MapPoseState): void {
  const [px, py] = toScreen(view, pose.x, pose.z);
  // Screen y grows southwards like world z: the heading maps as it is.
  const angle = Math.atan2(pose.headingZ, pose.headingX);
  context.save();
  context.translate(px, py);
  context.rotate(angle);
  // The view: a faint cone of the camera's horizontal field of view (about 110° at 16:9).
  const cone = context.createRadialGradient(0, 0, 0, 0, 0, 34);
  cone.addColorStop(0, "rgba(248, 250, 252, 0.45)");
  cone.addColorStop(1, "rgba(248, 250, 252, 0)");
  context.beginPath();
  context.moveTo(0, 0);
  context.arc(0, 0, 34, -0.96, 0.96);
  context.closePath();
  context.fillStyle = cone;
  context.fill();
  // The arrow, its tip ahead and a notch behind.
  context.beginPath();
  context.moveTo(10, 0);
  context.lineTo(-6, 6.5);
  context.lineTo(-2, 0);
  context.lineTo(-6, -6.5);
  context.closePath();
  context.fillStyle = "#f8fafc";
  context.strokeStyle = "#020617";
  context.lineWidth = 2;
  context.lineJoin = "round";
  context.stroke();
  context.fill();
  context.restore();
}

function drawScale(context: CanvasRenderingContext2D, view: MapView, maxPixels: number): void {
  const { metres, pixels } = scaleBar(view.metresPerPixel, maxPixels);
  const x = 10;
  const y = view.height - 12;
  context.strokeStyle = "#020617";
  context.lineWidth = 4;
  context.beginPath();
  context.moveTo(x, y - 4);
  context.lineTo(x, y);
  context.lineTo(x + pixels, y);
  context.lineTo(x + pixels, y - 4);
  context.stroke();
  context.strokeStyle = "#f8fafc";
  context.lineWidth = 2;
  context.stroke();
  context.font = "600 11px ui-sans-serif, system-ui, sans-serif";
  context.textBaseline = "bottom";
  context.lineWidth = 3;
  context.strokeStyle = "#020617";
  context.strokeText(scaleLabel(metres), x + 2, y - 5);
  context.fillStyle = "#f8fafc";
  context.fillText(scaleLabel(metres), x + 2, y - 5);
}

function drawNorth(context: CanvasRenderingContext2D, view: MapView): void {
  const x = view.width - 14;
  const y = 16;
  context.font = "700 11px ui-sans-serif, system-ui, sans-serif";
  context.textAlign = "center";
  context.textBaseline = "middle";
  context.lineWidth = 3;
  context.strokeStyle = "#020617";
  context.strokeText("N", x, y);
  context.fillStyle = "#f8fafc";
  context.fillText("N", x, y);
  context.beginPath();
  context.moveTo(x, y - 13);
  context.lineTo(x - 4, y - 7);
  context.lineTo(x + 4, y - 7);
  context.closePath();
  context.fill();
}

/** Sizes `canvas` to its CSS box at the device pixel ratio; returns the context and the ratio. */
export function fitCanvas(
  canvas: HTMLCanvasElement,
): { context: CanvasRenderingContext2D; width: number; height: number; ratio: number } | null {
  const context = canvas.getContext("2d");
  if (!context) return null;
  const ratio = Math.min(window.devicePixelRatio || 1, 2);
  const width = canvas.clientWidth;
  const height = canvas.clientHeight;
  const deviceWidth = Math.max(1, Math.round(width * ratio));
  const deviceHeight = Math.max(1, Math.round(height * ratio));
  if (canvas.width !== deviceWidth || canvas.height !== deviceHeight) {
    canvas.width = deviceWidth;
    canvas.height = deviceHeight;
  }
  context.setTransform(ratio, 0, 0, ratio, 0, 0);
  return { context, width, height, ratio };
}
