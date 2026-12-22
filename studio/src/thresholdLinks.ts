import type { Change, Condition, ConditionGroup, Draft, Edit, Layer } from "./draft";
import type { LayerGroup, NumericCondition, Parameter } from "./groups";
import { comparison, type Input } from "./conditions.ts";

export type Choice = {
  key:string; layer:Layer; row:NumericCondition; ambiguous:boolean; owner?:Parameter;
};

// IDs and operators identify a binding. Row indices are only for rendering
// duplicate, deliberately unselectable rows in the checklist.
export function ownerOf(group:LayerGroup, layer:Layer, row:Condition) {
  if (group.kind==="custom") return group.parameters?.find(p=>p.signal_id===row.signal_id &&
    p.comparisons.some(ref=>ref.layer_id===layer.id && ref.op===row.op));
}

export function choices(group:LayerGroup, layers:Layer[]):Choice[] {
  return layers.flatMap(layer=>{
    const rows = layer.show_when?.conditions ?? [];
    return rows.flatMap((row,i)=>{
      if (!("value_milli" in row)) return [];
      const ambiguous = rows.some(other=>other!==row && other.signal_id===row.signal_id && other.op===row.op);
      return [{key:JSON.stringify([layer.id,i]),layer,row,ambiguous,owner:ownerOf(group,layer,row)}];
    });
  });
}

export function commonValue(items:Choice[]) {
  const first=items[0]?.row.value_milli;
  if (items.every(item=>item.row.value_milli===first)) return first;
}

export function numericValue(input:Input|undefined, text:string) {
  const row=input && comparison(input,"lt",text);
  if (row && "value_milli" in row) return row.value_milli;
}

export function affectedControls(group:LayerGroup|undefined, layer:Layer, next?:ConditionGroup) {
  if (group?.kind!=="custom") return [];
  return (group.parameters??[]).filter(p=>p.comparisons.some(ref=>{
    if (ref.layer_id!==layer.id) return false;
    const matches=(c:Condition)=>c.signal_id===p.signal_id && c.op===ref.op;
    const original=layer.show_when?.conditions.find(matches);
    const updated=next?.conditions.filter(matches)??[];
    return updated.length!==1 || !original || !("value_milli" in original) ||
      !("value_milli" in updated[0]) || original.value_milli!==updated[0].value_milli;
  }));
}

export function memberEdit(group:LayerGroup|undefined, layer:Layer, change:Change):Edit {
  const unlink=affectedControls(group,layer,change.kind==="set-conditions"?change.group:undefined);
  if (group && (group.kind==="battery-status" || unlink.length))
    return {kind:"resolve-layer",id:layer.id,group_id:group.id,convert_battery:group.kind==="battery-status",
      unlink:unlink.map(p=>p.id),change};
  return {kind:"layer",id:layer.id,change};
}

export function batteryBounds(group:LayerGroup, draft:Pick<Draft,"layers">) {
  if (group.kind!=="battery-status") return;
  const low=draft.layers.find(l=>l.id===group.members.low);
  const rows=low?.show_when?.conditions;
  const critical=rows?.find(c=>c.op==="gte");
  const warning=rows?.find(c=>c.op==="lt");
  if (critical && warning && "value_milli" in critical && "value_milli" in warning)
    return {critical:critical.value_milli,warning:warning.value_milli,signal:critical.signal_id};
}
