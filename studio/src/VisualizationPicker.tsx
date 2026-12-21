import { useState } from "react";
import type { Destination, Draft, Edit, Key, Layer, StopPolicy, Target } from "./draft";
import { overlaps, signalUnit } from "./scale";
import { presets, type Metric } from "./signals";

const defaults: Record<Metric, string> = {
  "cpu.usage": "F1–F12", "memory.usage": "Number row", "battery.level": "Arrows", "battery.charging": "",
};

export function UnitReview({from,to,layers,choose,cancel,disabled}:{
  from:string; to:string; layers:Layer[]; choose:(policy:StopPolicy)=>void; cancel?:()=>void; disabled?:boolean;
}) {
  return <div className="shared unit-review">
    <p>Change {from || "unitless"} to {to || "unitless"} on {layers.map(l=>l.name).join(", ")}?
      Values won’t be converted. Reset uses two colors at the new range limits.</p>
    <button disabled={disabled} onClick={()=>choose("keep")}>Keep stop values</button>
    <button disabled={disabled} onClick={()=>choose("reset")}>Reset stops to range</button>
    {cancel && <button className="link" onClick={cancel}>Cancel</button>}
  </div>;
}

export function linkSignal(signal:string, destination:Destination): Edit {
  switch(destination.kind) {
    case "meter": return {kind:"add",signal,keys:destination.keys};
    case "color-scale": return {kind:"add-scale",signal,target:destination.target,temperature:destination.temperature,stops:destination.stops};
    case "bind": return {kind:"layer",id:destination.layer,change:{
      kind:destination.policy==="reset"?"bind-resetting-stops":destination.policy==="keep"?"bind-keeping-stops":"bind",signal}};
    case "standalone": throw new Error("Choose a visualization for this signal.");
  }
}

function Example({scale}:{scale:boolean}) {
  return <span aria-hidden="true" className="mini-keys">
    {["#2dd4bf","#8bc193","#fabd3e","#f69e4c","#f64f61","#f64f61"].map((color,i)=>
      <i key={i} style={{background:scale?"#fabd3e":i<3?color:undefined}}/>)}
  </span>;
}

type Props = {
  draft:Draft; keys:Key[]; metric?:Metric; preset?:string; existing:boolean;
  bind?:Layer; temperature?:boolean; unit:string; disabled:boolean; submit:(destination:Destination)=>void;
};

export function VisualizationPicker({draft,keys,metric,preset,existing,bind,unit,temperature,disabled,submit}:Props) {
  const [scale,chooseScale] = useState(false);
  const [usePreset,setPreset] = useState(true);
  const [meterKeys,chooseMeter] = useState(preset ?? (metric?defaults[metric]:"F1–F12"));
  const [scaleKeys,chooseTarget] = useState("Entire keyboard");
  if (bind) {
    const from = bind.visualization && signalUnit(draft,bind.visualization.signal);
    if (bind.visualization?.kind==="color-scale" && from!=null && from!==unit) {
      return <UnitReview from={from} to={unit} layers={[bind]} disabled={disabled}
        choose={policy=>submit({kind:"bind",layer:bind.id,policy})}/>;
    }
    return <button className="primary" disabled={disabled}
      onClick={()=>submit({kind:"bind",layer:bind.id})}>Link to {bind.name}</button>;
  }
  const single = !scale && metric==="battery.charging";
  const choice = scale?scaleKeys:meterKeys;
  const named = single ? (choice?[choice]:[]) : choice==="All named keys" ? keys.map(k=>k[0]) : presets[choice];
  const target:Target = choice==="Entire keyboard" ? {kind:"whole"} : {kind:"selection",keys:named};
  const shared = draft.layers.filter(l=>overlaps(target,l));
  return <div className="meter-target">
    <div className="line"><b>Visualization</b><small>Example at 50%</small></div>
    <div className="visualization-picker" role="group" aria-label="Visualization">
      {[false,true].map(item=><button key={String(item)} aria-pressed={scale===item} onClick={()=>chooseScale(item)}>
        <Example scale={item}/>
        {item?"Color scale":"Gradient meter"}
      </button>)}
    </div>
    <p>{scale?"Every target key changes color together.":"More keys fill as the reading rises."}</p>
    {scale && temperature && <label>Starting colors
      <select value={usePreset?"weather":"range"} onChange={e=>setPreset(e.target.value==="weather")}>
        <option value="weather">Temperature · 5 stops</option>
        <option value="range">Signal range · 2 stops</option>
      </select>
    </label>}
    <label>{scale?"Scale target":single?"Indicator key":"Meter keys"}
      <select value={choice} onChange={e=>(scale?chooseTarget:chooseMeter)(e.target.value)}>
        {single && <option value="">Choose a key…</option>}
        {scale && <option>Entire keyboard</option>}
        {(single ? keys.map(k=>k[0]) : [...Object.keys(presets),"All named keys"]).map(p=><option key={p}>{p}</option>)}
      </select>
    </label>
    {!!shared.length && <p className="shared">Overlaps {shared.map(l=>l.name).join(", ")}.
      {scale?" The scale starts below existing layers.":" The meter starts above existing layers."}</p>}
    <div className="actions">
      {!existing && <button disabled={disabled} onClick={()=>submit({kind:"standalone"})}>Create signal</button>}
      <button className="primary" disabled={disabled || (target.kind==="selection" && !target.keys.length)}
        onClick={()=>submit(scale?{kind:"color-scale",target,temperature:temperature && usePreset}:{kind:"meter",keys:named})}>
        {scale?"Add color scale":"Add meter"}</button>
    </div>
    {!existing && <p>Adding a layer also creates its signal.</p>}
  </div>;
}
