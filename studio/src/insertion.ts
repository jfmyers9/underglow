import type { Draft, Layer, Signal, Target } from "./draft";
import type { LayerGroup } from "./groups";
import { overlaps } from "./scale.ts";
import { layerInputs } from "./signals.ts";

type Slot = {id:string; name:string; input:
  | {kind:"system"; metric:Signal["metric"]; min_bp:number; max_bp:number}
  | {kind:"field"; provider:"api"|"command"; unit:string; min_milli:number; max_milli:number}};
export type Review = { id:string; name:string; group:LayerGroup; layers:Layer[];
  slots:Slot[]; candidates:Record<string,string[]> };

// Candidate IDs come from the same Rust resolver that checks Apply.
export function insertion(draft:Draft, item:Review, choices:Record<string,string>, target?:Target) {
  const signals=[...draft.signals,...draft.api_signals,...draft.command_signals];
  const inputs=item.slots.map(slot=>{
    const options=signals.filter(s=>item.candidates[slot.id].includes(s.id));
    const external=slot.input.kind==="field";
    const create=!external && !options.length;
    const selected=options.find(s=>s.id===choices[slot.id]) ?? (!external && options.length===1 ? options[0] : undefined);
    const members=item.layers.filter(l=>layerInputs(l).includes(slot.id));
    return {slot,options,create,selected,members};
  });
  const signalCount=signals.length+inputs.filter(i=>i.create).length;
  const layerCount=draft.layers.length+item.layers.length;
  const shared=draft.layers.filter(l=>item.layers.some(m=>m.enabled && overlaps(target??m.target!,l)));
  const missing=inputs.some(i=>!i.create && !i.options.length);
  const limit=signalCount>16 ? "Remove an unused signal to stay within 16 signals." :
    layerCount>64 ? "Remove layers to stay within 64 layers." : "";
  const blocked=!!limit || inputs.some(i=>!i.create && !i.selected) ||
    (target?.kind==="selection" && !target.keys.length) ||
    (target?.kind==="whole" && item.layers.some(l=>l.visualization?.kind==="gradient-meter"));
  return {inputs,signalCount,layerCount,shared,missing,limit,blocked};
}
