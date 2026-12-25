import { useCallback, useEffect, useRef, useState } from "react";
import { drawMap, fitCanvas, toWorld, type MapView } from "./mapDraw";
import { mapKeyAction } from "./mapKeys";
import { mapPose } from "./pose";
import type { WorldMap } from "./worldMap";

/** The maps redraw and the explored chunks update this often (ms): 5 Hz, never in the 3D frame. */
const UPDATE_MS = 200;
/** The minimap's scale: 2 m a CSS pixel, a tile pixel each. */
const MINIMAP_METRES_PER_PIXEL = 2;
const ZOOM_MIN = 0.25;
const ZOOM_MAX = 16;

/** Runs `update` every `UPDATE_MS` while mounted, with the seconds since the last run. */
function useLowRate(update: (seconds: number) => void, active = true) {
  const latest = useRef(update);
  latest.current = update;
  useEffect(() => {
    if (!active) return;
    let last = performance.now();
    latest.current(0);
    const timer = window.setInterval(() => {
      const now = performance.now();
      latest.current((now - last) / 1000);
      last = now;
    }, UPDATE_MS);
    return () => window.clearInterval(timer);
  }, [active]);
}

/** The north-up minimap in the corner (#195): explored tiles around the player, a scale. */
function Minimap({ map, onOpen }: { map: WorldMap; onOpen: () => void }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  useLowRate((seconds) => {
    map.tick(mapPose, seconds);
    const element = canvas.current;
    const fitted = element && fitCanvas(element);
    if (!fitted) return;
    const view: MapView = {
      centerX: mapPose.x,
      centerZ: mapPose.z,
      metresPerPixel: MINIMAP_METRES_PER_PIXEL,
      width: fitted.width,
      height: fitted.height,
    };
    drawMap(fitted.context, map, view, mapPose, fitted.ratio, { scaleMaxPixels: 70, north: true });
  });
  return (
    <button
      type="button"
      onClick={onOpen}
      aria-label="Open the map (M)"
      className="absolute bottom-5 right-4 z-10 overflow-hidden rounded-xl border border-white/20 bg-slate-950/80 shadow-lg transition hover:border-white/60 focus-visible:ring-2 focus-visible:ring-sky-300 focus-visible:outline-none"
    >
      <canvas ref={canvas} data-minimap className="block h-32 w-32 sm:h-44 sm:w-44" />
      <span className="absolute left-2 top-1.5 text-[11px] font-medium text-white [text-shadow:0_1px_2px_#020617]">
        Map (M)
      </span>
    </button>
  );
}

/** The large map `M` opens (#195): pan and zoom over the explored area. */
function LargeMap({
  map,
  worldLabel,
  onClose,
}: {
  map: WorldMap;
  worldLabel: string;
  onClose: () => void;
}) {
  const canvas = useRef<HTMLCanvasElement>(null);
  // The view lives in a ref: dragging redraws the canvas, not React.
  const view = useRef<{ centerX: number; centerZ: number; metresPerPixel: number } | null>(null);
  const drawn = useRef({ version: -1, x: NaN, z: NaN, hx: NaN, hz: NaN, dirty: true });
  const [explored, setExplored] = useState(map.explored.size);
  const frame = useRef(0);

  const draw = useCallback(() => {
    const element = canvas.current;
    const fitted = element && fitCanvas(element);
    if (!fitted) return;
    if (!view.current) {
      // Opens on the player, zoomed to fit the explored area (within the zoom limits).
      const bounds = map.explored.bounds();
      const size = map.chunkSize;
      const span = bounds
        ? Math.max(
            ((bounds.maxX - bounds.minX + 1) * size) / fitted.width,
            ((bounds.maxZ - bounds.minZ + 1) * size) / fitted.height,
          ) * 1.1
        : 2;
      view.current = {
        centerX: mapPose.x,
        centerZ: mapPose.z,
        metresPerPixel: Math.min(ZOOM_MAX, Math.max(ZOOM_MIN, Math.max(span, 1))),
      };
    }
    drawMap(
      fitted.context,
      map,
      { ...view.current, width: fitted.width, height: fitted.height },
      mapPose,
      fitted.ratio,
      { scaleMaxPixels: 140, north: true },
    );
    drawn.current = {
      version: map.version,
      x: mapPose.x,
      z: mapPose.z,
      hx: mapPose.headingX,
      hz: mapPose.headingZ,
      dirty: false,
    };
  }, [map]);

  const requestDraw = useCallback(() => {
    drawn.current.dirty = true;
    if (frame.current) return;
    frame.current = requestAnimationFrame(() => {
      frame.current = 0;
      draw();
    });
  }, [draw]);
  useEffect(() => () => cancelAnimationFrame(frame.current), []);

  useLowRate(() => {
    const last = drawn.current;
    if (
      last.dirty ||
      last.version !== map.version ||
      last.x !== mapPose.x ||
      last.z !== mapPose.z ||
      last.hx !== mapPose.headingX ||
      last.hz !== mapPose.headingZ
    ) {
      draw();
    }
    setExplored(map.explored.size);
  });
  useEffect(() => {
    const observer = new ResizeObserver(requestDraw);
    if (canvas.current) observer.observe(canvas.current);
    return () => observer.disconnect();
  }, [requestDraw]);

  const drag = useRef<{ id: number; x: number; y: number } | null>(null);
  const zoomAt = (factor: number, px?: number, py?: number) => {
    const current = view.current;
    const element = canvas.current;
    if (!current || !element) return;
    const width = element.clientWidth;
    const height = element.clientHeight;
    const [x, y] = [px ?? width / 2, py ?? height / 2];
    const full = { ...current, width, height };
    const [worldX, worldZ] = toWorld(full, x, y);
    const metresPerPixel = Math.min(ZOOM_MAX, Math.max(ZOOM_MIN, current.metresPerPixel * factor));
    // Keeps the point under the cursor where it is.
    view.current = {
      metresPerPixel,
      centerX: worldX - (x - width / 2) * metresPerPixel,
      centerZ: worldZ - (y - height / 2) * metresPerPixel,
    };
    requestDraw();
  };

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label="Map"
      data-world-map
      className="absolute inset-0 z-30 flex flex-col bg-slate-950/70 p-4 backdrop-blur-sm sm:p-8"
    >
      <div className="mb-3 flex flex-wrap items-center justify-between gap-3 text-sm text-slate-200">
        <div>
          <span className="font-semibold text-white">Map</span>
          <span className="ml-2 text-slate-400">
            {worldLabel} · {explored} chunks explored
          </span>
        </div>
        <div className="flex items-center gap-2">
          <span className="hidden text-xs text-slate-400 sm:inline">
            drag to pan · wheel to zoom · M or Esc to close
          </span>
          <button
            type="button"
            onClick={() => zoomAt(1 / 1.5)}
            className="h-10 w-10 rounded-lg border border-white/15 bg-white/10 transition hover:bg-white/15"
            aria-label="Zoom in"
          >
            +
          </button>
          <button
            type="button"
            onClick={() => zoomAt(1.5)}
            className="h-10 w-10 rounded-lg border border-white/15 bg-white/10 transition hover:bg-white/15"
            aria-label="Zoom out"
          >
            −
          </button>
          <button
            type="button"
            onClick={() => {
              if (view.current) {
                view.current = { ...view.current, centerX: mapPose.x, centerZ: mapPose.z };
                requestDraw();
              }
            }}
            className="h-10 rounded-lg border border-white/15 bg-white/10 px-3 transition hover:bg-white/15"
          >
            Centre
          </button>
          <button
            type="button"
            onClick={onClose}
            className="h-10 rounded-lg bg-white px-3 font-semibold text-slate-950 transition hover:bg-slate-200"
          >
            Close
          </button>
        </div>
      </div>
      <canvas
        ref={canvas}
        data-large-map
        className="min-h-0 w-full flex-1 cursor-grab touch-none rounded-xl border border-white/15 active:cursor-grabbing"
        onPointerDown={(event) => {
          event.currentTarget.setPointerCapture(event.pointerId);
          drag.current = { id: event.pointerId, x: event.clientX, y: event.clientY };
        }}
        onPointerMove={(event) => {
          const current = view.current;
          if (!drag.current || drag.current.id !== event.pointerId || !current) return;
          const dx = event.clientX - drag.current.x;
          const dy = event.clientY - drag.current.y;
          drag.current = { id: event.pointerId, x: event.clientX, y: event.clientY };
          view.current = {
            ...current,
            centerX: current.centerX - dx * current.metresPerPixel,
            centerZ: current.centerZ - dy * current.metresPerPixel,
          };
          requestDraw();
        }}
        onPointerUp={() => (drag.current = null)}
        onPointerCancel={() => (drag.current = null)}
        onWheel={(event) => {
          const rect = event.currentTarget.getBoundingClientRect();
          zoomAt(
            Math.exp(event.deltaY * 0.0015),
            event.clientX - rect.left,
            event.clientY - rect.top,
          );
        }}
      />
    </div>
  );
}

/**
 * The minimap and the `M` map (#195). 2D canvases over the world, drawn at a low rate from the
 * page's explored chunks and the Rust map tiles; independent of the render lane.
 */
export function MapOverlay({ map, worldLabel }: { map: WorldMap; worldLabel: string }) {
  const [open, setOpen] = useState(false);
  /** Whether the pointer was locked when the map opened: closing with `M` locks it again. */
  const relock = useRef(false);

  const close = useCallback((lockAgain: boolean) => {
    setOpen(false);
    if (lockAgain && relock.current) {
      document.querySelector<HTMLCanvasElement>("[data-world-canvas] canvas")?.requestPointerLock();
    }
    relock.current = false;
  }, []);

  const openMap = useCallback(() => {
    // Not null where there is no pointer lock at all: undefined there.
    relock.current = document.pointerLockElement != null;
    // The map pans with the mouse: free it.
    if (relock.current) document.exitPointerLock();
    setOpen(true);
  }, []);

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      const action = mapKeyAction(event, open);
      if (!action) return;
      event.preventDefault();
      if (action === "close" || open) {
        close(action === "toggle");
        return;
      }
      openMap();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [open, close, openMap]);

  return (
    <>
      <Minimap map={map} onOpen={openMap} />
      {open && <LargeMap map={map} worldLabel={worldLabel} onClose={() => close(false)} />}
    </>
  );
}
