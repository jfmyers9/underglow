import { useState } from "react";
import { Dialog } from "./Dialog";
import type { Draft, Edit, Layer, useDraft } from "./draft";
import type { LayerGroup } from "./groups";
import { conditionLabel, nativeValue } from "./signals";
import { canMatch, conditionInputs } from "./conditions";
import { batteryBounds, choices, commonValue, numericValue } from "./thresholdLinks";

export type OpenThreshold = (group:LayerGroup, parameterId?:string)=>void;

export function SharedThresholds({draft,group,layers,open}:{
  draft:Draft; group:LayerGroup; layers:Layer[]; open:OpenThreshold;
}) {
  const inputs=conditionInputs(draft);
  const items=choices(group,layers);
  const parameters=group.kind==="custom" ? group.parameters??[] : [];
  const bounds=batteryBounds(group,draft);
  return <div className="block shared-thresholds">
    <div className="line"><b>Shared thresholds</b>{!bounds && <span>{parameters.length} / 8</span>}</div>
    {bounds ? <button className="member-detail" onClick={()=>open(group)}>
      <span>Battery cutoffs<small>Critical below {bounds.critical/1000}% · Warning below {bounds.warning/1000}%</small></span>
    </button> : <>
      {parameters.map(p=>{
        const input=inputs.find(s=>s.id===p.signal_id);
        const value=items.find(item=>item.owner?.id===p.id)?.row.value_milli;
        return <button className="member-detail" key={p.id} onClick={()=>open(group,p.id)}>
          <span>{p.name}<small>{input?.name} · {p.comparisons.length} conditions</small></span>
          <b>{nativeValue(value,input?.unit??"")}</b>
        </button>;
      })}
      {!parameters.length && <p>Use one value in multiple numeric Show when conditions.</p>}
      <button disabled={parameters.length>=8} onClick={()=>open(group)}>Link thresholds</button>
    </>}
  </div>;
}

export function ThresholdDialog({draft,group,parameterId,generation,edit,error,close}:{
  draft:Draft; group:LayerGroup; parameterId?:string; generation:string;
  edit:ReturnType<typeof useDraft>["edit"]; error:string; close:()=>void;
}) {
  const ids=group.kind==="custom" ? group.members : Object.values(group.members);
  const layers=draft.layers.filter(l=>ids.includes(l.id));
  const items=choices(group,layers);
  const parameter=group.kind==="custom" && group.parameters?.find(p=>p.id===parameterId);
  const bounds=batteryBounds(group,draft);
  const [name,setName]=useState(parameter ? parameter.name : "");
  const [checked,setChecked]=useState<string[]>([]);
  const [value,setValue]=useState<string>();
  const [warning,setWarning]=useState(String((bounds?.warning??0)/1000));
  const [unlink,setUnlink]=useState(false);
  const [pending,setPending]=useState(false);
  const selecting=!parameter && !bounds;
  const selected=items.filter(item=>parameter ? item.owner?.id===parameter.id : checked.includes(item.key));
  const inputs=conditionInputs(draft);
  const input=inputs.find(s=>s.id===(bounds?.signal??selected[0]?.row.signal_id));
  const original=bounds?.critical??commonValue(selected);
  const text=value??(original===undefined?"":String(original/1000));
  const amount=numericValue(input,text);
  const upper=numericValue(input,warning);
  const stale=draft.generation!==generation;
  const title=bounds?"Battery cutoffs":unlink?"Unlink threshold":parameter?"Edit shared threshold":"Link thresholds";
  const validName=!!name.trim() && new TextEncoder().encode(name.trim()).length<=128;
  const validAmount=amount!==undefined && (!bounds || (upper!==undefined && amount>0 && amount<upper));
  const complete=unlink || (validAmount && (!!bounds || (validName && selected.length>=2)));
  const affected=layers.filter(layer=>selected.some(item=>item.layer.id===layer.id));
  const impossible=amount===undefined || unlink ? [] : affected.filter(layer=>layer.show_when &&
    !canMatch(inputs,{...layer.show_when,conditions:layer.show_when.conditions.map(row=>
      selected.some(item=>item.row===row) ? {...row,value_milli:amount} : row)}));
  async function apply() {
    if (pending || stale || !complete) return;
    let request:Edit;
    if (bounds) {
      if (amount===undefined || upper===undefined) return;
      request={kind:"edit-battery-status",id:group.id,critical_milli:amount,warning_milli:upper};
    } else if (unlink && parameter) {
      request={kind:"group",id:group.id,change:{kind:"unlink-threshold",parameter_id:parameter.id}};
    } else {
      if (amount===undefined || !input) return;
      request={kind:"group",id:group.id,change:parameter ?
        {kind:"update-threshold",parameter_id:parameter.id,name,value_milli:amount} :
        {kind:"link-thresholds",name,signal_id:input.id,value_milli:amount,
          comparisons:selected.map(({layer,row})=>({layer_id:layer.id,op:row.op}))}};
    }
    setPending(true);
    if (await edit(request,undefined,generation)) close();
    else setPending(false);
  }
  return <Dialog title={title} close={close}>
    <form className="threshold-form" onSubmit={event=>{event.preventDefault();void apply();}}>
      <div className="rule-list">
        {unlink && parameter ? <p>Remove “{parameter.name}” from {group.name}? All conditions keep their current values and can be edited separately.</p> :
          !bounds && <label>Control name
            <input aria-label="Control name" placeholder="Critical below" maxLength={128} value={name}
              onChange={e=>setName(e.currentTarget.value)}/>
          </label>}
        {selecting && <p>Choose at least two numeric conditions on the same signal in {group.name}.
          {inputs.some(s=>s.metric==="battery.level" && items.some(item=>item.row.signal_id===s.id)) &&
            " For a battery cutoff, pair Critical battery’s upper limit with Low battery’s lower limit."}</p>}
        {selecting && !items.length && <p>Add numeric Show when conditions to layers in this group first.</p>}
        {bounds && <p>Critical battery ends exactly where Low battery starts. Charging still takes priority.</p>}
        {(selecting || bounds ? items : selected).map(({layer,row,key,ambiguous,owner})=>{
          const different=input && row.signal_id!==input.id;
          const source=inputs.find(s=>s.id===row.signal_id);
          const duplicateSignal=inputs.some(s=>s.name===source?.name && s.id!==row.signal_id);
          const duplicateLayer=layers.some(l=>l.name===layer.name && l.id!==layer.id);
          const reason=ambiguous?"Repeated comparison on this layer":owner?"Linked to "+owner.name:
            different?"Different signal":selected.length>=64 && !checked.includes(key)?"64 comparisons selected":"";
          const next=bounds && row.op==="lt" &&
            group.kind==="battery-status" && layer.id===group.members.low ? upper : amount;
          const picked=!selecting || checked.includes(key);
          return <label key={key} className="threshold-choice" data-picked={picked}>
            {selecting && <input type="checkbox" disabled={!!reason} checked={picked}
              onChange={e=>{
                setChecked(e.currentTarget.checked ? [...checked,key] : checked.filter(k=>k!==key));
                setValue(undefined);
              }}/>}
            <span>{layer.name}{duplicateLayer && " · "+layer.id}<small>{conditionLabel(draft,row)}
              {duplicateSignal && " · "+row.signal_id}
              {picked && !unlink && next!==undefined && next!==row.value_milli &&
                " → "+nativeValue(next,input?.unit??"")}</small>
              {selecting && reason && <small>{reason}</small>}</span>
          </label>;
        })}
        {!unlink && <>
          {selected.length>1 && original===undefined && <p className="warning">Values differ. Enter a replacement for every selected condition.</p>}
          <div className="threshold-values">
            <label>{bounds?"Critical below":"Shared value"}{input?.unit && " · "+input.unit}
              <input aria-label={bounds?"Critical below":"Shared value"} inputMode="decimal"
                disabled={!input} maxLength={24} value={text} placeholder="Enter a value"
                aria-invalid={!!text && !validAmount} onChange={e=>setValue(e.currentTarget.value)}/>
            </label>
            {bounds && <label>Warning below · %
              <input aria-label="Warning below" inputMode="decimal" maxLength={24} value={warning}
                aria-invalid={!validAmount} onChange={e=>setWarning(e.currentTarget.value)}/>
            </label>}
          </div>
          {input && <small className={validAmount?"":"warning"}>{bounds?"Use 0 < critical < warning ≤ 100% with up to two decimals.":
            input.metric?"Use 0–100% with up to two decimal places.":"Use the raw value with up to three decimal places, even outside the display range."}</small>}
          {!!impossible.length && <p role="status" className="warning">These rules could never match · {impossible.map(l=>l.name).join(", ")}</p>}
        </>}
      </div>
      {(error || stale) && <p role="alert">{stale?"The draft changed. Close and review again.":error}</p>}
      <div className="actions">
        {parameter && !unlink && <button type="button" className="link remove" onClick={()=>setUnlink(true)}>Unlink</button>}
        <span className="spacer"/>
        <button type="button" onClick={close}>Cancel</button>
        {selecting && <small>{selected.length} selected</small>}
        <button className="primary" type="submit" disabled={pending || stale || !complete}>
          {unlink?"Confirm unlink":selecting?"Link conditions":"Apply changes"}</button>
      </div>
    </form>
  </Dialog>;
}
