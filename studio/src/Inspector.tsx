import { useRef, useState } from "react";
import { hex, ramp, type Change, type Draft, type Edit, type Layer, type RGB, type Signal, type Stops } from "./draft";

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

function Range({ signal, save }: { signal: Signal; save: (min_bp: number, max_bp: number) => void }) {
  const initial = [signal.min_bp / 100, signal.max_bp / 100].map(String);
  const [fields, setFields] = useState(initial);
  const [min, max] = fields.map(v => Math.round(Number(v) * 100));
  const valid = fields.every(v => /^([0-9]+(\.[0-9]{0,2})?|\.[0-9]{1,2})$/.test(v)) && min < max && max <= 10000;
  const changed = min !== signal.min_bp || max !== signal.max_bp;
  return <div className="range-edit">
    <div className="pair" onBlur={event => {
      if (event.currentTarget.contains(event.relatedTarget)) return;
      if (valid && changed) save(min, max);
    }}>
      {["Minimum", "Maximum"].map((label, i) => <label key={i}>{label}
        <span className="suffix">
          <input inputMode="decimal" value={fields[i]} aria-label={label + " percentage"} aria-invalid={!valid}
            onChange={e => setFields(i === 0 ? [e.target.value, fields[1]] : [fields[0], e.target.value])}
            onKeyDown={e => {
              if (e.key === "Escape") setFields(initial);
              if (e.key === "Enter") e.currentTarget.blur();
            }}/>
          <span>%</span>
        </span></label>)}
    </div>
    {!valid && <p className="invalid" role="alert">Use 0–100% with up to two decimals. Minimum must be lower than maximum.
      <button onClick={() => setFields(initial)}>Reset range</button></p>}
  </div>;
}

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

export function Inspector({ draft, layer, edit, sources }: {
  draft: Draft; layer: Layer; edit: (edit: Edit, group?: string) => void; sources: () => void;
}) {
  const gesture = useRef<string | undefined>(undefined);
  const meter = layer.meter!;
  const signal = draft.signals.find(s => s.id === meter.signal)!;
  const uses = draft.layers.filter(l => l.meter?.signal === signal.id).length;
  function change(change: Change, group?: string) { edit({ kind: "meter", id: layer.id, change }, group); }
  function updateSignal(values: Partial<Signal>) {
    edit({ kind: "signal", id: signal.id, name: signal.name, min_bp: signal.min_bp, max_bp: signal.max_bp, ...values });
  }
  return <aside className="inspector">
    <div className="block">
      <div className="line"><b>Gradient meter</b>
        <button role="switch" aria-label="Enable layer" aria-checked={layer.enabled}
          onClick={() => change({ kind:"enable", enabled: !layer.enabled })}><i/></button>
      </div>
      <Field name="Layer name" value={layer.name} commit={name => change({ kind:"name", name })}/>
    </div>
    <div className="block">
      <div className="line"><b>Signal</b><button className="link" onClick={sources}>Sources</button></div>
      <select aria-label="Linked signal" value={signal.id}
        onChange={e => change({ kind:"bind", signal: e.currentTarget.value })}>
        {draft.signals.map(s => <option key={s.id} value={s.id}>{s.name}</option>)}
      </select>
      <label>Signal name<Field name="Signal name" value={signal.name} commit={name => updateSignal({ name })}/></label>
      {signal.metric === "battery.charging" ? <p>Charging is an on/off signal with a fixed range.</p> :
        <Range key={[signal.id,signal.min_bp,signal.max_bp].join(":")} signal={signal}
          save={(min_bp,max_bp) => updateSignal({ min_bp,max_bp })}/>}
      {uses > 1 && <p>Signal edits affect all {uses} linked layers.</p>}
    </div>
    <div className="block">
      <Gradient colors={meter.colors} apply={(colors, group) => change({ kind:"colors", colors }, group)}/>
    </div>
    <div className="block">
      <div className="line"><label htmlFor="layer-brightness"><b>Layer brightness</b></label>
        <output>{Math.round(layer.brightness / 255 * 100)}%</output></div>
      <input id="layer-brightness" type="range" min="0" max="255" value={layer.brightness}
        onPointerDown={() => gesture.current = String(performance.now())}
        onPointerUp={() => gesture.current = undefined}
        onChange={e => change({kind:"brightness", brightness:e.currentTarget.valueAsNumber}, gesture.current)}/>
    </div>
    <div className="block"><button className="link remove" onClick={() => change({kind:"remove"})}>Remove layer</button></div>
  </aside>;
}
