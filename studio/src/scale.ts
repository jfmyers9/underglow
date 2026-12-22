import { barSummary, expandBar, isBar } from "./lightBar.ts";
import type { ColorStop, Draft, Layer, RGB, Target } from "./draft";

export function usesAbsoluteValues(view:Layer["visualization"]) {
  return view?.kind==="color-scale" || view?.kind==="threshold-indicator";
}

export function needsUnitReview(layer:Layer, id:string) {
  return (layer.visualization?.signal===id && usesAbsoluteValues(layer.visualization))
    || layer.show_when?.conditions.some(row=>row.signal_id===id);
}

export function parseHex(text: string): RGB | undefined {
  const value = text.trim().replace(/^#/, "");
  if (/^[a-f0-9]{6}$/i.test(value)) {
    return [0, 2, 4].map(i => Number.parseInt(value.slice(i, i + 2), 16)) as RGB;
  }
}

export function limits(stops: ColorStop[], index: number) {
  return {
    min: index ? stops[index - 1].value_milli + 1 : -1_000_000_000_000,
    max: index + 1 < stops.length ? stops[index + 1].value_milli - 1 : 1_000_000_000_000,
  };
}

// A new stop splits the widest available interval. Rust samples its color.
export function insertion(stops: ColorStop[]) {
  let after = -1, gap = 1;
  if (stops.length < 8) {
    for (let i=1; i<stops.length; i++) {
      const width = stops[i].value_milli - stops[i-1].value_milli;
      if (width > gap) { gap = width; after = i - 1; }
    }
  }
  return after;
}

export function reverseColors(stops: ColorStop[]) {
  return stops.map((s,i) => ({...s, color:stops[stops.length-1-i].color}));
}

export function position(stops: ColorStop[], value: number) {
  const low = stops[0].value_milli;
  return Math.max(0, Math.min(100, (value-low)*100/(stops[stops.length-1].value_milli-low)));
}

export function simulationValue(value: number, metric?: string) {
  if (!metric) return value;
  if (value < 0 || value > 100000 || value % 10 !== 0) return;
  if (metric === "battery.charging" && value !== 0 && value !== 100000) return;
  return value/10;
}

export function signalUnit(draft: Draft, id: string) {
  return [...draft.api_signals, ...draft.command_signals].find(s=>s.id===id)?.unit ??
    (draft.signals.find(s=>s.id===id)?.metric === "battery.charging" ? "charging" : "%");
}

export function coverage(target: Target) {
  return target.kind==="whole" ? "Entire keyboard" :
    barSummary(target.keys) ?? (target.keys.length <= 3 ? target.keys.join(", ") : target.keys.length + " named keys");
}

export function overlaps(target: Target, layer: Layer) {
  const other = layer.target;
  if (!layer.enabled || !other) return false;
  if (other.kind==="whole") return target.kind==="whole" || target.keys.some(k=>!isBar(k));
  if (target.kind==="whole") return other.keys.some(k=>!isBar(k));
  const names = new Set(expandBar(target.keys).map(k=>k.toLowerCase()));
  return expandBar(other.keys).some(k=>names.has(k.toLowerCase()));
}

export function covers(upper: Layer, lower: Layer) {
  if (!upper.opaque || (!upper.solid && upper.visualization?.kind!=="color-scale" && upper.visualization?.kind!=="signal-pulse") ||
      !upper.enabled || !lower.enabled || !upper.target || !lower.target) return false;
  if (upper.target.kind==="whole") return lower.target.kind==="whole" || lower.target.keys.every(k=>!isBar(k));
  if (lower.target.kind==="whole") return false;
  const names = new Set(expandBar(upper.target.keys).map(k=>k.toLowerCase()));
  return expandBar(lower.target.keys).every(k=>names.has(k.toLowerCase()));
}
