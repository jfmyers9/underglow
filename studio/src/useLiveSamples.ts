import { invoke } from "@tauri-apps/api/core";
import { useEffect, useRef, useState } from "react";
import { advanceField, sameField, type FieldReading, type FieldKey, advance, type Batch, type LiveMetric, type Samples } from "./liveSamples";

export function useLiveSamples(generation: string | null, batch: boolean, requested: LiveMetric[], requestedFields:FieldKey[], commandPreview:boolean) {
  // Depend only on membership so sample updates never restart the poll.
  const demand = requested.join(",");
  const fieldDemand=JSON.stringify(requestedFields.map(key=>({provider:"api",...key})));
  const [last, setLast] = useState<Batch | null>(null);
  // Keep these across demand changes so a quick tab switch cannot start a
  // second concurrent request or exceed the two requests per second budget.
  const pending = useRef(false);
  const next = useRef(0);
  const cache = useRef<{ generation: string; samples: Samples; fields:FieldReading[]; received: number; wall: number } | null>(null);
  useEffect(() => {
    const metrics = demand ? demand.split(",") as LiveMetric[] : [];
    const fields:FieldKey[]=JSON.parse(fieldDemand);
    if (!generation || (!metrics.length && !fields.length)) {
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

    let readings=prior?.fields??[];
    function update(incoming?: Batch) {
      const now = performance.now();
      const wallNow = Date.now();
      const samples: Samples = {};
      for (const metric of metrics) {
        samples[metric] = advance(metric, latest[metric], now - received, wallNow - wall, incoming?.samples[metric]);
      }
      readings=fields.flatMap(key=>advanceField(
        readings.find(f=>sameField(f.key,key)),now-received,wallNow-wall,
        incoming?.fields?.find(f=>sameField(f.key,key)))??[]);
      latest = samples;
      received = now;
      wall = wallNow;
      cache.current = { generation: engine, samples, fields:readings, received, wall };
      setLast({ generation: engine, samples, fields:readings });
    }
    function clear() {
      latest = {};
      readings=[];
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
        const result = await invoke<Batch>("live_samples", { generation:engine,metrics,fields,legacy:!batch,observeCommands:!commandPreview });
        if (disposed || request !== epoch) return;
        if (result.generation !== engine || Math.abs(Date.now() - wallStart - (performance.now() - started)) >= 1000) {
          clear();
          return;
        }
        // V1 omits the provider and only supports API keys. V2 tags the reading.
        for (const field of result.fields??[]) field.key.provider=field.provider??"api";
        update(result);
      } catch {
        if (!disposed && request === epoch) {
          clear();
          const samples: Samples = {};
          for (const metric of metrics) {
            samples[metric] = { sequence: "0", health: "disconnected", age_ms: null, value_bp: null };
          }
          setLast({ generation: engine, samples, fields:fields.map(key=>({
            key, health:"disconnected",sequence:"0",revision:"0",age_ms:null,max_age_ms:0,value_milli:null,reason:null
          })) });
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
      if (!document.hidden && (metrics.some(m => latest[m]?.health === "ready") || readings.some(f=>f.health==="ready"))) update();
    }, 250);
    document.addEventListener("visibilitychange", onVisibilityChange);
    void poll();
    return () => {
      disposed = true;
      window.clearInterval(clock);
      window.clearTimeout(timer);
      document.removeEventListener("visibilitychange", onVisibilityChange);
    };
  }, [generation, batch, demand, fieldDemand, commandPreview]);
  const current=last?.generation===generation?last:undefined;
  return {samples:current?.samples??{},fields:current?.fields?.filter(f=>requestedFields.some(key=>sameField(f.key,key)))??[]};
}
