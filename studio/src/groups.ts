import type { Condition, Draft, Layer, Target } from "./draft";

export type NumericCondition = Extract<Condition,{value_milli:number}>;
export type ComparisonRef = {layer_id:string; op:NumericCondition["op"]};
export type Parameter = {id:string; name:string; signal_id:string; comparisons:ComparisonRef[]};

export type LayerGroup = { id: string; name: string } & (
  | { kind: "battery-status"; members: { low: string; critical: string; charging: string } }
  | { kind: "custom"; members: string[]; parameters?: Parameter[] }
);
export type BatteryGroup = Extract<LayerGroup,{kind:'battery-status'}>;
export type Selection = {kind:"group" | "layer"; id:string};
export type Block = { group?: LayerGroup; layers: Layer[] };

function memberIds(group: LayerGroup) {
  return group.kind === "custom" ? group.members : Object.values(group.members);
}

export function parentOf(draft: Draft, id: string) {
  return draft.layer_groups.find(group => memberIds(group).includes(id));
}

// The desktop returns layers top first and metadata in storage order.
// Derive both headers and children from the visible stack, including on Undo.
export function blocks(draft: Draft): Block[] {
  const result: Block[] = [];
  for (const layer of draft.layers) {
    const group = parentOf(draft, layer.id);
    const last = result.at(-1);
    if (group && last?.group === group) last.layers.push(layer);
    else result.push({ group, layers: [layer] });
  }
  return result;
}

export function selectionAfter(old: Draft | undefined, next: Draft, selected: Selection): Selection {
  if (old) {
    if (selected.kind === "group" && next.layer_groups.some(g => g.id === selected.id)) return selected;
    const group = selected.kind === "group" && old.layer_groups.find(g => g.id === selected.id);
    const ids = group ? memberIds(group) : [selected.id];
    const surviving = next.layers.find(layer => ids.includes(layer.id));
    if (surviving) return {kind:"layer", id:surviving.id};
    const index = old.layers.findIndex(l => ids.includes(l.id));
    const neighbor = next.layers[Math.min(index, next.layers.length - 1)];
    if (neighbor) return {kind:"layer", id:neighbor.id};
  }
  const id=next.layers.find(l=>l.visualization || l.solid)?.id ?? next.layers[0]?.id ?? "";
  const parent=parentOf(next,id);
  return parent?.kind==="battery-status" ? {kind:"group",id:parent.id} : {kind:"layer",id};
}

export function sharedTarget(layers:Layer[]): Target | undefined {
  const first = layers[0]?.target;
  if (!first) return;
  return layers.every(({target}) => first.kind === "whole" ? target?.kind === "whole" :
    target?.kind === "selection" && target.keys.length === first.keys.length &&
    target.keys.every((key,i) => key.toLowerCase() === first.keys[i].toLowerCase())) ? first : undefined;
}

export function enabledState(layers:Layer[]) {
  return layers.every(l=>l.enabled) ? "On" : layers.some(l=>l.enabled) ? "Mixed" : "Off";
}

export function adjacent(layers:Layer[], ids:string[]) {
  const start = layers.findIndex(l=>ids.includes(l.id));
  return ids.length >= 2 && start >= 0 && start + ids.length <= layers.length &&
    layers.slice(start,start+ids.length).every(l=>ids.includes(l.id));
}
