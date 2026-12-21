import { useRef, useState } from "react";
import { hex, type Edit, type Threshold } from "./draft";
import { StopRow } from "./ScaleEditor";
import { parseHex, simulationValue } from "./scale";
import { nativeValue, parseMilli, type Metric } from "./signals";
import { addBand } from "./threshold";

type Props = {
  id:string; signal:string; threshold:Threshold; unit:string; metric?:Metric;
  band:number|null; edit:(edit:Edit,group?:string)=>void;
};

export function ThresholdEditor({id,signal,threshold,unit,metric,band,edit}:Props) {
  const [text,type] = useState<string>();
  const gesture = useRef("");
  const {bands,deadband_milli:margin,idle_color:idle} = threshold;
  const input = text===undefined ? margin : parseMilli(text);
  const invalid = input===undefined || input<0;
  const update = (fn:(current:Threshold)=>Threshold,group?:string)=>edit({kind:"edit-threshold",id,update:fn},group);
  function simulate(value:number) {
    const sample = simulationValue(value,metric);
    if (sample===undefined) return;
    return ()=>edit(metric?{kind:"simulate",id:signal,value_bp:sample}:{kind:"simulate-field",id:signal,value_milli:sample});
  }
  const exit = bands[0].value_milli-margin;
  const below = simulate(metric==="battery.charging" ? 0 : metric ? Math.ceil(exit/10)*10-10 : exit-1);
  return <div className="block scale-editor threshold-editor">
    <div className="line"><b>Thresholds</b><span>At or above · {bands.length} / 8</span></div>
    <div className="stop-rows" key={bands.length}>
      {bands.map(({value_milli},i)=><div key={i} className={"threshold-row"+(i===band?" current":"")}>
        <StopRow threshold index={i} stops={bands} unit={unit} simulate={simulate(value_milli)}
          patch={(index,fields,group)=>update(t=>({...t,bands:t.bands.map((b,n)=>index===n?{...b,...fields}:b)}),group)}
          remove={()=>update(t=>({...t,bands:t.bands.filter((_,n)=>n!==i)}))}/>
      </div>)}
    </div>
    <button disabled={!addBand(bands,metric)} onClick={()=>update(t=>({...t,bands:addBand(t.bands,metric)??t.bands}))}>
      ＋ Add threshold
    </button>
    <p>Select ▷ to simulate a boundary. The highest matching threshold wins.</p>
    <div className="line"><b>Below {nativeValue(bands[0].value_milli,unit)}</b>
      {below && exit>-1_000_000_000_000 && (!metric || exit>0) &&
        <button className="link" onClick={below}>Simulate idle</button>}
    </div>
    <div className="line">
      <select aria-label="Idle state" value={idle?"color":"transparent"}
        onChange={e=>{
          const idle_color = e.target.value==="color"?[34,197,94] as [number,number,number]:undefined;
          update(t=>({...t,idle_color}));
        }}>
        <option value="transparent">Transparent</option><option value="color">Solid color</option>
      </select>
      {idle && <input className="idle-color" type="color" aria-label="Idle color" value={hex(idle)}
        onClick={()=>gesture.current=String(performance.now())}
        onChange={e=>{
          const idle_color = parseHex(e.target.value);
          update(t=>({...t,idle_color}),gesture.current || undefined);
        }}/>}
    </div>
    <label className="margin">Exit margin {unit && "("+unit+")"}
      <input inputMode="decimal" maxLength={24} aria-invalid={invalid} value={text??String(margin/1000)}
        onChange={e=>type(e.target.value)}
        onKeyDown={e=>{if(e.key==="Escape")type(undefined);if(e.key==="Enter"&&!invalid)e.currentTarget.blur();}}
        onBlur={()=>{
          if(invalid)return;
          if(input!==margin)update(t=>({...t,deadband_milli:input}));
          type(undefined);
        }}/>
    </label>
    {invalid ? <p role="alert" className="invalid">Enter zero or a positive value with up to three decimals.</p> :
      <p>{margin ? "The first alert clears below "+nativeValue(exit,unit)+"."
        : "Set a margin to prevent flicker when a reading falls just below a threshold."} Missing data always shows the layer beneath.</p>}
  </div>;
}
