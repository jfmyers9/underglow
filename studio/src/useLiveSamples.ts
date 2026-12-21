import { invoke } from "@tauri-apps/api/core";
import { useEffect, useRef, useState } from "react";
import { advance, type Batch, type LiveMetric, type Samples } from "./liveSamples";

export function useLiveSamples(generation: string | null, batch: boolean, requested: LiveMetric[]) {
  // Depend only on membership so sample updates never restart the poll.
  const demand = requested.join(",");
  const [last, setLast] = useState<Batch | null>(null);
  // Keep these across demand changes so a quick tab switch cannot start a
  // second concurrent request or exceed the two requests per second budget.
  const pending = useRef(false);
  const next = useRef(0);
  const cache = useRef<{ generation: string; samples: Samples; received: number; wall: number } | null>(null);
  useEffect(() => {
    const metrics = demand ? demand.split(",") as LiveMetric[] : [];
    if (!generation || !metrics.length) {
      cache.current = null;
      setLast(null);
      return;
    }
    const engine = generation;
    let disposed = false;
    let epoch = 0;
    let timer: number;
    // Keep a continuing metric live when another is added or simulated.
    const prior = cache.current?.generation === engine ? cache.current : null;
    let latest: Samples = {};
    for (const metric of metrics) latest[metric] = prior?.samples[metric];
    let received = prior?.received ?? performance.now();
    let wall = prior?.wall ?? Date.now();

    function update(incoming?: Samples) {
      const now = performance.now();
      const wallNow = Date.now();
      const samples: Samples = {};
      for (const metric of metrics) {
        samples[metric] = advance(metric, latest[metric], now - received, wallNow - wall, incoming?.[metric]);
      }
      latest = samples;
      received = now;
      wall = wallNow;
      cache.current = { generation: engine, samples, received, wall };
      setLast({ generation: engine, samples });
    }
    function clear() {
      latest = {};
      cache.current = null;
      setLast(null);
    }
    async function poll() {
      if (disposed || document.hidden) return;
      const delay = next.current - performance.now();
      if (pending.current || delay > 0) {
        timer = window.setTimeout(poll, Math.max(50, delay));
        return;
      }
      const started = performance.now();
      const wallStart = Date.now();
      const request = epoch;
      pending.current = true;
      next.current = started + 500;
      try {
        const result = await invoke<Batch>("live_samples", { metrics, legacy: !batch });
        if (disposed || request !== epoch) return;
        if (result.generation !== engine || Math.abs(Date.now() - wallStart - (performance.now() - started)) >= 1000) {
          clear();
          return;
        }
        update(result.samples);
      } catch {
        if (!disposed && request === epoch) {
          clear();
          const samples: Samples = {};
          for (const metric of metrics) {
            samples[metric] = { sequence: "0", health: "disconnected", age_ms: null, value_bp: null };
          }
          setLast({ generation: engine, samples });
        }
      } finally {
        pending.current = false;
        if (!disposed && !document.hidden && request === epoch) {
          timer = window.setTimeout(poll, Math.max(0, next.current - performance.now()));
        }
      }
    }
    function onVisibilityChange() {
      epoch++;
      window.clearTimeout(timer);
      clear();
      if (!document.hidden) void poll();
    }
    if (document.hidden) clear();
    else update();
    const clock = window.setInterval(() => {
      if (!document.hidden && metrics.some(m => latest[m]?.health === "ready")) update();
    }, 250);
    document.addEventListener("visibilitychange", onVisibilityChange);
    void poll();
    return () => {
      disposed = true;
      window.clearInterval(clock);
      window.clearTimeout(timer);
      document.removeEventListener("visibilitychange", onVisibilityChange);
    };
  }, [generation, batch, demand]);
  return last?.generation === generation ? last.samples : {};
}
