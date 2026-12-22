import type { Draft, Layer, VisualizationReading } from "./draft";
import type { BatteryGroup } from "./groups";
import { barSummary } from "./lightBar.ts";
import { covers, overlaps } from "./scale.ts";

export type BatteryState = readonly [string,number|null,number|null];

// System samples are basis points, conditions are thousandths of a percent.
// A one-basis-point amber band gives two identical examples, so show it once.
export function boundaryStates(criticalMilli:number, warningMilli:number):BatteryState[] {
  const critical=criticalMilli/10, warning=warningMilli/10;
  const off=new Set([critical-1,critical,warning-1,warning]);
  return [
    [critical/100+"% · Charging",critical,10000],
    ...[...off].map(bp=>[bp/100+"% · Off",bp,0] as const),
    ["Missing level",null,10000],
    ["Missing charging",critical,null],
    ["Missing both",null,null],
  ];
}

export function batteryCandidate(draft:Draft,ids:string[]) {
  if (ids.length!==3) return;
  return draft.battery_candidates.find(candidate=>candidate.ids.every(id=>ids.includes(id)));
}

// Read the compiled frame only. Never infer a winner from a numeric sample.
// Only name another layer if we know it covers the entire shared target.
export function batteryOutput(draft:Draft, group:BatteryGroup, readings?:Record<string,VisualizationReading>) {
  const members=Object.values(group.members);
  const layers=draft.layers.filter(l=>members.includes(l.id));
  const enabled=layers.filter(l=>l.enabled);
  if (!enabled.length) return "All battery layers are off.";
  if (!readings || enabled.some(l=>!readings[l.id])) return "Updating battery status…";
  const active=enabled.find(l=>readings[l.id].active);
  const target=enabled[0].target!;
  const missing=enabled.some(l=>readings[l.id].health!=="ready" ||
    readings[l.id].show_when?.rows.some(row=>row.health!=="ready"));
  const prefix=missing ? "Waiting for battery data. " : "";
  for (const layer of draft.layers) {
    if (!layer.enabled) continue;
    if (layer===active) {
      const result=readings[layer.id];
      const period=result.kind==="signal-pulse" ? result.period_ms : null;
      return layer.name+" active"+(period ? " · "+period/1000+" s per breath" : "");
    }
    if (members.includes(layer.id)) continue;
    if (!layer.visualization && !layer.solid) break;
    if ((!layer.solid && !readings[layer.id]?.active) || !overlaps(target,layer)) continue;
    if (!covers(layer,enabled[0])) break;
    if (active) return active.name+" covered by "+layer.name+".";
    return prefix+"Showing "+layer.name+".";
  }
  return active ? active.name+" active · Check overlapping layers." :
    prefix+"Battery layers are transparent.";
}

export function statusTarget(layer:Layer) {
  const target=layer.target;
  if (target?.kind==="whole") return "Entire keyboard";
  const keys=target?.keys??[];
  const bar=barSummary(keys);
  if (bar) return bar;
  if (keys.length===4 && keys.every(k=>k.toLowerCase().startsWith("arrow"))) return "Arrow keys";
  return keys.join(", ");
}
