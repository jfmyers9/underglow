import { useState } from "react";
import { Dialog } from "./Dialog";
import type { Draft, Edit, Key, Layer, Signal } from "./draft";
import { fieldKey, RangeFields, SignalFields } from "./Inspector";
import { SignalPreview } from "./SignalPreview";
import { display, labels, metrics, override, presets, range, signalRange, type Metric, type SourceReading } from "./signals";

const descriptions: Record<Metric, string> = {
  "cpu.usage": "Overall processor use across all cores.",
  "memory.usage": "Physical RAM in use as a percentage of total RAM. Excludes swap.",
  "battery.level": "Remaining capacity as a percentage of full capacity.",
  "battery.charging": "Lights one key while the battery is charging.",
};
const defaults: Record<Metric, string> = {
  "cpu.usage": "F1–F12", "memory.usage": "Number row", "battery.level": "Arrows", "battery.charging": "",
};

function uniqueName(draft: Draft, metric: Metric) {
  const base = labels[metric];
  let name = base;
  for (let i = 2; draft.signals.some(s => s.name === name); i++) name = base + " " + i;
  return name;
}

type Props = {
  draft: Draft; keys: Key[]; generation: string | null; error: string;
  initial?: string; bind?: Layer; sample: (metric: Metric) => SourceReading;
  edit: (edit: Edit) => Promise<Draft | undefined>; close: () => void;
};

export function Sources(props: Props) {
  const { draft, initial, sample, close } = props;
  const [id, select] = useState(initial);
  const [metric, choose] = useState<Metric>("cpu.usage");
  const signal = draft.signals.find(s => s.id === id);
  const active = signal?.metric ?? metric;
  return <Dialog title="Sources" close={close}>
    <div className="sources">
      <div className="source-list">
        <div className="label">System readings</div>
        {metrics.map(m => {
          const reading = sample(m);
          return <button key={m} aria-pressed={!signal && metric === m} title={descriptions[m]}
            onClick={() => {select(undefined); choose(m);}}>
            <span>{labels[m]}<small>{reading.status}</small></span>
            <output>{display(m, reading.value)}</output>
          </button>;
        })}
        <div className="label">Your signals · {draft.signals.length}</div>
        {!draft.signals.length && <p>Choose a reading above to create your first signal.</p>}
        {draft.signals.map(s => {
          const bp = override(draft, s.id);
          return <button key={s.id} aria-pressed={signal?.id === s.id} onClick={() => select(s.id)}>
            <span>{s.name}<small>{s.name !== labels[s.metric] && labels[s.metric] + " · "}{signalRange(s)}</small></span>
            {bp !== undefined && <em>Simulated</em>}
          </button>;
        })}
        {!!Object.keys(draft.overrides).length && <button className="link restore" onClick={() => props.edit({kind:"all-live"})}>Return all to Live</button>}
      </div>
      <SourceDetail key={signal?.id ?? "new " + active} {...props}
        metric={active} signal={signal} select={select}/>
    </div>
  </Dialog>;
}

function SourceDetail({ draft, keys, edit, bind, signal, sample, metric, generation, select, close, error }:
  Props & { metric: Metric; signal?: Signal; select: (id?: string) => void }) {
  const [name, setName] = useState(() => uniqueName(draft, metric));
  const [fields, change] = useState(["0", "100"]);
  const [pending, setPending] = useState(false);
  const [rangeValid, setRangeValid] = useState(true);
  const matching = draft.signals.filter(s => s.metric === metric);
  const linked = draft.layers.filter(l => signal && l.meter?.signal === signal.id);
  const charging = metric === "battery.charging";
  const bounds = charging ? {min_bp:0, max_bp:10000} : range(fields);
  const valid = signal ? rangeValid : (!!name.trim() && !!bounds && draft.signals.length < 16);
  async function submit(target?: string[]) {
    if (pending || !valid || (!signal && !bounds)) return;
    let action: Edit;
    if (signal && bind) {
      action = {kind:"meter", id:bind.id, change:{kind:"bind", signal:signal.id}};
    } else if (signal && target) {
      action = {kind:"add",signal:signal.id,keys:target};
    } else if (!signal && bounds) {
      action = {kind:"create-signal",name,metric,...bounds,destination:bind ? {kind:"bind",layer:bind.id}
        : target ? {kind:"meter",keys:target} : {kind:"standalone"}};
    } else return;
    setPending(true);
    const next = await edit(action);
    setPending(false);
    if (!next) return;
    if (target || bind) close();
    else select(next.signals.at(-1)?.id);
  }
  return <div className="source-detail">
    <div className="line">
      <h2>{signal ? "Edit signal" : "New signal"}</h2>
      {signal && !linked.length && <button className="link remove" onClick={async () => {
        if (await edit({kind:"delete-signal",id:signal.id})) select(undefined);
      }}>Delete signal</button>}
    </div>
    {signal ? <>
      <SignalFields key={fieldKey(signal)} draft={draft} signal={signal} edit={edit} pickMetric onValidity={setRangeValid}/>
      {linked.length < 2 && <p>{linked.length ? "Linked to " + linked[0].name : "No linked layers yet"}</p>}
      <SignalPreview draft={draft} signal={signal} sample={sample(metric)} edit={edit} generation={generation}/>
    </> : <>
      <p><b>{labels[metric]}</b> · {descriptions[metric]}</p>
      <SignalReading metric={metric} sample={sample(metric)}/>
      {!!matching.length && <div className="matches"><p>Reuse an existing signal or create a separate range.</p>
        {matching.map(s => <button key={s.id} onClick={() => select(s.id)}>{s.name} · {signalRange(s)}</button>)}</div>}
      <label>Signal name<input aria-label="Signal name" value={name} maxLength={128} onChange={e => setName(e.target.value)}/></label>
      {charging ? <p>Charging has a fixed on/off range.</p> :
        <RangeFields fields={fields} initial={["0","100"]} update={change}/>}
      {draft.signals.length >= 16 && <p className="invalid">This setup already has 16 signals. Reuse one or delete an unused signal.</p>}
    </>}
    {metric.startsWith("battery.") && sample(metric).value === null &&
      <p className="shared">{sample(metric).status}. You can still simulate this signal.</p>}
    {error && <p className="invalid" role="alert">{error}</p>}
    {bind ? <button className="primary" disabled={!valid || pending} onClick={() => submit()}>
      {signal ? "Use for " : "Create and link to "}{bind.name}</button> :
      <MeterTarget key={metric} draft={draft} keys={keys} metric={metric} existing={!!signal}
        disabled={!valid || pending} submit={submit}/>}
  </div>;
}

function SignalReading({ metric, sample }: { metric: Metric; sample: SourceReading }) {
  if (metric === "battery.charging" || (metric === "battery.level" && sample.value === null)) return null;
  return <div className="source-reading">
    <div className="line"><span>{sample.status}</span><output>{display(metric, sample.value)}</output></div>
    <div><i style={{width: (sample.value ?? 0) / 100 + "%"}}/></div>
  </div>;
}

function MeterTarget({ draft, keys, metric, existing, disabled, submit }: {
  draft: Draft; keys: Key[]; metric: Metric; existing: boolean; disabled: boolean; submit: (keys?: string[]) => void;
}) {
  const [choice, setChoice] = useState(defaults[metric]);
  const single = metric === "battery.charging";
  const target = single ? choice ? [choice] : [] : presets[choice];
  const overlaps = draft.layers.filter(l => l.enabled && l.meter?.keys.some(k =>
    target.some(t => t.toLowerCase() === k.toLowerCase())));
  return <div className="meter-target">
    <label>{single ? "Indicator key" : "Meter keys"}
      <select value={choice} onChange={e => setChoice(e.target.value)}>
        {single && <option value="">Choose a key…</option>}
        {(single ? keys.map(k => k[0]) : Object.keys(presets)).map(p => <option key={p}>{p}</option>)}
      </select>
    </label>
    {!!overlaps.length && <p className="shared">Overlaps {overlaps.map(l => l.name).join(", ")}. The new meter will sit above these keys.</p>}
    <div className="actions">
      {!existing && <button disabled={disabled} onClick={() => submit()}>Create signal</button>}
      <button className="primary" disabled={disabled || !target.length} onClick={() => submit(target)}>Add meter</button>
    </div>
    {!existing && <p>Add meter creates the signal and a linked layer together.</p>}
  </div>;
}
