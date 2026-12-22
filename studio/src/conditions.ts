import type { Change, Condition, ConditionGroup, Draft, ExternalActivation, Layer, VisualizationReading } from "./draft";
import { labels, metrics, parseMilli, type Metric } from "./signals.ts";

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
