import { affectedControls, memberEdit } from "./thresholdLinks";
import { parentOf, type LayerGroup } from "./groups";
import { PulseEditor } from "./PulseEditor";
import { useRef, useState } from "react";
import { ThresholdEditor } from "./ThresholdEditor";
import { ScaleEditor } from "./ScaleEditor";
import { UnitReview } from "./VisualizationPicker";
import { parseHex, needsUnitReview, usesAbsoluteValues, coverage, covers, overlaps, signalUnit } from "./scale";
import { canMatch, conditionInputs } from "./conditions";
import { ShowWhen } from "./ShowWhen";
import { presets, layerInputs, labels, metrics, range } from "./signals";
import { visualizationNames, hex, ramp, type Change, type Draft, type Edit, type Layer, type RGB, type Signal, type Stops } from "./draft";

export function Field({ name, value, commit }: { name: string; value: string; commit: (value: string) => void }) {
  return <input aria-label={name} key={value} defaultValue={value} maxLength={128}
    onKeyDown={e => {
      if (e.key === "Escape") { e.currentTarget.value = value; e.currentTarget.blur(); }
      if (e.key === "Enter") e.currentTarget.blur();
    }}
    onBlur={e => {
      const next = e.currentTarget.value.trim();
      e.currentTarget.value = value;
      if (next !== value) commit(next);
    }}/>;
}

export function RangeFields({ fields, update, initial, save }: {
  fields: string[]; update: (fields: string[]) => void; initial: string[]; save?: () => void;
}) {
  const valid = !!range(fields);
  return <div className="range-edit">
    <div className="pair" onBlur={event => {
      if (!event.currentTarget.contains(event.relatedTarget)) save?.();
    }}>
      {["Minimum", "Maximum"].map((label, i) => <label key={i}>{label}
        <span className="suffix">
          <input inputMode="decimal" value={fields[i]} aria-label={label + " percentage"} aria-invalid={!valid}
            onChange={e => update(i === 0 ? [e.target.value, fields[1]] : [fields[0], e.target.value])}
            onKeyDown={e => {
              if (e.key === "Escape") update(initial);
              if (e.key === "Enter") e.currentTarget.blur();
            }}/>
          <span>%</span>
        </span></label>)}
    </div>
    {!valid && <p className="invalid" role="alert">Use 0–100% with up to two decimals. Minimum must be lower than maximum.
      <button onClick={() => update(initial)}>Reset range</button></p>}
  </div>;
}

export function SignalFields({ draft, signal, edit, pickMetric, onValidity }: {
  draft: Draft; signal: Signal; edit: (edit: Edit) => void; pickMetric?: boolean; onValidity?: (valid: boolean) => void;
}) {
  const initial = [signal.min_bp / 100, signal.max_bp / 100].map(String);
  const [fields, setFields] = useState(initial);
  const linked = draft.layers.filter(l => layerInputs(l).includes(signal.id));
  const [review,setReview] = useState<Signal["metric"]>();
  const scales = linked.filter(l=>needsUnitReview(l, signal.id));
  const changesFor = (metric:Signal["metric"])=>metric==="battery.charging"?{metric,min_bp:0,max_bp:10000}:{metric};
  const update = (changes: Partial<Omit<Signal, "id">>) => edit({ kind: "signal", id: signal.id, changes });
  return <>
    {linked.length > 1 && <p className="shared">Changes affect {linked.length} layers · {linked.map(l => l.name).join(", ")}</p>}
    {pickMetric && <label>System reading<select value={signal.metric} onChange={e => {
      const metric = e.currentTarget.value as Signal["metric"];
      const confirm = !!scales.length && (metric==="battery.charging") !== (signal.metric==="battery.charging");
      onValidity?.(!confirm);
      setReview(confirm?metric:undefined);
      if (!confirm) update(changesFor(metric));
    }}>{metrics.map(m => <option key={m} value={m}>{labels[m]}</option>)}</select></label>}
    {review && <UnitReview from={signalUnit(draft,signal.id)} to={review==="battery.charging"?"charging":"%"}
      layers={scales} cancel={()=>{setReview(undefined);onValidity?.(true);}}
      choose={policy=>{
        edit({kind:"signal",id:signal.id,changes:changesFor(review),policy});
        setReview(undefined);onValidity?.(true);
      }}/>}
    <label>Signal name<Field name="Signal name" value={signal.name} commit={name => update({ name })}/></label>
    {signal.metric === "battery.charging" ? <p>Charging has a fixed on/off range.</p> :
      <RangeFields fields={fields} update={next => {
        setFields(next);
        onValidity?.(!!range(next));
      }} initial={initial} save={() => {
        const values = range(fields);
        if (values && (values.min_bp !== signal.min_bp || values.max_bp !== signal.max_bp)) update(values);
      }}/>}
  </>;
}

export const fieldKey = (s: Signal) => [s.id, s.metric, s.min_bp, s.max_bp].join(":");

const palettes: Record<string, Stops> = {
  "Traffic": [[45,212,191],[250,189,62],[246,79,97]],
  "Aurora": [[29,220,247],[105,106,255],[244,105,255]],
  "Ember": [[255,228,133],[255,114,53],[225,35,83]],
  "Lagoon": [[62,92,250],[24,199,231],[160,255,180]],
};

function Gradient({ colors, apply }: { colors: Stops; apply: (colors: Stops, group?: string) => void }) {
  const [error, setError] = useState("");
  const gesture = useRef("");
  function setStop(index: number, color: string, group?: string) {
    const value = color.replace(/^#/, "");
    if (!/^[0-9a-fA-F]{6}$/.test(value)) { setError("Enter a six-digit hex color, such as #2DD4BF."); return; }
    setError("");
    const next: Stops = [...colors];
    next[index] = [0,2,4].map(i => parseInt(value.slice(i,i+2),16)) as RGB;
    apply(next, group);
  }
  return <>
    <div className="line"><b>Gradient</b><button className="link" onClick={() => apply([colors[2], colors[1], colors[0]])}>Reverse</button></div>
    <div className="gradient" style={{ background: ramp(colors) }}/>
    <div className="stops">
      {["Low","Mid","High"].map((label, i) => <div key={label}>
        <label>{label}<input aria-label={label + " color"} type="color" value={hex(colors[i])}
          onClick={() => gesture.current = String(performance.now())}
          onChange={e => setStop(i, e.target.value, gesture.current || undefined)}/></label>
        <Field name={label + " hex"} value={hex(colors[i])} commit={value => setStop(i, value)}/>
      </div>)}
    </div>
    {error && <p className="invalid" role="alert">{error}</p>}
    <div className="palettes">
      {Object.entries(palettes).map(([name, stops]) => <button key={name} title={name}
        aria-label={name + " gradient"} onClick={() => {setError(""); apply(stops);}}>
        <i style={{ background: ramp(stops) }}/></button>)}
    </div>
  </>;
}

export function SolidInspector({layer, color, edit}: {
  layer: Layer; color: RGB; edit: (edit:Edit, group?:string)=>void;
}) {
  const gesture = useRef<string | undefined>(undefined);
  const [invalid,setInvalid] = useState(false);
  const change = (change:Change, group?:string) => edit({kind:"layer", id:layer.id, change},group);
  function apply(text:string, group?:string) {
    const value = parseHex(text);
    setInvalid(!value);
    if (value) change({kind:"set-solid",color:value},group);
  }
  return <aside className="inspector">
    <div className="block">
      <div className="line"><b>Solid color</b>
        <button role="switch" aria-label="Enable layer" aria-checked={layer.enabled}
          onClick={()=>change({kind:"enable",enabled:!layer.enabled})}><i/></button>
      </div>
      <Field name="Layer name" value={layer.name} commit={name=>change({kind:"name",name})}/>
      <div className="line"><b>Target</b><span>{coverage(layer.target!)}</span></div>
    </div>
    <div className="block">
      <label>Color<input aria-label="Solid color" type="color" value={hex(color)}
        onClick={()=>gesture.current=String(performance.now())}
        onChange={e=>apply(e.target.value,gesture.current)}/></label>
      <Field name="Solid hex" value={hex(color)} commit={value=>apply(value)}/>
      {invalid && <p role="alert">Enter a six-digit hex color.</p>}
    </div>
    <div className="block">
      <label>Layer brightness · {Math.round(layer.brightness/255*100)}%
        <input type="range" min="0" max="255" value={layer.brightness}
          onPointerDown={()=>gesture.current=String(performance.now())} onPointerUp={()=>gesture.current=undefined}
          onChange={e=>change({kind:"brightness",brightness:e.currentTarget.valueAsNumber},gesture.current)}/></label>
    </div>
    <div className="block"><button className="link remove" onClick={()=>change({kind:"remove"})}>Remove layer</button></div>
  </aside>;
}

export function Inspector({ draft, layer, edit, sources, namedKeys, value, band, visibility, parent, selectGroup }: {
  parent?:LayerGroup; selectGroup:(id:string)=>void;
  visibility: Pick<React.ComponentProps<typeof ShowWhen>, "open" | "inspect" | "result" | "openThreshold">;
  band:number|null;
  value:number|null;
  namedKeys: string[];
  draft: Draft; layer: Layer; edit: (edit: Edit, group?: string, reviewed?:string) => void; sources: (newSignal: boolean) => void;
}) {
  const gesture = useRef<string | undefined>(undefined);
  const [relink, setRelink] = useState("");
  const locked = parent?.kind==="battery-status";
  const linked = affectedControls(parent,layer);
  const [removing,setRemoving] = useState<string>();
  const view = layer.visualization!;
  const signal = draft.signals.find(s => s.id === view.signal);
  const fields = [...draft.api_signals, ...draft.command_signals];
  const field = fields.find(s => s.id === view.signal);
  const whole = layer.target?.kind === "whole";
  const unit = (id:string)=>signalUnit(draft,id);
  const index = draft.layers.indexOf(layer);
  const inputs = conditionInputs(draft);
  const shared = (l:Layer) => canMatch(inputs,layer.show_when,l.show_when);
  const hidden = draft.layers.slice(index+1).filter(l=>covers(layer,l) && shared(l));
  const above = draft.layers.slice(0,index).filter(l=>covers(l,layer) && shared(l));
  const overlap = draft.layers.filter(l=>l!==layer && overlaps(layer.target!,l) && shared(l));
  function change(change: Change, group?: string) { edit({ kind: "layer", id: layer.id, change }, group); }
  function bind(id: string) {
    setRelink("");
    if (!id) return sources(true);
    if (usesAbsoluteValues(view) && unit(id) !== unit(view.signal)) return setRelink(id);
    change({kind:"bind", signal:id});
  }
  return <aside className="inspector">
    <div className="block">
      <div className="line"><b>{visualizationNames[view.kind]}</b>
        <button role="switch" aria-label="Enable layer" aria-checked={layer.enabled}
          onClick={() => change({ kind:"enable", enabled: !layer.enabled })}><i/></button>
      </div>
      {parent && <button className="link" onClick={()=>selectGroup(parent.id)}>↑ {parent.name}</button>}
      <Field name="Layer name" value={layer.name} commit={name => change({ kind:"name", name })}/>
    </div>
    <ShowWhen draft={draft} layer={layer} {...visibility}/>
    {locked && <div className="block"><b>Battery status member</b>
      <p>Select the group to change its target or shared cutoffs.</p>
    </div>}
    {view.kind==="signal-pulse" && <PulseEditor key={view.signal} id={layer.id}
      pulse={view.pulse} signal={signal} field={field} edit={edit}/>}
    {view.kind==="threshold-indicator" && <ThresholdEditor key={view.signal} id={layer.id} signal={view.signal}
      unit={field?.unit??"%"} metric={signal?.metric} threshold={view.threshold} band={band} edit={edit}/>}
    {!locked && view.kind==="color-scale" && <ScaleEditor key={view.signal} id={layer.id} signal={view.signal}
      unit={field?.unit??"%"} metric={signal?.metric} stops={view.stops} value={value} edit={edit}/>}
    <div className="block">
      <div className="line"><b>Signal</b><button className="link" onClick={() => sources(false)}>Sources</button></div>
      <select disabled={locked} aria-label="Linked signal" value={view.signal} onChange={e => bind(e.currentTarget.value)}>
        {draft.signals.map(s => <option key={s.id} value={s.id}>{s.name}{s.name !== labels[s.metric] && " · " + labels[s.metric]}</option>)}
        {draft.api_signals.map(s=><option key={s.id} value={s.id}>{s.name} · Web API</option>)}
        {draft.command_signals.map(s=><option key={s.id} value={s.id}>{s.name} · Command</option>)}
        <option value="">＋ New signal…</option>
      </select>
      {relink && usesAbsoluteValues(view) && <UnitReview from={unit(view.signal)} to={unit(relink)}
        layers={[layer]} cancel={()=>setRelink("")} choose={policy=>{
          change({kind:policy==="keep"?"bind-keeping-stops":"bind-resetting-stops",signal:relink});
          setRelink("");
        }}/>}
      {!locked && signal && <SignalFields key={fieldKey(signal)} draft={draft} signal={signal} edit={edit}/>}
      {field && <EditFieldSignal key={field.id} signal={field} draft={draft} edit={edit}/>}
    </div>
    <div className="block">
      <div className="line"><b>Target</b><span>{coverage(layer.target!)}</span></div>
      {!locked && view.kind!=="gradient-meter" && (whole ? <>
        <p>Editing named keys excludes unnamed keyboard positions.</p>
        <button onClick={()=>change({kind:"set-target",target:{kind:"selection",keys:namedKeys}})}>Edit named keys</button>
        <button onClick={()=>change({kind:"set-target",target:{kind:"selection",keys:["LightBar"]}})}>Light bar</button>
      </> : <button onClick={()=>change({kind:"set-target",target:{kind:"whole"}})}>Entire keyboard</button>)}
      {!!overlap.length && <p>Overlaps {overlap.map(l=>l.name).join(", ")}</p>}
      {!!hidden.length && <div className="shared">
        <p>This layer hides {hidden.map(l=>l.name).join(", ")} when active.</p>
        {!parent && <button onClick={()=>change({kind:"move-to-bottom"})}>Move to bottom</button>}
      </div>}
      {above.map(l=><div key={l.id} className="shared">
        <p>{l.name} covers this layer when active.</p>
        {!parentOf(draft,l.id) && <button onClick={()=>edit({kind:"layer",id:l.id,change:{kind:"move-to-bottom"}})}>Move {l.name} to bottom</button>}
      </div>)}
    </div>
    {!locked && <>
    <div className="block">
      {view.kind!=="signal-pulse" && <button onClick={()=>change({kind:"convert",visualization:"signal-pulse"})}>
        Convert to signal pulse</button>}
      {view.kind!=="threshold-indicator" && <button onClick={()=>change({kind:"convert",visualization:"threshold-indicator"})}>
        Convert to threshold indicator</button>}
      {view.kind === "gradient-meter" ? <>
        <Gradient colors={view.colors} apply={(colors, group) => change({ kind:"colors", colors }, group)}/>
        <button onClick={()=>change({kind:"convert",visualization:"color-scale"})}>Convert to color scale</button>
        <button className="link" onClick={()=>change({kind:"convert",visualization:"color-scale",target:{kind:"whole"}})}>
          Convert and cover entire keyboard</button>
      </> : <>
        {view.kind!=="color-scale" ? <>
          <p>Converting replaces the {view.kind==="signal-pulse"?"pulse settings":"thresholds"} with default colors.</p>
          <button onClick={()=>change({kind:"convert",visualization:"color-scale"})}>Convert to color scale</button>
        </> : <p>A meter keeps three colors sampled across the signal range.{whole && " Only named keys will be included."}</p>}
        <button onClick={()=>change({kind:"convert",visualization:"gradient-meter",
          target:whole ? {kind:"selection", keys:presets["F1–F12"]} : undefined})}>
          {whole ? "Convert to F1–F12 meter" : "Convert to gradient meter"}
        </button>
        {whole && <button onClick={()=>change({kind:"convert",visualization:"gradient-meter",
          target:{kind:"selection",keys:namedKeys}})}>Convert to all named keys meter</button>}
      </>}
    </div>
    <div className="block">
      <div className="line"><label htmlFor="layer-brightness"><b>Layer brightness</b></label>
        <output>{Math.round(layer.brightness / 255 * 100)}%</output></div>
      <input id="layer-brightness" type="range" min="0" max="255" value={layer.brightness}
        onPointerDown={() => gesture.current = String(performance.now())}
        onPointerUp={() => gesture.current = undefined}
        onChange={e => change({kind:"brightness", brightness:e.currentTarget.valueAsNumber}, gesture.current)}/>
    </div>
    </>}
    <div className="block">
      {removing ? <>
        <p>Remove {layer.name}? {parent?.kind==="custom" && parent.members.length===2 &&
          "The remaining layer will be ungrouped."} Signals stay in this setup.</p>
        {locked && <p>Convert Battery status to a custom group and remove this role. The remaining layers keep their rules.</p>}
        {!!linked.length && <p>Also unlink {linked.map(p=>p.name).join(", ")}. Other conditions keep their values.</p>}
        <button onClick={()=>setRemoving(undefined)}>Cancel</button>
        <button className="remove" onClick={()=>edit(memberEdit(parent,layer,{kind:"remove"}),undefined,removing)}>Confirm removal</button>
      </> : <button className="link remove" onClick={() => parent ? setRemoving(draft.generation) : change({kind:"remove"})}>Remove layer</button>}
    </div>
  </aside>;
}

import type {ApiSignal,CommandSignal,FieldSettings} from "./draft";
import {nativeRange} from "./signals";

export function NativeFields({initial,change,commit}:{
  initial:FieldSettings; change?:(settings:FieldSettings|undefined)=>void; commit?:(settings:FieldSettings)=>void;
}) {
  const [values,set]=useState({name:initial.name,unit:initial.unit,min:String(initial.min_milli/1000),max:String(initial.max_milli/1000)});
  const settings=(v:typeof values)=>{
    const bounds=nativeRange([v.min,v.max]);
    const unit=v.unit.trim(),name=v.name.trim();
    if(bounds && name && new TextEncoder().encode(name).length<=128 && new TextEncoder().encode(unit).length<=32)
      return {name,unit,...bounds};
  };
  function input(key:keyof typeof values,label:string) {
    return <label>{label}<input aria-label={label} aria-invalid={!settings(values)} value={values[key]} maxLength={key==="name"?128:32}
      onKeyDown={e=>{if(e.key==="Enter")e.currentTarget.blur();}}
      onChange={e=>{
        const next={...values,[key]:e.target.value};
        set(next);change?.(settings(next));
      }}/></label>;
  }
  const valid=settings(values);
  return <div className="native-fields" onBlur={()=>{
    if(valid && (Object.keys(valid) as (keyof FieldSettings)[]).some(k=>valid[k]!==initial[k]))commit?.(valid);
  }}>
    {input("name","Signal name")}{input("unit","Display unit")}
    <p>Changing the label keeps the original measurement.</p>
    <div className="pair">{input("min","Minimum")}{input("max","Maximum")}</div>
    {!valid && <p role="alert" className="invalid">{nativeRange([values.min,values.max])?
      "Enter a name and a unit label of up to 32 bytes. The unit can be blank.":
      "Use up to three decimals between −1 billion and 1 billion. Minimum must be lower than maximum."}</p>}
  </div>;
}

export function EditFieldSignal({signal,draft,edit,change}:{
  signal:ApiSignal|CommandSignal;draft:Draft;edit:(e:Edit)=>void;change?:(valid:boolean)=>void;
}) {
  const linked=draft.layers.filter(l=>layerInputs(l).includes(signal.id));
  const [pending, review] = useState<FieldSettings>();
  const [reset, resetFields] = useState(0);
  const scales = linked.filter(l=>needsUnitReview(l, signal.id));
  return <>
    {linked.length>1 && <p className="shared">Changes affect {linked.map(l=>l.name).join(", ")}</p>}
    <NativeFields key={JSON.stringify([signal.id,signal.key,reset])} initial={signal} change={v=>{review(undefined);change?.(!!v);}}
      commit={settings=>{
        if (scales.length && settings.unit !== signal.unit) {
          change?.(false);
          review(settings);
        } else edit({kind:"update-field",id:signal.id,settings});
      }}/>
    {pending && <UnitReview from={signal.unit} to={pending.unit} layers={scales}
      choose={policy=>{
        edit({kind:"update-field",id:signal.id,settings:pending,policy});
        review(undefined);change?.(true);
      }} cancel={()=>{review(undefined);resetFields(n=>n+1);change?.(true);}}/>}
  </>;
}
