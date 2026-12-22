import type { Condition, Draft, Layer, Signal } from "./draft";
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

export function layerSignal(layer: Layer) {
  return layer.visualization?.signal;
}

// Renderer identity stays independent of the (possibly repeated) visibility inputs.
export function layerInputs(layer:Layer):string[] {
  const inputs = new Set<string>();
  if (layer.visualization) inputs.add(layer.visualization.signal);
  for (const row of layer.show_when?.conditions ?? []) inputs.add(row.signal_id);
  return [...inputs];
}

export function conditionLabel(draft:Draft, row:Condition) {
  const symbols={lt:"<",lte:"≤",gt:">",gte:"≥",eq:"=",ne:"≠"};
  const signal=[...draft.signals,...draft.api_signals,...draft.command_signals].find(s=>s.id===row.signal_id);
  if(!signal) return row.signal_id;
  const unit="unit" in signal?signal.unit:"%";
  const comparison="value_milli" in row ? symbols[row.op]+" "+nativeValue(row.value_milli, unit)
    : row.op==="is-on"?"is on":"is off";
  return signal.name+" "+comparison;
}

export function conditionSummary(draft:Draft, layer:Layer, prefix="Show when ") {
  const group=layer.show_when;
  if(!group) return "";
  return prefix+group.conditions.map(row=>conditionLabel(draft,row)).join(group.match==="all"?" and ":" or ");
}

export function override(draft: Draft, id: string) {
  return Object.hasOwn(draft.overrides, id) ? draft.overrides[id] : undefined;
}

export function needsReading(draft: Draft | undefined, metric: LiveMetric, selected: string | undefined, sources: boolean) {
  return sources || !!draft?.signals.some(s => {
    if (override(draft, s.id) !== undefined) return false;
    // The selected battery monitor displays both fields from one observation.
    if (selected === s.id && s.metric.startsWith("battery.") && metric.startsWith("battery.")) return true;
    return s.metric === metric && (selected === s.id || draft.layers.some(l => l.enabled && layerInputs(l).includes(s.id)));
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
    if (!layer.enabled) return [];
    return draft.signals.flatMap(signal=>{
      if (!layerInputs(layer).includes(signal.id) || !signal.metric.startsWith("battery.") ||
          override(draft, signal.id) !== undefined) return [];
      const sample = samples[signal.metric];
      if (sample?.health !== "unavailable" && sample?.health !== "stale") return [];
      return [{ name: layer.name, metric: signal.metric }];
    });
  });
}

import type { ApiSignal, CommandSignal, FieldSettings } from "./draft";
import type { FieldKey, FieldReading } from "./liveSamples";

// Parse decimal text one part at a time, including negative fractions.
// Editor and protocol use the same exact integer thousandths as the renderer.
export function parseMilli(text:string) {
  const match=/^([+-]?)(\d+)(?:\.(\d{0,3}))?$/.exec(text.trim().replace(/^−/,"-").replace(/^([+-]?)\.(?=\d)/,(_,sign)=>sign+"0."));
  if(!match) return;
  const value=Number(match[2])*1000+Number((match[3]??"").padEnd(3,"0"));
  if(value<=1_000_000_000_000) return match[1]==="-" && value ? -value:value;
}
export function nativeRange(values:string[]) {
  const [min_milli,max_milli]=values.map(parseMilli);
  if(min_milli!==undefined && max_milli!==undefined && min_milli<max_milli) return {min_milli,max_milli};
}
export function nativeValue(milli:number|null|undefined,unit:string) {
  return milli==null?"—":String(milli/1000)+(unit ? (unit==="%"?"":" ")+unit:"");
}
export function nativeBounds(s:FieldSettings) {
  return s.min_milli/1000+" to "+nativeValue(s.max_milli,s.unit);
}
export function firstKey(s:FieldSettings,n:number) {
  return s.min_milli+Math.ceil((s.max_milli-s.min_milli)/n);
}

// A field simulation drives every linked layer, even beyond the meter range.
export function simulationBounds(draft: Draft, signal: ApiSignal | CommandSignal) {
  let min = signal.min_milli, max = signal.max_milli;
  for (const {visualization: v, show_when} of draft.layers) {
    for (const row of show_when?.conditions ?? []) {
      if (row.signal_id === signal.id && "value_milli" in row) {
        min = Math.min(min, row.value_milli);
        max = Math.max(max, row.value_milli);
      }
    }
    if (!v || v.signal !== signal.id || v.kind === "gradient-meter" || v.kind === "signal-pulse") continue;
    for (const stop of v.kind==="color-scale" ? v.stops : v.threshold.bands) {
      min = Math.min(min, stop.value_milli);
      max = Math.max(max, stop.value_milli);
    }
  }
  return {min, max};
}

export function fieldDemand(draft:Draft|undefined, focused?:string, api=true, commands=true):FieldKey[] {
  const unique=new Map<string,FieldKey>();
  if(!draft)return [];
  const collect=(signals:CommandSignal[],provider:"command"|"api")=>{
    for(const s of signals){
      if(("offline" in s && s.offline) || override(draft,s.id)!==undefined) continue;
      if(focused===s.id || draft.layers.some(l=>l.enabled && layerInputs(l).includes(s.id)))
        unique.set(JSON.stringify([provider,s.key.connection_id,s.key.field_id]),
          provider==="command"?{...s.key,provider}:s.key);
    }
  }
  if(api)collect(draft.api_signals??[],"api");
  if(commands)collect(draft.command_signals??[],"command");
  return [...unique.values()];
}

export function waitingForWeather(delay?: number|null) {
  if (delay==null || delay<=0) return "Waiting for weather…";
  const seconds = Math.ceil(delay/1000);
  return "Waiting for weather · Next attempt in " + (seconds<60 ? seconds+" s" :
    Math.floor(seconds/60)+":"+String(seconds%60).padStart(2,"0"));
}

export function apiReading(signal:ApiSignal,fields:FieldReading[],engine:string,enabled:boolean,fixture:boolean) {
  if(signal.offline) return {status:"Berlin example · Link a weather field to go live",value:null};
  const f=fields.find(f=>(f.provider??f.key.provider??"api")==="api" && f.key.connection_id===signal.key.connection_id && f.key.field_id===signal.key.field_id);
  const reason:Record<string,string>={
    missing:"Needs connection", disabled:"Updates off · Enable in Sources", units:"Units changed · Retest source",
    field:"Field unavailable · Retest source", retrying:"Request failed · Retrying", store:"Source store unavailable",
    cooldown:"Waiting for request cooldown", failed:"Request failed · Check source",
  };
  const status=engine!=="connected"?"Engine offline":!enabled?"Update the engine":!f?"Waiting for a reading…":
    f.health==="ready"?(fixture?"Example":"Live")+" · "+Math.floor((f.age_ms??0)/1000)+" s ago"+(f.reason==="retrying"?" · Retrying":""):
    f.reason && reason[f.reason]?reason[f.reason]:f.health==="warming"?"Measuring…":
    f.health==="disconnected"?"Connection lost · Retrying":"Waiting for fresh data…";
  const wait = enabled && engine === "connected" && f?.next_run_ms != null &&
    (f.reason === "cooldown" || f.reason === "retrying")
    ? " · Next attempt in " + Math.ceil(f.next_run_ms / 1000) + " s" : "";
  if(enabled && engine==="connected" && f?.weather && f.health!=="ready" &&
    (f.health==="warming" || f.health==="stale" || f.reason==="cooldown" || f.reason==="retrying")) {
    const reason=f.health==="stale"?"Last reading expired · ":f.reason==="retrying"?"Request failed · ":"";
    return {status:reason+waitingForWeather(f.next_run_ms),value:null};
  }
  return {status:status + wait,value:enabled && engine==="connected" && f?.health==="ready"?f.value_milli:null};
}
export type ApiReading=ReturnType<typeof apiReading>;

export function commandReading(signal:CommandSignal,fields:FieldReading[],engine:string,enabled:boolean,fixture:boolean,preview:boolean):ApiReading {
  const f=fields.find(f=>(f.provider??f.key.provider)==="command" &&
    f.key.connection_id===signal.key.connection_id && f.key.field_id===signal.key.field_id);
  const reason:Record<string,string>={
    missing:"Missing field · Relink in Sources", store:"Command store unavailable",
    review_required:"Review and allow live runs in Sources", stopped:"Stopped · Review in Sources",
    test_expired:"Test expired · Run once in Sources", changed:"Command changed · Review in Sources",
    identity_changed:"Program or disk changed · Review in Sources",
    missing_field:"No value for this field", running:"Running…",
    waiting:preview||f?.hardware?"Waiting for scheduled run…":"Start live preview to request readings",
  };
  if(engine!=="connected" || !enabled)return {status:engine==="connected"?"Update the engine":"Engine offline",value:null};
  if(!f)return {status:"Waiting for a reading…",value:null};
  if(f.health==="ready")return {value:f.value_milli,status:
    (fixture?"Example":preview||f.hardware?"Live":"Cached")+" · "+Math.floor((f.age_ms??0)/1000)+" s ago"};
  const status=f.health==="stale"?"Reading expired":f.health==="disconnected"?"Connection lost · Retrying":
    reason[f.reason??""]??"Run failed · Test again in Sources";
  return {status,value:null};
}

export function reviewCommands(draft:Draft,list:import("./commandSources").Commands){
  const ids=new Set(draft.command_signals.map(s=>s.key.connection_id));
  return [...ids].map(id=>{
    const source=list.sources.find(s=>s.connection_id===id);
    const signals=draft.command_signals.filter(s=>s.key.connection_id===id);
    const layers=draft.layers.filter(l=>l.enabled && signals.some(s=>layerInputs(l).includes(s.id)));
    const missing=signals.filter(s=>!source?.fields.some(f=>f.field_id===s.key.field_id));
    const blocked=signals.filter(s=>(!source?.approved || missing.includes(s)) &&
      layers.some(l=>layerInputs(l).includes(s.id)));
    return {id,source,signals,layers,missing,blocked};
  });
}
