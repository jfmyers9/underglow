import type { Change, Condition, ConditionGroup, Draft, ExternalActivation, Layer, VisualizationReading } from "./draft";
import { conditionLabel, display, labels, metrics, nativeValue, override, parseMilli, type Metric } from "./signals.ts";

export const operators = {
  gte: "Is at least", gt: "Is above", lte: "Is at most", lt: "Is below",
  eq: "Is equal to", ne: "Is not equal to",
};
export const switches = { "is-on": "Is on", "is-off": "Is off" };

export type Input = {
  id: string;
  name: string;
  unit: string;
  source: "System" | "Web API" | "Command" | "Add system signal";
  metric?: Metric;
};

export function conditionInputs(draft: Draft): Input[] {
  const inputs: Input[] = [
    ...draft.signals.map(s => ({ id:s.id, name:s.name, unit:"%", source:"System" as const, metric:s.metric })),
    ...draft.api_signals.map(s => ({id:s.id, name:s.name, unit:s.unit, source:"Web API" as const})),
    ...draft.command_signals.map(s => ({id:s.id, name:s.name, unit:s.unit, source:"Command" as const})),
  ];
  if (inputs.length >= 16) return inputs;
  for (const metric of metrics) {
    if (draft.signals.some(s => s.metric === metric)) continue;
    const base = "system-" + metric.replace(".", "-");
    let id = base;
    for (let i=2; inputs.some(s => s.id === id); i++) id = base + "-" + i;
    let name = labels[metric];
    for (let i=2; inputs.some(s => s.name === name); i++) name = labels[metric] + " " + i;
    inputs.push({id, name, source:"Add system signal", metric, unit:"%"});
  }
  return inputs;
}

// Keep text local until Apply. All comparisons use raw thousandths, including
// percentages, which only have two decimal places in system observations.
export function comparison(input: Input, op: Condition["op"], text: string): Condition | undefined {
  const signal_id = input.id;
  if (op === "is-on" || op === "is-off") {
    if (input.metric !== "battery.charging") return;
    return {signal_id,op};
  }
  if (input.metric === "battery.charging") return;
  const value_milli = parseMilli(text);
  if (value_milli === undefined) return;
  if (input.metric && (value_milli < 0 || value_milli > 100000 || /\.\d{3}/.test(text))) return;
  return {signal_id,op,value_milli};
}

export type RuleRow = {id:string; op:Condition["op"]; text:string};
export function groupChange(inputs:Input[], mode:ConditionGroup["match"], rows:RuleRow[]): Change | undefined {
  if (!rows.length) return {kind:"clear-condition"};
  if (rows.length > 8) return;
  const conditions:Condition[] = [];
  for (const row of rows) {
    const input = inputs.find(s=>s.id===row.id);
    const condition = input && comparison(input,row.op,row.text);
    if (!condition) return;
    conditions.push(condition);
  }
  const create = inputs.flatMap(({id,name,source,metric}) =>
    source==="Add system signal" && metric && conditions.some(c=>c.signal_id===id) ? [{id,name,metric}] : []);
  return {kind:"set-conditions", group:{match:mode,conditions}, create};
}

// Static range hints, independent of live eligibility. Treat each Any row as
// an alternative and intersect the constraints on each distinct signal ID.
function alternatives(group?:ConditionGroup) {
  return group?.match==="any" ? group.conditions.map(row=>[row]) : [group?.conditions ?? []];
}

function possible(inputs:Input[], rows:Condition[]) {
  for (const id of new Set(rows.map(c=>c.signal_id))) {
    const metric = inputs.find(s=>s.id===id)?.metric;
    const step = metric==="battery.charging" ? 100000 : metric ? 10 : 1;
    let min = metric ? 0 : -1e12;
    let max = metric ? 100000 : 1e12;
    const excluded = new Set<number>();
    for (const row of rows) {
      if (row.signal_id!==id) continue;
      switch (row.op) {
        case "is-on": min = 100000; break;
        case "is-off": max = 0; break;
        case "gt": min = Math.max(min,row.value_milli+step); break;
        case "gte": min = Math.max(min,row.value_milli); break;
        case "lt": max = Math.min(max,row.value_milli-step); break;
        case "lte": max = Math.min(max,row.value_milli); break;
        case "eq": min = Math.max(min,row.value_milli); max = Math.min(max,row.value_milli); break;
        case "ne": excluded.add(row.value_milli); break;
      }
    }
    while (excluded.has(min)) min += step;
    if (min>max) return false;
  }
  return true;
}

export function canMatch(inputs:Input[], a?:ConditionGroup, b?:ConditionGroup) {
  return alternatives(a).some(left=>alternatives(b).some(right=>possible(inputs,[...left,...right])));
}

export function activationText(rule: ExternalActivation) {
  const source = rule.source + (rule.instance ? " / " + rule.instance : "");
  switch (rule.kind) {
    case "while-state": return source + " · " + (rule.state ?? "present");
    case "on-event": return source + " · " + rule.event + " for " + rule.duration_ms/1000 + " s";
    case "on-transition": return source + " · " + (rule.from_state ?? "Any state") + " → " + rule.state + " for " + rule.duration_ms/1000 + " s";
  }
}

// The frame is the only authority on visibility. Do not evaluate comparisons in JS.
export function visibility(layer: Layer, reading?: VisualizationReading) {
  if (!layer.enabled) return "Layer off";
  if (layer.show_when) {
    if (!reading?.show_when || reading.show_when.result === "unknown") return "Waiting for a reading";
    if (reading.show_when.result === "fail") return "Condition false";
  }
  if (layer.external_activation && reading?.activation_active === false) return "Waiting for external activation";
  if (reading?.health !== "ready") return "Waiting for a reading";
  return reading.active ? "Active" : "Renderer idle";
}

const healthText = {ready:"Ready",warming:"Warming up",stale:"Stale",unavailable:"Unavailable"};

export function conditionRows(draft:Draft, layer:Layer, reading?:VisualizationReading) {
  const signals = [...draft.signals,...draft.api_signals,...draft.command_signals];
  return (layer.show_when?.conditions??[]).map((c,index)=>{
    const id=c.signal_id;
    const signal=signals.find(s=>s.id===id);
    const row=reading?.show_when?.rows[index];
    // A repeated signal can have a different verdict on each row.
    const evidence=layer.enabled && row?.index===index && row.signal_id===id ? row : undefined;
    const value=evidence?.value_milli;
    const simulated=override(draft,id);
    const source=simulated===undefined ? "Live" : signal && "example" in signal && signal.example ? "Example" : "Simulated";
    const actual=!evidence ? layer.enabled ? "Updating…" : "Not evaluated" :
      value==null ? simulated===null ? "Missing" : healthText[evidence.health] :
      signal && "metric" in signal ? display(signal.metric,value/10) : nativeValue(value,signal?.unit??"");
    return {id,label:conditionLabel(draft,c),name:signal?.name??id,actual,source,
      verdict:evidence?.result,health:evidence?.health};
  });
}

// Explain the deciding evidence reported by Rust. An unknown row can coexist
// with a decisive Fail (All) or Pass (Any).
export function layerReason(draft:Draft, layer:Layer, reading?:VisualizationReading) {
  if (!layer.enabled) return "This layer is switched off.";
  if (!reading) return;
  const report=reading.show_when;
  if (report && report.result!=="pass") {
    const rows=conditionRows(draft,layer,reading);
    if (report.result==="unknown") {
      const missing=[...new Set(rows.filter(r=>r.verdict==="unknown").map(r=>r.name+" · "+r.actual))];
      return "Waiting for "+missing.join(", ")+".";
    }
    if (layer.show_when?.match==="any" && rows.length>1) return "None of the conditions match.";
    const failed=rows.find(r=>r.verdict==="fail");
    return failed ? "Unmet condition · "+failed.label+". Current value is "+failed.actual+"." : "The condition did not match.";
  }
  if (layer.external_activation && reading.activation_active===false)
    return "Waiting for external activation · "+activationText(layer.external_activation)+".";
  const renderer=[...draft.signals,...draft.api_signals,...draft.command_signals].find(s=>s.id===reading.signal_id);
  if (reading.health!=="ready") {
    const state=override(draft,reading.signal_id)===null?"Simulated missing":healthText[reading.health];
    return (report?"Conditions match. ":"")+"Waiting for "+(renderer?.name??reading.signal_id)+" · "+state+".";
  }
  if (reading.kind==="threshold-indicator" && !reading.active)
    return reading.band===null ? "No threshold band is active." : "The active band is transparent.";
  if (!reading.active) return "The visualization is idle.";
  if (layer.brightness===0) return "Layer brightness is zero.";
  if (reading.kind==="gradient-meter" && reading.lit_count===0) return "The reading is below the first key.";
}
