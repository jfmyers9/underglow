import { useState } from "react";
import type { Condition, Draft, Edit, Layer, VisualizationReading } from "./draft";
import { Dialog } from "./Dialog";
import { conditionSummary, display, nativeValue, override, type ApiReading, type Metric, type SourceReading } from "./signals";
import { activationText, conditionChange, conditionInputs, operators, switches, visibility, type Input } from "./conditions";

export function ShowWhen({draft, layer, result, open, inspect}: {
  draft:Draft; layer:Layer; result?:VisualizationReading; open:()=>void; inspect:(id:string)=>void;
}) {
  const group = layer.show_when;
  const multiple = group && group.conditions.length > 1;
  const id = group?.conditions[0].signal_id;
  const row = result?.show_when?.rows[0];
  const signal = draft.signals.find(s => s.id === id);
  const field = [...draft.api_signals,...draft.command_signals].find(s=>s.id===id);
  const value = row?.value_milli;
  const status = visibility(layer,result);
  const waitingForRenderer = result?.show_when?.result==="pass" && result.health!=="ready" &&
    result.activation_active!==false;
  const renderer = waitingForRenderer && [...draft.signals,...draft.api_signals,...draft.command_signals]
    .find(s=>s.id===result.signal_id);
  return <div className="block show-when">
    <div className="line">
      <b>Show when</b>
      {multiple ? <small>Read only</small> :
        <button className="link" aria-label="Edit Show when" onClick={open}>
          {group ? "Edit" : "＋ Add condition"}
        </button>}
    </div>
    {group ? <>
      <div className="condition-summary">
        <p>{conditionSummary(draft,layer,"")}</p>
        <div className="condition-state" role="status" data-active={result?.active}>
          {renderer ? "Waiting for " + renderer.name : status}
        </div>
        {!multiple && id && layer.enabled && row && <small>
          {override(draft,id) !== undefined && "Simulated · "}
          {signal?.name ?? field?.name} · {value == null ? row.health :
            signal ? display(signal.metric,value/10) : nativeValue(value,field?.unit??"")}
        </small>}
      </div>
      {multiple ? <p>This rule has several conditions. Studio keeps them together.</p> :
        id && <button className="link condition-test" onClick={()=>inspect(id)}>Test signal in Sources</button>}
    </> : <p>Always</p>}
    {layer.external_activation && <p>Also requires external activation · {activationText(layer.external_activation)} (read only)</p>}
  </div>;
}

type Props = {
  layer:Layer; draft:Draft; error:string;
  edit:(edit:Edit)=>Promise<Draft|undefined>; close:()=>void; sources:()=>void;
  sample:(metric:Metric)=>SourceReading;
  apiSample:(signal:Draft["api_signals"][number])=>ApiReading;
  commandSample:(signal:Draft["command_signals"][number])=>ApiReading;
};

function reading(input:Input, {draft,sample,apiSample,commandSample}:Props) {
  const simulated = override(draft,input.id);
  if (input.metric) {
    const live = sample(input.metric);
    const value = simulated ?? live.value;
    return {text:display(input.metric,value), status:simulated !== undefined ? "Simulated" : live.status};
  }
  const api = draft.api_signals.find(s=>s.id===input.id);
  const command = draft.command_signals.find(s=>s.id===input.id);
  const live = api ? apiSample(api) : command ? commandSample(command) : undefined;
  return {text:nativeValue(simulated ?? live?.value,input.unit),
    status:simulated !== undefined ? "Simulated" : live?.status};
}

export function ConditionDialog(props:Props) {
  const {draft,layer,edit,close,error,sources} = props;
  const saved = layer.show_when?.conditions[0];
  const inputs = conditionInputs(draft);
  const [id,select] = useState(saved?.signal_id ?? "");
  const [op,compare] = useState<Condition["op"]>(saved?.op ?? "gte");
  const [text,setText] = useState(saved && "value_milli" in saved ? String(saved.value_milli/1000) : "");
  const [pending,setPending] = useState(false);
  const input = inputs.find(s=>s.id===id);
  const charging = input?.metric === "battery.charging";
  const current = input && reading(input,props);
  const change = input || (!id && saved) ? conditionChange(input,op,text) : undefined;
  function choose(next:string) {
    const selected = inputs.find(s=>s.id===next);
    select(next);
    compare(selected?.metric==="battery.charging" ? "is-on" : "gte");
    setText("");
  }
  async function apply() {
    if (!change || pending) return;
    setPending(true);
    const accepted = await edit({kind:"layer",id:layer.id,change});
    if (accepted) close();
    else setPending(false);
  }
  return <Dialog title="Show when" close={close}>
    <form className="condition-form" onSubmit={e=>{e.preventDefault();void apply();}}>
      <p>Choose when <b>{layer.name}</b> appears. Its visualization signal stays the same.</p>
      <label>Condition signal
        <select autoFocus aria-label="Condition signal" value={id} onChange={e=>choose(e.currentTarget.value)}>
          <option value="">Always</option>
          {["System","Web API","Command","Add system signal"].map(source=>{
            const options = inputs.filter(s=>s.source===source);
            return options.length ? <optgroup key={source} label={source}>
              {options.map(s=><option key={s.id} value={s.id}>
                {s.source==="Add system signal" ? "＋ " : ""}{s.name}
                {inputs.some(other=>s.id!==other.id && other.name===s.name) ? " · "+s.id : ""}
              </option>)}
            </optgroup> : null;
          })}
        </select>
      </label>
      {input && current ? <>
        <div className="condition-reading">
          <span>{current.status}</span><output aria-label="Current condition value">{current.text}</output>
        </div>
        <div className="condition-controls">
          <label>Comparison
            <select value={op} onChange={e=>compare(e.currentTarget.value as Condition["op"])}>
              {Object.entries(charging ? switches : operators).map(([value,label])=>
                <option value={value} key={value}>{label}</option>)}
            </select>
          </label>
          {!charging && <label>Value{input.unit && " · "+input.unit}
            <input aria-label="Condition value" aria-describedby="condition-help" inputMode="decimal"
              value={text} maxLength={24} placeholder={input.metric ? "0–100" : "Enter a number"}
              aria-invalid={!!text && !change} onChange={e=>setText(e.currentTarget.value)}/>
          </label>}
        </div>
        {!charging && <p id="condition-help" className={text && !change ? "invalid" : ""}>
          {input.metric ? "Use 0–100% with up to two decimal places." :
            "Use the raw value with up to three decimal places, even outside the display range."}
        </p>}
        {input.source==="Add system signal" && <p>Apply also adds {input.name} to Sources.</p>}
        {input.source==="Command" && <p>Live runs need approval, including while this layer is hidden.</p>}
        {input.source==="Web API" && <p>Enabled API connections can refresh while this layer is hidden.</p>}
      </> : <p>{saved ? "Apply removes this condition. The signal stays in Sources." :
        "Choose a signal above, or create a signal in Sources first."}</p>}
      {layer.external_activation && <p>The external activation rule still applies.</p>}
      {error && <p role="alert" className="invalid">{error}</p>}
      <div className="actions">
        <button type="button" className="link" disabled={pending} onClick={sources}>Open Sources</button>
        <button type="button" disabled={pending} onClick={close}>Cancel</button>
        <button className="primary" disabled={pending || !change} type="submit">Apply</button>
      </div>
    </form>
  </Dialog>;
}
