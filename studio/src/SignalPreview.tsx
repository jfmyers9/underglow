import { useEffect, useId, useState } from "react";
import type { Draft, Edit, Signal } from "./draft";
import { display, labels, override, type SourceReading } from "./signals";

function History({ sequence, value }: { sequence?: string; value: number | null }) {
  const trace = useId();
  const [points, setPoints] = useState<number[]>([]);
  useEffect(() => {
    setPoints(before => value === null ? [] : [...before.slice(-59), value]);
  }, [sequence, value]);
  const path = points.map((n, i) => (i === 0 ? "M" : "L") + (60 - points.length + i) * 10 + " " + (100 - n / 100)).join(" ");
  return <svg className="history" viewBox="0 0 590 100" preserveAspectRatio="none" aria-label="Recent live readings">
    <defs><linearGradient id={trace} x1="0" y1="0" x2="0" y2="1">
      <stop stopColor="#54e7c3" stopOpacity=".36"/><stop offset="1" stopColor="#54e7c3" stopOpacity=".02"/>
    </linearGradient></defs>
    {[0,25,50,75,100].map(y => <path key={y} d={"M0 "+y+" h590"} stroke="#34343d" strokeDasharray="4 5"/>)}
    {points.length > 0 && <>
      <path d={path + " V100 H" + (60-points.length)*10 + " Z"} fill={"url(#" + trace + ")"}/>
      <path d={path} stroke="#5adbb9" strokeWidth="2" fill="none" vectorEffect="non-scaling-stroke"/>
    </>}
  </svg>;
}

function Missing({id,edit,active}:{id:string; edit:(edit:Edit)=>void; active:boolean}) {
  return <button aria-pressed={active} title="Simulate an unavailable reading"
    onClick={()=>!active && edit({kind:"simulate-batch",inputs:[{id,value:{kind:"unavailable"}}]})}>Missing</button>;
}

export function SignalPreview({ draft, signal, sample, edit, generation, children }: {
  draft: Draft; signal: Signal; sample: SourceReading; edit: (edit: Edit) => void;
  generation: string | null; children?: React.ReactNode;
}) {
  const simulated = override(draft, signal.id);
  const live = simulated === undefined;
  const charging = signal.metric === "battery.charging";
  const value = live ? sample.value : simulated;
  const text = simulated===null ? "Missing" : display(signal.metric, value);
  const set = (value_bp: number | null) => edit({kind:"simulate", id:signal.id, value_bp});
  return <div className="monitor" data-simulated={!live}>
    <div className="line">
      <div><b>{signal.name}</b>{signal.name !== labels[signal.metric] && <small>{labels[signal.metric]}</small>}</div>
      <div className="modes" role="group" aria-label={signal.name + " input"}>
        <button aria-pressed={live} onClick={() => !live && set(null)}>Live</button>
        <button aria-pressed={simulated!=null} onClick={() => simulated==null && set(sample.value ?? (charging ? 10000 : 5000))}>Simulate</button>
        <Missing id={signal.id} edit={edit} active={simulated===null}/>
      </div>
    </div>
    <div className="measure">
      <div><output aria-label={signal.name}>{text}</output>
        <p>{live ? sample.status : "Simulated · preview only"}</p></div>
      {simulated===null ? <p>No reading in the preview.</p> : live && sample.battery && sample.value !== null ?
        <div className="power-reading">
          {sample.battery.level !== null && <div className="power-gauge" aria-hidden="true">
            <i style={{width: sample.battery.level / 100 + "%"}}/>
          </div>}
          <span>Live · {charging ? sample.battery.level === null ? "Capacity unavailable" : display("battery.level", sample.battery.level) + " remaining"
            : sample.battery.charging === null ? "Charging state unknown" : sample.battery.charging ? "Charging" : "Not charging"}</span>
        </div>
        : live ? sample.value !== null ?
        <History key={generation + ":" + signal.id + ":" + signal.metric} sequence={sample.sequence} value={value}/> :
        <p>Choose Simulate to test this signal.</p>
        : charging ? <div className="line">Charging
          <button role="switch" aria-label="Simulated charging" aria-checked={!!value}
            onClick={() => set(value ? 0 : 10000)}><i/></button></div>
        : <div className="simulation">
          <input aria-label={"Simulated " + signal.name} type="range" min="0" max="10000" value={simulated}
            aria-valuetext={text} onChange={e => set(e.currentTarget.valueAsNumber)}/>
          <div className="shortcuts">{[0,2500,5000,7500,9999,10000].map(bp =>
            <button key={bp} aria-pressed={bp===simulated} onClick={() => set(bp)}>{bp/100}%</button>)}</div>
        </div>}
    </div>
    {children}
  </div>;
}

import type { ApiSignal, CommandSignal } from "./draft";
import {simulationBounds,firstKey,nativeValue,nativeBounds,parseMilli,type ApiReading} from "./signals";

export function FieldPreview({draft,signal,sample,edit,normalized,keys}:{
  draft:Draft;signal:ApiSignal|CommandSignal;sample:ApiReading;edit:(edit:Edit)=>void;normalized?:number|null; keys?:number;
}) {
  const simulated=override(draft,signal.id);
  const live=simulated===undefined;
  const raw=live ? sample.value??null : simulated;
  const {unit}=signal;
  const {min,max}=simulationBounds(draft,signal);
  const show=(n:number|null)=>nativeValue(n,unit);
  const set=(value_milli:number|null)=>edit({kind:"simulate-field",id:signal.id,value_milli});
  const [typed,type]=useState<string>();
  useEffect(()=>{if(live)type(undefined);},[live]);
  const parsed=typed===undefined?undefined:parseMilli(typed);
  function apply(){
    if(parsed!==undefined){set(parsed);type(undefined);}
  }
  return <div className="monitor field-monitor" data-simulated={!live}>
    <div className="line"><div><b>{signal.name}</b><small>{"example" in signal?"Web API":"Command"}</small></div>
      <div className="modes" role="group" aria-label={signal.name+" input"}>
        <button disabled={"offline" in signal && !!signal.offline} aria-pressed={live} onClick={()=>{type(undefined);if(!live)set(null);}}>Live</button>
        <button aria-pressed={simulated!=null} onClick={()=>simulated==null && set(sample.value??Math.round((min+max)/2))}>Simulate</button>
        <Missing id={signal.id} edit={edit} active={simulated===null}/>
      </div>
    </div>
    <div className="measure">
      <div><output aria-label={signal.name}>{simulated===null?"Missing":show(raw)}</output>
        <p>{live?sample.status:"example" in signal && signal.example?"Example · test reading":"Simulated · preview only"}</p></div>
      {simulated===null ? <p>No reading in the preview.</p> : live ? <div className="source-reading"><div><i style={{width:raw==null?0:Math.min(100,Math.max(0,(raw-min)*100/(max-min)))+"%"}}/></div></div> :
        <div className="simulation">
          <input type="range" aria-label={"Simulated "+signal.name} min={min} max={max} step="1" value={Math.max(min,Math.min(max,simulated))}
            aria-valuetext={show(simulated)} onChange={e=>{type(undefined);set(e.currentTarget.valueAsNumber);}}/>
          <div className="shortcuts">
            <input aria-label="Simulation value" value={typed??String(simulated/1000)} aria-invalid={typed!==undefined && parsed===undefined}
              onChange={e=>type(e.target.value)} onBlur={apply}
              onKeyDown={e=>{if(e.key==="Enter")e.currentTarget.blur();if(e.key==="Escape")type(undefined);}}/>
            {Array.from(new Set([min,Math.round((min+max)/2),max])).map(n=>
              <button key={n} onClick={()=>{type(undefined);set(n);}}>{unit==="mm" && n===1000?"Try 1 mm":show(n)}</button>)}
          </div>
          {typed!==undefined && parsed===undefined && <p className="invalid">Enter a number with up to three decimals.</p>}
        </div>}
    </div>
    {keys && <>
      <div className="line scaled"><span>Normalized · {nativeBounds(signal)}</span>
        <b>{normalized==null?"—":normalized/100+"%"}</b></div>
      <p>First key at {show(firstKey(signal,keys))}{raw!==null && (raw<signal.min_milli || raw>signal.max_milli)?" · Outside range, fill clamped":""}</p>
    </>}
  </div>;
}
