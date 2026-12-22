import { useRef, useState } from "react";
import type { OpenThreshold } from "./SharedThresholds";
import { affectedControls, memberEdit, ownerOf } from "./thresholdLinks";
import { parentOf, type LayerGroup } from "./groups";
import type { Condition, ConditionGroup, Draft, Layer, VisualizationReading, useDraft } from "./draft";
import { overlaps } from "./scale";
import { Dialog } from "./Dialog";
import { display, nativeValue, override, type ApiReading, type Metric, type SourceReading } from "./signals";
import { activationText, canMatch, conditionRows, layerReason, comparison, conditionInputs, groupChange, type RuleRow, operators, switches, visibility, type Input } from "./conditions";

function shared(group:LayerGroup|undefined,layer:Layer,row?:Condition) {
  if (!row || !group || !("value_milli" in row)) return;
  if (group.kind==="battery-status") return {name:"Battery cutoffs",id:undefined};
  return ownerOf(group,layer,row);
}

export function ShowWhen({draft, layer, result, open, inspect, openThreshold}: {
  openThreshold:OpenThreshold;
  draft:Draft; layer:Layer; result?:VisualizationReading; open:()=>void; inspect:(id:string)=>void;
}) {
  const parent=parentOf(draft,layer.id);
  const group = layer.show_when;
  const multiple = group && group.conditions.length > 1;
  const rows=conditionRows(draft,layer,result);
  const reason=layerReason(draft,layer,result);
  const status=visibility(layer,result);
  return <div className="block show-when">
    <div className="line">
      <b>Show when</b>
      <button className="link" aria-label="Edit Show when" onClick={open}>
        {group ? "Edit" : "＋ Add condition"}
      </button>
    </div>
    {group ? <>
      <div className="condition-summary">
        <div className="line">
          {multiple && <b>{group.match==="all" ? "All" : "Any"}</b>}
          <div className="condition-state" role="status" data-active={result?.active}>{status}</div>
        </div>
        {reason && <p className="rule-reason">{reason}</p>}
        <ol className="rule-evidence" aria-label="Condition results">
          {rows.map((row,index)=>{
            const control=shared(parent,layer,group.conditions[index]);
            return <li key={index} data-verdict={row.verdict}>
            <div className="line">
              <span>{row.label}</span>
              {row.verdict && <strong>{{pass:"Pass", fail:"Fail", unknown:"Unknown"}[row.verdict]}</strong>}
            </div>
            <small>{row.verdict && row.source+" · "}{row.actual}</small>
            {parent && control && <button className="link shared-link"
              onClick={()=>openThreshold(parent,control.id)}>Edit {control.name}</button>}
          </li>;})}
        </ol>
      </div>
      {rows.map((row,index)=>rows.findIndex(r=>r.id===row.id)===index &&
        <button key={row.id} className="link condition-test" onClick={()=>inspect(row.id)}>
          {multiple?"Test "+row.name+" in Sources":"Test signal in Sources"}
        </button>)}
    </> : <p>Always</p>}
    {layer.external_activation && <p>Also requires external activation · {activationText(layer.external_activation)} (read only)</p>}
  </div>;
}

type Props = {
  layer:Layer; draft:Draft; error:string;
  edit:ReturnType<typeof useDraft>["edit"]; openThreshold:OpenThreshold; close:()=>void; sources:()=>void;
  sample:(metric:Metric)=>SourceReading;
  apiSample:(signal:Draft["api_signals"][number])=>ApiReading;
  commandSample:(signal:Draft["command_signals"][number])=>ApiReading;
};

function reading(input:Input, {draft,sample,apiSample,commandSample}:Props) {
  const simulated = override(draft,input.id);
  if (simulated===null) return {text:'Missing',status:'Simulated'};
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

type Row = RuleRow & {key:number};
const empty = (key:number):Row => ({key,id:"",op:"gte",text:""});

export function ConditionDialog(props:Props) {
  const {draft,layer,edit,close,error,sources} = props;
  const saved = layer.show_when;
  const parent=parentOf(draft,layer.id);
  const [generation]=useState(draft.generation);
  const [confirmed,setConfirmed]=useState("");
  const inputs = conditionInputs(draft);
  const [mode,setMode] = useState<ConditionGroup["match"]>(saved?.match ?? "all");
  const [rows,setRows] = useState<Row[]>(()=>saved?.conditions.map((c,key)=>({
    key,id:c.signal_id,op:c.op,text:"value_milli" in c ? String(c.value_milli/1000) : ""
  })) ?? [empty(0)]);
  const next = useRef(rows.length);
  const [pending,setPending] = useState(false);
  const change = groupChange(inputs,mode,rows);
  const group = change?.kind==="set-conditions" ? change.group : undefined;
  const create = change?.kind==="set-conditions" ? change.create : [];
  const full = draft.signals.length+draft.api_signals.length+draft.command_signals.length+create.length>16;
  const possible = canMatch(inputs,group);
  const clashes = change && possible && layer.target ? draft.layers.filter(other=>
    other.id!==layer.id && overlaps(layer.target!,other) && canMatch(inputs,group,other.show_when)) : [];
  const selected = inputs.filter(s=>rows.some(r=>r.id===s.id));
  const unchanged=mode===saved?.match && rows.length===saved.conditions.length && rows.every((row,i)=>{
    const c=saved.conditions[i];
    return row.id===c.signal_id && row.op===c.op && (!("value_milli" in c) || row.text===String(c.value_milli/1000));
  });
  const affected=affectedControls(parent,layer,group);
  const convert=parent?.kind==="battery-status";
  const review=change && !unchanged && (convert || affected.length) ? JSON.stringify(change) : "";
  const disabled = pending || full || !change || (!saved && !rows.length) ||
    (convert && unchanged) || (!!review && review!==confirmed);
  function add() {
    setRows([...rows,empty(next.current++)]);
  }
  function update(key:number, patch:Partial<RuleRow>) {
    setRows(rows.map(row=>{
      if (row.key!==key) return row;
      const updated={...row,...patch};
      const original=saved?.conditions[key];
      if (original && "value_milli" in original && original.signal_id===updated.id &&
        original.op===updated.op && shared(parent,layer,original)) {
        updated.text=String(original.value_milli/1000);
      }
      return updated;
    }));
  }
  async function apply() {
    if (disabled || !change) return;
    setPending(true);
    const accepted = await edit(memberEdit(parent,layer,change),undefined,generation);
    if (accepted) close();
    else setPending(false);
  }
  return <Dialog title="Show when" close={close}>
    <form className="condition-form" onSubmit={e=>{e.preventDefault();void apply();}}>
      <div className="line">
        <div className="rule-mode" role="group" aria-label="Match conditions">
          <button type="button" aria-pressed={!rows.length} onClick={()=>setRows([])}>Always</button>
          {(["all","any"] as const).map(m=><button key={m} type="button"
            aria-pressed={!!rows.length && mode===m} onClick={()=>{setMode(m);if(!rows.length)add();}}>
            {m==="all"?"All":"Any"}</button>)}
        </div>
        <small>{rows.length} / 8 conditions</small>
      </div>
      <p>{!rows.length ? "Always show this layer. Its signals stay in Sources." :
        mode==="all" ? "Show this layer when every condition matches." :
        "Show this layer when at least one condition matches."}</p>
      <div className="rule-list">
        {rows.map((row,index)=>{
          const input = inputs.find(s=>s.id===row.id);
          const charging = input?.metric==="battery.charging";
          const current = input && reading(input,props);
          const original=saved?.conditions[row.key];
          const control=original && original.signal_id===row.id && original.op===row.op ?
            shared(parent,layer,original) : undefined;
          const invalid = !!input && !!row.text && !comparison(input,row.op,row.text);
          const help = "condition-help-"+row.key;
          return <div key={row.key} className="rule-row" role="group" aria-label={"Condition "+(index+1)}>
            <div className="line">
              <b>{index===0?"Condition 1":(mode==="all"?"And":"Or")+" · "+(index+1)}</b>
              <button type="button" className="link" aria-label={"Remove condition "+(index+1)}
                onClick={()=>setRows(rows.filter(r=>r.key!==row.key))}>Remove</button>
            </div>
            <div className="condition-controls">
              <label>Signal
                <select autoFocus={index===0 || row.key>=(saved?.conditions.length??1)}
                  aria-label="Condition signal" value={row.id} onChange={e=>{
                    const id=e.currentTarget.value;
                    const selected=inputs.find(s=>s.id===id);
                    update(row.key,{id,op:selected?.metric==="battery.charging"?"is-on":"gte",text:""});
                  }}>
                  <option disabled value="">Choose signal…</option>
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
              {input && <label>Comparison
                <select aria-label="Comparison" value={row.op}
                  onChange={e=>update(row.key,{op:e.currentTarget.value as Condition["op"]})}>
                  {Object.entries(charging ? switches : operators).map(([value,label])=>
                    <option value={value} key={value}>{label}</option>)}
                </select>
              </label>}
              {input && !charging && <label className="rule-value">Value{input.unit && " · "+input.unit}
                <input readOnly={!!control} aria-label="Condition value" aria-describedby={control?undefined:help} inputMode="decimal"
                  value={row.text} maxLength={24} placeholder={input.metric?"0–100":"Number"}
                  aria-invalid={invalid} onChange={e=>update(row.key,{text:e.currentTarget.value})}/>
              </label>}
            </div>
            {control && parent && (unchanged ?
              <button type="button" className="link shared-link" onClick={()=>props.openThreshold(parent,control.id)}>
                Edit {control.name}</button> : <small>Shared value · {control.name}. Finish these changes before editing the control.</small>)}
            {input && current && <div className="condition-reading">
              <span>{current.status}</span><output aria-label="Current condition value">{current.text}</output>
            </div>}
            {input && !control && !charging && <p id={help} className={invalid?"invalid":""}>
              {input.metric?"Use 0–100% with up to two decimal places." :
                "Use the raw value with up to three decimal places, even outside the display range."}
            </p>}
          </div>;
        })}
        {!!create.length && <p>Apply also adds {create.map(s=>s.name).join(", ")} to Sources.</p>}
        {selected.some(s=>s.source==="Command") && <p>Live runs need approval, including while this layer is hidden.</p>}
        {selected.some(s=>s.source==="Web API") && <p>Enabled API connections can refresh while this layer is hidden.</p>}
        {layer.external_activation && <p>The external activation rule still applies.</p>}
      </div>
      <div className="line">
        <button type="button" className="link" disabled={rows.length>=8} onClick={add}>＋ Add condition</button>
        <button type="button" className="link" disabled={pending} onClick={sources}>Open Sources</button>
      </div>
      {full && <p className="invalid">This would exceed 16 signals. Reuse a signal or remove a row.</p>}
      {!possible && <p role="status" className="invalid">These conditions can never match. Check the limits and comparisons.</p>}
      {!!clashes.length && <p className="rule-overlap" title={clashes.map(l=>l.name).join(", ")}>
        May light the same keys as {clashes[0].name}{clashes.length>1?" and "+(clashes.length-1)+" more":""}. Check layer order.
      </p>}
      {review && <label className="link-review">
        <input type="checkbox" checked={confirmed===review}
          onChange={e=>setConfirmed(e.currentTarget.checked?review:"")}/>
        <span>{convert?"Convert Battery status to a custom group. This removes its shared cutoffs." :
          "Unlink "+affected.map(p=>p.name).join(", ")+" across this group."} Other layers keep their current rules.</span>
      </label>}
      {error && <p role="alert" className="invalid">{error}</p>}
      <div className="actions">
        <button type="button" disabled={pending} onClick={close}>Cancel</button>
        <button className="primary" disabled={disabled} type="submit">Apply</button>
      </div>
    </form>
  </Dialog>;
}
