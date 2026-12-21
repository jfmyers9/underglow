import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { ApiBuilder } from "./ApiBuilder";
import { ApiSourceDetail } from "./ApiSourceDetail";
import { count, type Form, type List } from "./apiSources";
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
  api:boolean; fixtures:boolean; weather?:boolean;
  draft: Draft; keys: Key[]; generation: string | null; error: string;
  initial?: string; bind?: Layer; sample: (metric: Metric) => SourceReading;
  edit: (edit: Edit) => Promise<Draft | undefined>; close: () => void;
};

export function Sources(props: Props) {
  const { draft, initial, sample, close } = props;
  const [id, select] = useState(initial);
  const [metric, choose] = useState<Metric>("cpu.usage");
  const [page, open] = useState<string | undefined>(props.weather ? "new" : undefined);
  const [copy, setCopy] = useState<Form>();
  const [list, setList] = useState<List>();
  const [problem, report] = useState("");
  const [reload, refresh] = useState(0);
  const { api, fixtures, generation } = props;
  useEffect(() => {
    if (!api || !generation) return;
    let mounted = true;
    report("");
    invoke<List>("api_list", {generation}).then(data => {
      if (!mounted) return;
      setList(data);
      if (page && page !== "new" && !data.sources.some(s => s.id === page)) open(undefined);
    }).catch(e => {if (mounted) report(String(e));});
    return () => {mounted = false;};
  }, [api, generation, reload]);
  const source = list?.sources.find(s => s.id === page);
  function create(form?:Form) { setCopy(form); open("new"); }
  const signal = draft.signals.find(s => s.id === id);
  const active = signal?.metric ?? metric;
  return <Dialog title="Sources" close={close}>
    <div className="sources" data-api={!!page}>
      <div className="source-list">
        <div className="label">System readings</div>
        {metrics.map(m => {
          const reading = sample(m);
          return <button key={m} aria-pressed={!page && !signal && metric === m} title={descriptions[m]}
            onClick={() => {open(undefined); select(undefined); choose(m);}}>
            <span>{labels[m]}<small>{reading.status}</small></span>
            <output>{display(m, reading.value)}</output>
          </button>;
        })}
        <div className="label">Web APIs</div>
        {api && generation ? <>
          <button className="add-api" aria-pressed={page==="new"} onClick={()=>create()}>+ Add web API</button>
          {list?.sources.map(s=><button key={s.id} aria-pressed={s.id===page} onClick={()=>open(s.id)}>
            <span>{s.name}<small>{count(s.field_count)} · {s.enabled?"Enabled":"Updates off"}</small></span>
          </button>)}
          {problem && <p className="invalid" role="alert">{problem} <button className="link" onClick={()=>refresh(n=>n+1)}>Retry</button></p>}
        </> : <p>{generation?"Update the engine to connect web APIs.":"Connect to the engine to add a web API."}</p>}
        <div className="label">Your signals · {draft.signals.length}</div>
        {!draft.signals.length && <p>Choose a reading above to create your first signal.</p>}
        {draft.signals.map(s => {
          const bp = override(draft, s.id);
          return <button key={s.id} aria-pressed={!page && signal?.id === s.id} onClick={() => {open(undefined);select(s.id);}}>
            <span>{s.name}<small>{s.name !== labels[s.metric] && labels[s.metric] + " · "}{signalRange(s)}</small></span>
            {bp !== undefined && <em>Simulated</em>}
          </button>;
        })}
        {!!Object.keys(draft.overrides).length && <button className="link restore" onClick={() => props.edit({kind:"all-live"})}>Return all to Live</button>}
      </div>
      {page && generation ? (!list ? <div><p>{problem || "Loading sources…"}</p></div> :
        source ? <ApiSourceDetail key={source.id+source.revision+reload} generation={generation} list={list} source={source}
          duplicate={create} refresh={()=>refresh(n=>n+1)}
          update={(next,deleted)=>{setList(next);if(deleted) open(undefined);}}/> :
        <ApiBuilder generation={generation} list={list} fixtures={fixtures} initial={copy}
          refresh={()=>refresh(n=>n+1)} saved={next=>{setList(next);open(next.saved??undefined);}}/>) :
      <SourceDetail key={signal?.id ?? "new " + active} {...props}
        metric={active} signal={signal} select={select}/>}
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
