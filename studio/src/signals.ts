import type { Draft, Signal } from "./draft";
import type { LiveMetric, Samples } from "./liveSamples";

export type Metric = Signal["metric"];
export const metrics: Metric[] = ["cpu.usage", "memory.usage", "battery.level", "battery.charging"];
export const labels: Record<Metric, string> = {
  "cpu.usage": "CPU usage", "memory.usage": "RAM usage",
  "battery.level": "Battery level", "battery.charging": "Charging",
};
export const presets: Record<string, string[]> = {
  "F1–F12": Array.from({ length: 12 }, (_, i) => "F" + (i + 1)),
  "Number row": [..."1234567890"], WASD: [..."WASD"],
  Arrows: ["ArrowUp", "ArrowLeft", "ArrowDown", "ArrowRight"],
};

export function override(draft: Draft, id: string) {
  return Object.hasOwn(draft.overrides, id) ? draft.overrides[id] : undefined;
}

export function needsReading(draft: Draft | undefined, metric: LiveMetric, selected: string | undefined, sources: boolean) {
  return sources || !!draft?.signals.some(s => {
    if (override(draft, s.id) !== undefined) return false;
    // The selected battery monitor displays both fields from one observation.
    if (selected === s.id && s.metric.startsWith("battery.") && metric.startsWith("battery.")) return true;
    return s.metric === metric && (selected === s.id || draft.layers.some(l => l.enabled && l.meter?.signal === s.id));
  });
}

export function range(fields: string[]) {
  const [min_bp, max_bp] = fields.map(v => Math.round(Number(v) * 100));
  if (fields.every(v => /^([0-9]+(\.[0-9]{0,2})?|\.[0-9]{1,2})$/.test(v)) && min_bp < max_bp && max_bp <= 10000)
    return { min_bp, max_bp };
}

export function signalRange(s: Signal) {
  return s.metric === "battery.charging" ? "On / off" : `${s.min_bp / 100}–${s.max_bp / 100}%`;
}

export function display(metric: Metric, bp?: number | null) {
  if (bp == null) return "—";
  if (metric === "battery.charging") return bp ? "On" : "Off";
  return (bp / 100).toFixed(2) + "%";
}

export function reading(metric: Metric, engine: string, supported: string[], samples: Samples) {
  const sample = samples[metric];
  const status = engine === "connecting" ? "Connecting…"
    : engine === "incompatible" ? "Update the engine"
    : engine !== "connected" ? "Engine offline"
    : !supported.includes(metric) ? "Update the engine"
    : !sample || sample.health === "warming" ? "Measuring…"
    : sample.health === "disconnected" ? "Connection lost · retrying…"
    : sample.health === "stale" ? "Waiting for fresh data…"
    : sample.reason === "no_battery" ? "No system battery detected"
    : sample.reason === "incompatible_units" ? "Cannot combine battery capacities"
    : sample.reason === "missing_field" ? (metric === "battery.charging" ? "Charging state unknown" : "Capacity unavailable")
    : sample.reason === "read_failed" ? "Battery read failed · retrying…"
    : sample.health === "unavailable" ? "Unavailable · retrying…"
    : "Live · " + ((sample.age_ms ?? 0) / 1000).toFixed(1) + " s ago";
  const value = (key: Metric) => engine === "connected" && supported.includes(key) ? samples[key]?.value_bp ?? null : null;
  const battery = metric.startsWith("battery.") ? { level:value("battery.level"), charging:value("battery.charging") } : null;
  return { status, value: value(metric), sequence: sample?.sequence, battery };
}
export type SourceReading = ReturnType<typeof reading>;

export function idleBatteryLayers(draft: Draft, samples: Samples) {
  return draft.layers.flatMap(layer => {
    if (!layer.enabled || !layer.meter) return [];
    const signal = draft.signals.find(s => s.id === layer.meter?.signal);
    if (!signal?.metric.startsWith("battery.") || override(draft, signal.id) !== undefined) return [];
    const sample = samples[signal.metric];
    if (sample?.health !== "unavailable" && sample?.health !== "stale") return [];
    return [{ name: layer.name, metric: signal.metric }];
  });
}
