/**
 * asset-tooling's surface-detail set (#127, asset-tooling #1007): tiling detail normal maps per
 * material class (KTX2 UASTC, transcoded to RGBA8 data with their mip chains) and the descriptor's
 * tile size, strength and fade. The ground, rocks and trunks take them in both lanes, as the native
 * viewer does (`apps/wgpu-viewer/src/surface_detail.rs`). Fetch it with
 * `apps/web-three/scripts/fetch-surface-detail.sh`; without it nothing else changes.
 */

import { fetchOk, transcode } from "./outpostKit";

/** The maps the layers use: the ground, the rocks, the trunks and the broadleaves' bark (#155). */
export const SURFACE_DETAIL_MAPS = [
  "ground-soil-litter",
  "stone-rough",
  "bark-conifer",
  "bark-broadleaf",
] as const;
export type SurfaceDetailName = (typeof SURFACE_DETAIL_MAPS)[number];

export type DetailMap = {
  width: number;
  height: number;
  /** RGBA8 data, level 0 first. */
  levels: Uint8Array[];
  /** Metres one repeat covers. */
  tileMetres: number;
  /** The descriptor's recommended strength for the map's classes. */
  strength: number;
};

export type SurfaceDetail = {
  /** Metres from the camera where the detail starts to fade and is gone. */
  fade: [number, number];
  maps: Record<SurfaceDetailName, DetailMap>;
};

type Descriptor = {
  fade?: { start?: number; end?: number };
  maps: { key: string; map: string; tileMetres: number; strength: number }[];
};

export function surfaceDetailUrl(): URL {
  return new URL(`${import.meta.env.BASE_URL}kits/surface-detail/`, window.location.href);
}

export async function loadSurfaceDetail(base: URL): Promise<SurfaceDetail> {
  const descriptor = (await (await fetchOk(new URL("descriptor.json", base))).json()) as Descriptor;
  const entries = await Promise.all(
    SURFACE_DETAIL_MAPS.map(async (name) => {
      const entry = descriptor.maps.find((map) => map.map === name);
      if (!entry) throw new Error(`no ${name} map`);
      const scene = new URL(`scenes/${entry.key}/default.gltf`, base);
      const gltf = (await (await fetchOk(scene)).json()) as { images?: { uri?: string }[] };
      const uri = gltf.images?.[0]?.uri;
      if (!uri) throw new Error(`${entry.key}: no image`);
      const bytes = await (await fetchOk(new URL(uri, scene))).arrayBuffer();
      const texture = await transcode(bytes);
      const map: DetailMap = { ...texture, tileMetres: entry.tileMetres, strength: entry.strength };
      return [name, map] as const;
    }),
  );
  return {
    fade: [descriptor.fade?.start ?? 8, descriptor.fade?.end ?? 24],
    maps: Object.fromEntries(entries) as Record<SurfaceDetailName, DetailMap>,
  };
}
