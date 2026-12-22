import { leds } from "./lightBar";
import { usesAbsoluteValues } from "./scale";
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
      Values won’t be converted. Reset uses the new range for color stops and thresholds.</p>
    {layers.some(l=>l.show_when) && <p>Condition values stay unchanged with either choice.</p>}
    <button disabled={disabled} onClick={()=>choose("keep")}>Keep values</button>
    <button disabled={disabled} onClick={()=>choose("reset")}>Reset to range</button>
    {cancel && <button className="link" onClick={cancel}>Cancel</button>}
  </div>;
}

export function linkSignal(signal:string, destination:Destination): Edit {
  switch(destination.kind) {
    case "signal-pulse": return {kind:"add-pulse",signal,target:destination.target};
    case "threshold-indicator": return {kind:"add-threshold",signal,target:destination.target};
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
  const [kind,choose] = useState<"meter"|"scale"|"indicator"|"pulse">("meter");
  const scale = kind==="scale";
  const pulse = kind==="pulse";
  const [pulseKeys,choosePulse] = useState("Arrows");
  const indicator = kind==="indicator";
  const [alertKey,chooseKey] = useState("Escape");
  const [usePreset,setPreset] = useState(true);
  const [meterKeys,chooseMeter] = useState(preset ?? (metric?defaults[metric]:"F1–F12"));
  const [scaleKeys,chooseTarget] = useState("Entire keyboard");
  if (bind) {
    const from = bind.visualization && signalUnit(draft,bind.visualization.signal);
    if (usesAbsoluteValues(bind.visualization) && from!=null && from!==unit) {
      return <UnitReview from={from} to={unit} layers={[bind]} disabled={disabled}
        choose={policy=>submit({kind:"bind",layer:bind.id,policy})}/>;
    }
    return <button className="primary" disabled={disabled}
      onClick={()=>submit({kind:"bind",layer:bind.id})}>Link to {bind.name}</button>;
  }
  const single = indicator || (kind==="meter" && metric==="battery.charging");
  const choice = pulse?pulseKeys:indicator?alertKey:scale?scaleKeys:meterKeys;
  const named = single ? (choice?[choice]:[]) : choice==="All named keys" ? keys.map(k=>k[0]) : choice==="Light bar" ? ["LightBar"] : presets[choice];
  const target:Target = choice==="Entire keyboard" ? {kind:"whole"} : {kind:"selection",keys:named};
  const shared = draft.layers.filter(l=>overlaps(target,l));
  return <div className="meter-target">
    <div className="line"><b>Visualization</b><small>Choose a layer type</small></div>
    <div className="visualization-picker" role="group" aria-label="Visualization">
      <button aria-pressed={kind==="meter"} onClick={()=>choose("meter")}><Example scale={false}/>Gradient meter</button>
      <button aria-pressed={scale} onClick={()=>choose("scale")}><Example scale/>Color scale</button>
      <button aria-pressed={indicator} onClick={()=>choose("indicator")}>
        <span className="mini-keys" aria-hidden="true"><i/><i style={{background:"#ffaa00"}}/><i style={{background:"#ff2323"}}/></span>
        Threshold indicator
      </button>
      <button aria-pressed={pulse} onClick={()=>choose("pulse")}>
        <span className="mini-keys" aria-hidden="true">{[.2,.6,1,.6,.2].map((opacity,i)=>
          <i key={i} style={{background:"#34d399",opacity}}/>)}</span>
        Signal pulse
      </button>
    </div>
    <p>{pulse?"Keys breathe together. Each cycle takes 1.5 seconds at the signal minimum and 6 seconds at the maximum.":indicator?"Show an alert at or above each threshold. Below the first, the background stays visible.":scale?"Every target key changes color together.":"More keys fill as the reading rises."}</p>
    {scale && temperature && <label>Starting colors
      <select value={usePreset?"weather":"range"} onChange={e=>setPreset(e.target.value==="weather")}>
        <option value="weather">Temperature · 5 stops</option>
        <option value="range">Signal range · 2 stops</option>
      </select>
    </label>}
    <label>{pulse?"Pulse keys":scale?"Scale target":single?"Indicator key":"Meter keys"}
      <select value={choice} onChange={e=>(pulse?choosePulse:indicator?chooseKey:scale?chooseTarget:chooseMeter)(e.target.value)}>
        {single && <option value="">Choose a key…</option>}
        {(scale || pulse) && <option>Entire keyboard</option>}
        {(single ? [...keys.map(k=>k[0]), ...leds] : [...Object.keys(presets),"Light bar","All named keys"]).map(p=><option key={p}>{p}</option>)}
      </select>
    </label>
    {!!shared.length && <p className="shared">Overlaps {shared.map(l=>l.name).join(", ")}.
      {scale?" The scale starts below existing layers.":" The new layer starts above existing layers."}</p>}
    <div className="actions">
      {!existing && <button disabled={disabled} onClick={()=>submit({kind:"standalone"})}>Create signal</button>}
      <button className="primary" disabled={disabled || (target.kind==="selection" && !target.keys.length)}
        onClick={()=>submit(pulse?{kind:"signal-pulse",target}:indicator?{kind:"threshold-indicator",target}:scale?{kind:"color-scale",target,temperature:temperature && usePreset}:{kind:"meter",keys:named})}>
        {pulse?"Add pulse":indicator?"Add indicator":scale?"Add color scale":"Add meter"}</button>
    </div>
    {!existing && <p>Adding a layer also creates its signal.</p>}
  </div>;
}
