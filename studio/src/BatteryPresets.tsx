import { useState } from "react";
import type { BatteryGroup } from "./groups";
import { batteryOutput, boundaryStates, type BatteryState } from "./batteryGroup";
import { batteryBounds } from "./thresholdLinks";
import { layerReason, visibility } from "./conditions";
import type { Draft, Edit, Layer, PreviewInput, Signal, VisualizationReading } from "./draft";
import { display, labels, layerInputs, override, type Metric, type SourceReading } from "./signals";

const defaults:BatteryState[] = [
  ["10% · Charging",1000,10000],
  ["10% · Off",1000,0],
  ["15% · Off",1500,0],
  ["30% · Off",3000,0],
  ["Missing both",null,null],
] as const;

function input(id:string, bp:number|null|undefined):PreviewInput {
  return {id, value:bp===undefined ? {kind:"live"} : bp===null ? {kind:"unavailable"} :
    {kind:"system",value_bp:bp}};
}

function batteryChoices(draft:Draft, layer:Layer, metric:Metric) {
  const ids=layerInputs(layer);
  const options=draft.signals.filter(s=>s.metric===metric);
  const used=options.filter(s=>ids.includes(s.id));
  return used.length ? used : options;
}

function Reading({draft,options,signal,pick,sample}:{
  draft:Draft; options:Signal[]; signal?:Signal; pick:(id:string)=>void; sample:SourceReading;
}) {
  const metric=options[0].metric;
  const bp=signal && override(draft,signal.id);
  const value=bp===undefined ? sample.value : bp;
  return <div className="preset-reading">
    {options.length>1 ? <select aria-label={"Preview "+labels[metric]} value={signal?.id??""}
      onChange={e=>pick(e.currentTarget.value)}>
      <option disabled value="">Choose {labels[metric]}</option>
      {options.map(s=><option value={s.id} key={s.id}>{s.name} · {s.id}</option>)}
    </select> : <span>{signal?.name}</span>}
    {signal && <output data-simulated={bp!==undefined}>
      {bp!==undefined ? "Simulated · " : value!==null ? "Live · " : ""}
      {bp===null?"Missing":value===null?sample.status:display(metric,value)}
    </output>}
  </div>;
}

export function BatteryPresets({draft,layer,edit,sample,readings,select,group,selected}:{
  group?:BatteryGroup; selected:string;
  draft:Draft; layer:Layer; edit:(edit:Edit)=>void; sample:(metric:Metric)=>SourceReading;
  readings?:Record<string,VisualizationReading>; select:(id:string)=>void;
}) {
  const [levelId,pickLevel]=useState<string>();
  const [chargingId,pickCharger]=useState<string>();
  const bounds=group && batteryBounds(group,draft);
  const states=bounds ? boundaryStates(bounds.critical,bounds.warning) : defaults;
  const levels=batteryChoices(draft,layer,"battery.level");
  const chargers=batteryChoices(draft,layer,"battery.charging");
  const inputs=layerInputs(layer);
  if (!levels.length || !chargers.length || ![...levels,...chargers].some(s=>inputs.includes(s.id))) return null;
  const level=levels.length===1 ? levels[0] : levels.find(s=>s.id===levelId);
  const charging=chargers.length===1 ? chargers[0] : chargers.find(s=>s.id===chargingId);
  const capacity=level && override(draft,level.id);
  const power=charging && override(draft,charging.id);
  const shared=draft.layers.filter(l=>layerInputs(l).some(id=>id===level?.id || id===charging?.id));
  function apply(bp?:number|null,on?:number|null) {
    if (level && charging) edit({kind:"simulate-batch",inputs:[input(level.id,bp),input(charging.id,on)]});
  }
  return <section className="battery-presets" aria-label="Battery simulation">
    <div className="line">
      <b>Try a state</b>
      {level && charging && (capacity!==undefined || power!==undefined) ?
        <button className="link" onClick={()=>apply()}>Return battery to Live</button> : <small>Preview only</small>}
    </div>
    <div className="preset-pair">
      <Reading draft={draft} options={levels} signal={level} pick={pickLevel} sample={sample("battery.level")}/>
      <Reading draft={draft} options={chargers} signal={charging} pick={pickCharger} sample={sample("battery.charging")}/>
    </div>
    {group && <p className="battery-output" role="status">{batteryOutput(draft,group,readings)}</p>}
    <div className="shortcuts">
      {states.map(([name,bp,on])=><button key={name} disabled={!level || !charging}
        aria-pressed={capacity===bp && power===on} onClick={()=>apply(bp,on)}>{name}</button>)}
    </div>
    {level && charging ? <div className="preset-layers">
      <small>Shared by</small>
      {shared.map(l=>{
        const current=readings?.[l.id];
        const active=current?.active;
        const status=l.enabled && !current ? "Updating…" : visibility(l,current);
        return <button key={l.id} className="link" data-active={active} aria-pressed={selected===l.id}
          title={layerReason(draft,l,current)??status} onClick={()=>select(l.id)}>
          {l.name} · {status}</button>;
      })}
    </div> : <p>Choose which battery signals to simulate together.</p>}
  </section>;
}
