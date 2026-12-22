import type { Change, Condition, Draft, ExternalActivation, Layer, VisualizationReading } from "./draft";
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
export function conditionChange(input: Input | undefined, op: Condition["op"], text: string): Change | undefined {
  if (!input) return {kind:"clear-condition"};
  const create = input.source === "Add system signal" && input.metric
    ? {metric:input.metric, name:input.name} : undefined;
  const signal_id = input.id;
  if (op === "is-on" || op === "is-off") {
    if (input.metric !== "battery.charging") return;
    return {kind:"set-condition", condition:{signal_id,op}, create};
  }
  if (input.metric === "battery.charging") return;
  const value_milli = parseMilli(text);
  if (value_milli === undefined) return;
  if (input.metric && (value_milli < 0 || value_milli > 100000 || /\.\d{3}/.test(text))) return;
  return {kind:"set-condition", condition:{signal_id,op,value_milli}, create};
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
