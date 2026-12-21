import { useRef, useState } from "react";
import { hex, type ColorStop, type Edit } from "./draft";
import { insertion, limits, parseHex, position, reverseColors, simulationValue } from "./scale";
import { nativeValue, parseMilli, type Metric } from "./signals";

type Props = {
  id:string; signal:string; stops:ColorStop[]; unit:string; metric?:Metric;
  value:number|null; edit:(edit:Edit,group?:string)=>void;
};
type Patch = (index:number, patch:Partial<ColorStop>, group?:string)=>void;

export function StopRow({index,stops,patch,remove,unit,simulate,preview,threshold}:{
  index:number; stops:ColorStop[]; patch:Patch; remove:()=>void; unit:string;
  simulate?:()=>void; preview?:number; threshold?:boolean;
}) {
  const [typed,type] = useState<string>();
  const [color,tint] = useState<string>();
  const gesture = useRef("");
  const stop = stops[index];
  const label = (threshold?"Threshold ":"Stop ") + (index+1);
  const {min,max} = limits(stops,index);
  const value = typed===undefined ? stop.value_milli : parseMilli(typed);
  const rgb = color===undefined ? stop.color : parseHex(color);
  const invalid = value===undefined || value<min || value>max;
  const error = value===undefined ? "Use up to three decimals between −1 billion and 1 billion." :
    invalid ? "Values must increase. Use " + min/1000 + " to " + max/1000 + "." :
    !rgb ? "Use six hex digits, for example #22D3EE." : "";
  return <div className="stop-row">
    <div className="stop-inputs">
      <button className="try-stop" aria-label={"Simulate "+label} title={simulate?"Simulate "+nativeValue(stop.value_milli,unit):"Outside this signal’s simulation values"}
        disabled={!simulate} onClick={simulate}>▷</button>
      <input inputMode="decimal" aria-label={label+" value"} aria-invalid={invalid}
        value={typed??String((preview??stop.value_milli)/1000)} maxLength={24}
        onChange={e=>type(e.target.value)}
        onKeyDown={e=>{if(e.key==="Escape")type(undefined);if(e.key==="Enter"&&!invalid)e.currentTarget.blur();}}
        onBlur={()=>{
          if (invalid || typed===undefined) return;
          if (value!==stop.value_milli) patch(index,{value_milli:value});
          type(undefined);
        }}/>
      <span title={unit}>{unit}</span>
      <input aria-label={label+" color"} type="color" value={hex(stop.color)}
        onClick={()=>gesture.current=String(performance.now())}
        onChange={e=>{
          tint(undefined);
          patch(index,{color:parseHex(e.target.value)!},gesture.current || undefined);
        }}/>
      <input aria-label={label+" hex"} aria-invalid={!rgb} value={color??hex(stop.color)}
        spellCheck={false} maxLength={12} onChange={e=>tint(e.target.value)}
        onKeyDown={e=>{if(e.key==="Escape")tint(undefined);if(e.key==="Enter"&&rgb)e.currentTarget.blur();}}
        onBlur={()=>{
          if (!rgb || color===undefined) return;
          if (hex(rgb)!==hex(stop.color)) patch(index,{color:rgb});
          tint(undefined);
        }}/>
      <button aria-label={"Remove "+label} disabled={stops.length<=(threshold?1:2)} onClick={remove}>×</button>
    </div>
    {error && <p className="invalid" role="alert">{error} <button className="link"
      onClick={()=>{type(undefined);tint(undefined);}}>Reset</button></p>}
  </div>;
}

export function ScaleEditor({id,signal,stops,unit,metric,value,edit}:Props) {
  const [drag,setDrag] = useState<{index:number; start:number; value:number}>();
  const [active,highlight] = useState<number>();
  const keyGesture = useRef("");
  const after = insertion(stops);
  const update = (fn:(current:ColorStop[])=>ColorStop[],group?:string)=>edit({kind:"edit-stops",id,update:fn},group);
  const patch:Patch = (i,fields,group)=>update(rows=>rows.map((row,n)=>i===n?{...row,...fields}:row),group);
  const shown = stops.map((s,i)=>drag?.index===i?{...s,value_milli:drag.value}:s);
  const percent = (n:number)=>position(stops,n)+"%";
  const label = (n:number)=>nativeValue(n,unit);
  const span = stops[stops.length-1].value_milli-stops[0].value_milli;
  function simulate(n:number) {
    const sample = simulationValue(n,metric);
    if (sample===undefined) return;
    return ()=>edit(metric?{kind:"simulate",id:signal,value_bp:sample}:{kind:"simulate-field",id:signal,value_milli:sample});
  }
  return <div className="block scale-editor">
    <div className="line"><b>Color stops</b><button className="link" onClick={()=>update(reverseColors)}>Reverse</button></div>
    <div className="scale-ramp" style={{background:"linear-gradient(90deg,"+
      shown.map(s=>hex(s.color)+" "+percent(s.value_milli)).join(",")+")"}}>
      {value!=null && <i className="sample-marker" title={label(value)} style={{left:percent(value)}}/>}
      {shown.map(({value_milli:n,color},i)=>{
        const {min,max} = limits(stops,i);
        const clamp = (v:number)=>Math.max(min,Math.min(max,v));
        return <button className="stop-handle" key={i} role="slider" aria-label={"Stop "+(i+1)+" position"}
          aria-valuemin={min/1000} aria-valuemax={max/1000} aria-valuenow={n/1000} aria-valuetext={label(n)}
          style={{left:percent(n),background:hex(color)}} title={label(n)+" · "+hex(color)}
          onFocus={()=>highlight(i)} onBlur={()=>highlight(undefined)}
          onPointerDown={e=>{
            if(e.button!==0 || drag)return;
            e.currentTarget.focus();
            e.currentTarget.setPointerCapture(e.pointerId);
            setDrag({index:i,start:e.clientX,value:n});
          }}
          onPointerMove={e=>{
            if(drag?.index!==i || !e.currentTarget.hasPointerCapture(e.pointerId))return;
            const delta = (e.clientX-drag.start)/e.currentTarget.parentElement!.clientWidth;
            const quantum = metric ? 10 : 1;
            const next = stops[i].value_milli + Math.round(delta*span/quantum)*quantum;
            setDrag({...drag,value:clamp(next)});
          }}
          onPointerUp={()=>{
            if(drag?.index===i && n!==stops[i].value_milli) patch(i,{value_milli:n});
            setDrag(undefined);
          }}
          onPointerCancel={()=>setDrag(undefined)}
          onLostPointerCapture={()=>setDrag(undefined)}
          onKeyDown={e=>{
            if (e.key==="Escape") {setDrag(undefined);return;}
            const direction = ["ArrowRight","ArrowUp"].includes(e.key)?1:["ArrowLeft","ArrowDown"].includes(e.key)?-1:0;
            if (!direction || drag) return;
            e.preventDefault();
            const step = e.altKey?1:Math.max(1,Math.round(span/(e.shiftKey?10:100)));
            if (!e.repeat) keyGesture.current=String(performance.now());
            update(rows=>rows.map((row,index)=>index!==i ? row :
              {...row,value_milli:clamp(row.value_milli+direction*step)}),keyGesture.current);
          }}/>;
      })}
    </div>
    <div className="line scale-caption">
      <span>{active!==undefined && shown[active] ? "Stop "+(active+1) : "Current reading"}</span>
      <strong>{active!==undefined && shown[active] ? label(shown[active].value_milli) : nativeValue(value,unit)}</strong>
    </div>
    <div className="stop-rows" key={stops.length}>
      {stops.map((stop,i)=><StopRow key={i} stops={stops} index={i} unit={unit} patch={patch}
        preview={drag?.index===i?drag.value:undefined} simulate={simulate(stop.value_milli)}
        remove={()=>update(rows=>rows.filter((_,index)=>index!==i))}/>)}
    </div>
    <div className="line">
      <button disabled={after<0} onClick={()=>edit({kind:"layer",id,change:{kind:"insert-stop",after}})}>＋ Add stop</button>
      <span role="status">{stops.length} / 8 stops</span>
    </div>
    <p>{after<0 && stops.length<8?"Increase the gap between values to add another stop.":
      "Drag a stop or type its value. Select ▷ to simulate it."}</p>
  </div>;
}
