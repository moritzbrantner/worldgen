import { useEffect, useState } from "react";
import { nextStep, type LoadSample, type LoadStep } from "./readiness";

/** How often the page asks how far the world is (ms). */
const SAMPLE_MS = 200;
/** A step that takes longer than this (ms) makes the page offer a reload. */
const SLOW_MS = 60_000;

export type Load = { step: LoadStep; slow: boolean };

const START: Load = { step: "world", slow: false };

/** How far the world `worldKey` has loaded; a new key starts from the first step. */
export function useLoadStep(worldKey: string, sample: () => LoadSample, active: boolean): Load {
  const [load, setLoad] = useState<Load & { key: string }>({ ...START, key: worldKey });
  const current = load.key === worldKey ? load : START;
  const { step } = current;

  useEffect(() => {
    if (!active || step === "ready") return;
    const since = performance.now();
    const timer = window.setInterval(() => {
      const next = nextStep(step, sample());
      const slow = next === step && performance.now() - since > SLOW_MS;
      setLoad((before) =>
        before.key === worldKey && before.step === next && before.slow === slow
          ? before
          : { key: worldKey, step: next, slow },
      );
    }, SAMPLE_MS);
    return () => window.clearInterval(timer);
  }, [worldKey, sample, active, step]);

  return current;
}
