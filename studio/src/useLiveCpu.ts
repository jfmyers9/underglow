import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";

type Observation = {
  generation: string;
  sequence: string;
  health: "warming" | "ready" | "stale" | "unavailable";
  age_ms: number | null;
  value_bp: number | null;
};

const MAX_AGE_MS = 3000;

// One outstanding request per visible live preview. Hold the last observation
// for at most its remaining lifetime, even if the next request hangs.
export function useLiveCpu(generation: string | null) {
  const [sample, setSample] = useState<Observation | null>(null);
  useEffect(() => {
    setSample(null);
    if (!generation) return;
    let disposed = false;
    let pending = false;
    let timer: number;
    let lastSequence = -1n;
    let latest: Observation | null = null;
    let received = 0;
    let wall = 0;
    let visibilityEpoch = 0;

    function updateAge() {
      if (!latest || latest.health !== "ready" || latest.age_ms === null) return;
      const elapsed = performance.now() - received;
      const wallElapsed = Date.now() - wall;
      const age = Math.round(latest.age_ms + Math.max(elapsed, wallElapsed));
      if (age >= MAX_AGE_MS || Math.abs(elapsed - wallElapsed) >= 1000) {
        latest = { ...latest, health: "stale", age_ms: age, value_bp: null };
        setSample(latest);
      } else {
        setSample({ ...latest, age_ms: age });
      }
    }

    async function poll() {
      if (disposed || document.hidden || pending) return;
      const epoch = visibilityEpoch;
      const started = performance.now();
      pending = true;
      try {
        const observation = await invoke<Observation>("cpu_sample");
        if (disposed || epoch !== visibilityEpoch) return;
        if (observation.generation !== generation) {
          latest = null;
          setSample(null);
          return;
        }
        const sequence = BigInt(observation.sequence);
        if (sequence < lastSequence) return;
        lastSequence = sequence;
        latest = observation;
        received = performance.now();
        wall = Date.now();
        setSample(observation);
      } catch {
        if (!disposed && epoch === visibilityEpoch && generation) {
          latest = null;
          setSample({ generation, sequence: "0", health: "unavailable", age_ms: null, value_bp: null });
        }
      } finally {
        pending = false;
        if (!disposed && !document.hidden) {
          timer = window.setTimeout(poll, Math.max(0, 500 - (performance.now() - started)));
        }
      }
    }
    function onVisibilityChange() {
      visibilityEpoch++;
      window.clearTimeout(timer);
      latest = null;
      setSample(null);
      if (!document.hidden) void poll();
    }
    const clock = window.setInterval(updateAge, 250);
    document.addEventListener("visibilitychange", onVisibilityChange);
    void poll();
    return () => {
      disposed = true;
      window.clearInterval(clock);
      window.clearTimeout(timer);
      document.removeEventListener("visibilitychange", onVisibilityChange);
    };
  }, [generation]);
  return sample?.generation === generation ? sample : null;
}
