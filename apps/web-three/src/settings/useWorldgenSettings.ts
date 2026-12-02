import { useEffect, useState, useSyncExternalStore } from "react";
import {
  browserStorage,
  fallbackEffective,
  WorldgenSettings,
  type EffectiveSettings,
  type SettingsSnapshot,
} from "./worldgenSettings";

const NO_SNAPSHOT = () => undefined;
const NO_SUBSCRIPTION = () => () => {};

export type WorldgenSettingsState = {
  settings?: WorldgenSettings;
  snapshot?: SettingsSnapshot;
  /** Validated values once loaded; URL switches over defaults before (or if loading fails). */
  effective: EffectiveSettings;
  ready: boolean;
  error?: string;
};

/** Loads one settings session for the page and subscribes React to its snapshots. */
export function useWorldgenSettings(): WorldgenSettingsState {
  const [settings, setSettings] = useState<WorldgenSettings>();
  const [error, setError] = useState<string>();

  useEffect(() => {
    let cancelled = false;
    let created: WorldgenSettings | undefined;
    void WorldgenSettings.create({ search: window.location.search, storage: browserStorage() })
      .then((next) => {
        if (cancelled) {
          next.dispose();
          return;
        }
        created = next;
        setSettings(next);
      })
      .catch((reason: unknown) => {
        if (!cancelled) setError(reason instanceof Error ? reason.message : String(reason));
      });
    return () => {
      cancelled = true;
      created?.dispose();
    };
  }, []);

  const snapshot = useSyncExternalStore(
    settings?.subscribe ?? NO_SUBSCRIPTION,
    settings?.getSnapshot ?? NO_SNAPSHOT,
  );

  return {
    settings,
    snapshot,
    effective: snapshot?.effective ?? fallbackEffective(window.location.search),
    ready: snapshot !== undefined || error !== undefined,
    error,
  };
}
