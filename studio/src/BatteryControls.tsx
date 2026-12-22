import { useRef, useState } from "react";
import { hex, type Draft, type Layer, type useDraft } from "./draft";
import { parseHex } from "./scale";
import { statusTarget } from "./batteryGroup";
import type { BatteryGroup } from "./groups";
import { batteryBounds, numericValue } from "./thresholdLinks";
import { conditionInputs } from "./conditions";

type Edit = ReturnType<typeof useDraft>["edit"];

function color(layer:Layer) {
  const view=layer.visualization;
  if (view?.kind==="color-scale") return hex(view.stops[0].color);
  if (view?.kind==="signal-pulse") return hex(view.pulse.color);
}

// Group recognition, pending limit edits and the saved group all describe the
// same roles. This legend never substitutes factory colors for customized ones.
export function Intervals({draft,group,critical,warning}:{
  draft:Pick<Draft,"layers">; group:BatteryGroup; critical:number; warning:number;
}) {
  const c=critical/1000,w=warning/1000;
  const roles=[
    ["critical","Below "+c+"%"],
    ["low",c+"% to below "+w+"%"],
    ["charging","Charging"],
  ] as const;
  return <div className="battery-intervals">
    {roles.map(([role,range])=>{
      const layer=draft.layers.find(l=>l.id===group.members[role])!;
      const rgb=color(layer);
      return <div key={role}>
        <i style={{background:rgb}}/><span>{range} · {layer.name}{!layer.enabled && " (off)"}</span>
        <code>{rgb}</code>
      </div>;
    })}
    <small>Off charge at {w}% or above, or without battery data, layers below show through.</small>
  </div>;
}

export function BatteryReview({draft,ids}:{draft:Draft; ids:string[]}) {
  const [low,critical,charging]=ids;
  const group:BatteryGroup={kind:"battery-status",id:"",name:"",members:{low,critical,charging}};
  const bounds=batteryBounds(group,draft)!;
  const layer=draft.layers.find(l=>l.id===low)!;
  const pulse=draft.layers.find(l=>l.id===charging)!.visualization;
  return <div className="battery-recognition">
    <b>Battery status · {statusTarget(layer)}</b>
    <Intervals draft={draft} group={group} {...bounds}/>
    {pulse?.kind==="signal-pulse" && <small>Pulse · {pulse.pulse.period_at_min_ms/1000} s at 0%,
      {" "}{pulse.pulse.period_at_max_ms/1000} s at 100%</small>}
    <small>Keep all three layers, their settings and signal bindings.</small>
  </div>;
}

export function BatteryLimits({draft,group,edit,close}:{
  draft:Draft; group:BatteryGroup; edit:Edit; close?:()=>void;
}) {
  const bounds=batteryBounds(group,draft)!;
  const level=conditionInputs(draft).find(input=>input.id===bounds.signal);
  const [fields,setFields]=useState<{critical:string;warning:string;generation:string}>();
  const [pending,setPending]=useState(false);
  const values=fields??{critical:String(bounds.critical/1000),warning:String(bounds.warning/1000),generation:draft.generation};
  const critical=numericValue(level,values.critical);
  const warning=numericValue(level,values.warning);
  const valid=critical!==undefined && warning!==undefined && critical>0 && critical<warning;
  const stale=values.generation!==draft.generation;
  const changed=critical!==bounds.critical || warning!==bounds.warning;
  async function apply() {
    if (!valid || stale || pending || !changed) return;
    setPending(true);
    const saved=await edit({kind:"edit-battery-status",id:group.id,critical_milli:critical,warning_milli:warning},
      undefined,values.generation);
    setPending(false);
    if (saved) {setFields(undefined); close?.();}
  }
  return <form className="block battery-limits" onSubmit={e=>{e.preventDefault();void apply();}}>
    {!close && <b>Battery cutoffs</b>}
    <div className="threshold-values">{(["critical","warning"] as const).map(key=>{
      const label=key==="critical"?"Critical below":"Warning below";
      return <label key={key}>{label}
        <span className="suffix"><input aria-label={label} inputMode="decimal" maxLength={8}
          aria-invalid={!valid} value={values[key]} disabled={pending}
          onChange={e=>setFields({...values,[key]:e.currentTarget.value})}/><span>%</span></span>
      </label>;
    })}</div>
    {valid ? <Intervals draft={draft} group={group} critical={critical} warning={warning}/> :
      <p role="alert">Use 0 &lt; critical &lt; warning ≤ 100% with up to two decimal places.</p>}
    {stale && !pending && <p role="alert">The draft changed. Cancel and review the cutoffs again.</p>}
    {(fields || close) && <div className="group-actions">
      <button type="button" disabled={pending} onClick={()=>close?close():setFields(undefined)}>Cancel</button>
      <button className="primary" disabled={!valid || !changed || stale || pending}>Apply cutoffs</button>
    </div>}
  </form>;
}

function WarningColor({layer,role,edit}:{layer:Layer;role:string;edit:Edit}) {
  const rgb=color(layer)!;
  const [invalid,setInvalid]=useState(false);
  const gesture=useRef<string|undefined>(undefined);
  function change(text:string,token?:string) {
    const next=parseHex(text);
    setInvalid(!next);
    if (next && hex(next)!==rgb) void edit({kind:"edit-stops",id:layer.id,
      update:stops=>stops.map(stop=>({...stop,color:next}))},token);
  }
  return <div>
    <div className="warning-color">
      <input type="color" aria-label={role+" color"} value={rgb}
        onClick={()=>gesture.current=String(performance.now())}
        onChange={e=>change(e.currentTarget.value,gesture.current)}/>
      <span>{role}</span>
      <input key={rgb} aria-label={role+" hex"} defaultValue={rgb} maxLength={7}
        aria-invalid={invalid} onBlur={e=>change(e.currentTarget.value)}
        onKeyDown={e=>{
          if (e.key==="Escape") e.currentTarget.value=rgb;
          if (e.key==="Enter" || e.key==="Escape") e.currentTarget.blur();
        }}/>
    </div>
    {invalid && <small role="alert">Enter a six-digit hex color.</small>}
  </div>;
}

export function BatteryStyles({group,layers,edit,select}:{
  group:BatteryGroup; layers:Layer[]; edit:Edit; select:(id:string)=>void;
}) {
  const layer=(id:string)=>layers.find(l=>l.id===id)!;
  const pulse=layer(group.members.charging).visualization;
  return <div className="block">
    <b>Warning colors</b>
    <WarningColor role="Critical" layer={layer(group.members.critical)} edit={edit}/>
    <WarningColor role="Low" layer={layer(group.members.low)} edit={edit}/>
    {pulse?.kind==="signal-pulse" && <button className="member-detail" onClick={()=>select(group.members.charging)}>
      <span>Edit charging pulse<small>{hex(pulse.pulse.color)} · {pulse.pulse.period_at_min_ms/1000} s → {pulse.pulse.period_at_max_ms/1000} s</small></span>
    </button>}
  </div>;
}
