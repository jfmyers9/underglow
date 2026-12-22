import { useRef, useState } from "react";
import { hex, type Edit, type FieldSettings, type Signal, type SignalPulse } from "./draft";
import { parseHex } from "./scale";
import { nativeValue } from "./signals";

type Props = {
  id:string; pulse:SignalPulse; signal?:Signal; field?:FieldSettings;
  edit:(edit:Edit, group?:string)=>void;
};

export function PulseEditor({id,pulse,signal,field,edit}:Props) {
  const gesture = useRef<string | undefined>(undefined);
  const [invalid,setInvalid] = useState(false);
  const begin = () => { gesture.current = String(performance.now()); };
  const end = () => { gesture.current = undefined; };
  const update = (update:Partial<SignalPulse>, group?:string) => edit({kind:"edit-pulse",id,update},group);
  function color(text:string, group?:string) {
    const rgb = parseHex(text);
    setInvalid(!rgb);
    if (rgb && hex(rgb)!==hex(pulse.color)) update({color:rgb},group);
  }
  function endpoint(high:boolean) {
    if (field) return nativeValue(high?field.max_milli:field.min_milli,field.unit);
    if (!signal) return high?"maximum":"minimum";
    if (signal.metric==="battery.charging") return high?"On":"Off";
    return (high?signal.max_bp:signal.min_bp)/100+"%";
  }
  function slider(key:Exclude<keyof SignalPulse,"color">,label:string,min:number,max:number,period=false) {
    const value = pulse[key];
    const text = period ? value/1000+" s" : Math.round(value/255*100)+"%";
    return <div>
      <div className="line"><label htmlFor={key}>{label}</label><output>{text}</output></div>
      <input id={key} type="range" min={min} max={max} step={period?100:1} value={value} aria-valuetext={text}
        onPointerDown={begin} onPointerUp={end} onPointerCancel={end} onBlur={end}
        onChange={e=>update({[key]:e.currentTarget.valueAsNumber},gesture.current)}/>
    </div>;
  }
  return <div className="block pulse-editor">
    <b>Pulse color</b>
    <div className="pulse-color">
      <input type="color" aria-label="Pulse color" value={hex(pulse.color)} onClick={begin}
        onChange={e=>color(e.currentTarget.value,gesture.current)}/>
      <input aria-label="Pulse hex" key={hex(pulse.color)} defaultValue={hex(pulse.color)} maxLength={7}
        aria-invalid={invalid} onBlur={e=>color(e.currentTarget.value)}
        onKeyDown={e=>{
          if(e.key==="Escape") e.currentTarget.value=hex(pulse.color);
          if(e.key==="Enter" || e.key==="Escape") e.currentTarget.blur();
        }}/>
    </div>
    {invalid && <p className="invalid" role="alert">Enter a six-digit color like #34D399.</p>}
    <b>Seconds per breath</b>
    {slider("period_at_min_ms","At "+endpoint(false),1000,30000,true)}
    {slider("period_at_max_ms","At "+endpoint(true),1000,30000,true)}
    <p>Shorter cycles breathe faster. Set both ends equal for a constant speed.</p>
    {slider("low_brightness","Low brightness",0,pulse.high_brightness-1)}
    {slider("high_brightness","High brightness",pulse.low_brightness+1,255)}
  </div>;
}
