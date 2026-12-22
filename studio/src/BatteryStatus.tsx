import { parentOf } from "./groups";
import { useState } from "react";
import type { Draft, Layer, Signal, useDraft } from "./draft";
import { Dialog } from "./Dialog";
import { display, labels, override, presets } from "./signals";
import { overlaps } from "./scale";

function Choice({draft, metric, options, value, select}:{
  draft:Draft; metric:Signal["metric"]; options:Signal[]; value?:string; select:(id:string)=>void;
}) {
  const label = labels[metric];
  function describe(s:Signal) {
    const simulated = override(draft,s.id);
    return s.name + (options.length>1 ? " · "+s.id : "") +
      (simulated===undefined ? "" : " · Simulated "+(simulated===null?"missing":display(metric,simulated)));
  }
  return <label>{label}
    {options.length>1 ? <select aria-label={"Reuse "+label} value={value??""} onChange={e=>select(e.currentTarget.value)}>
      <option value="" disabled>Choose a signal…</option>
      {options.map(s=><option key={s.id} value={s.id}>{describe(s)}</option>)}
    </select> : <span>{options.length?"Reuse "+describe(options[0]):"Create "+label}</span>}
  </label>;
}

export function BatteryStatus({draft,layer,newSetup,edit,close,error}:{
  draft:Draft; layer?:Layer; newSetup:boolean; edit:ReturnType<typeof useDraft>["edit"];
  close:()=>void; error:string;
}) {
  const [generation]=useState(draft.generation);
  const matches=(metric:Signal["metric"])=>newSetup?[]:draft.signals.filter(s=>
    s.metric===metric && s.min_bp===0 && s.max_bp===10000);
  const levels=matches("battery.level"), chargers=matches("battery.charging");
  const [level,pickLevel]=useState(levels.length===1?levels[0].id:undefined);
  const [charging,pickCharger]=useState(chargers.length===1?chargers[0].id:undefined);
  const [replace,toggle]=useState(false);
  const [pending,setPending]=useState(false);
  const keys=layer?.target?.kind==="selection"?layer.target.keys:[];
  const view=layer?.visualization;
  const pulse=!newSetup && layer && !parentOf(draft,layer.id) && view?.kind==="signal-pulse" && keys.length===4 &&
    presets.Arrows.every(name=>keys.some(k=>k.toLowerCase()===name.toLowerCase())) &&
    draft.signals.some(s=>s.id===view.signal && s.metric==="battery.level");
  const remove=pulse && replace ? layer?.id : undefined;
  const shared=newSetup?[]:draft.layers.filter(l=>l.id!==remove &&
    overlaps({kind:"selection",keys:presets.Arrows},l));
  const size=draft.signals.length+draft.api_signals.length+draft.command_signals.length;
  const limit=newSetup ? "" : size+Number(!levels.length)+Number(!chargers.length)>16 ?
    "This would exceed 16 signals. Remove an unused signal first." :
    draft.layers.length+3-Number(!!remove)>64 ? "This would exceed 64 layers. Remove a layer first." : "";
  const blocked=!!limit || pending || (!!levels.length && !level) || (!!chargers.length && !charging);
  async function apply() {
    if (blocked) return;
    setPending(true);
    if (await edit({kind:"battery-status",new_setup:newSetup,level,charging,replace:remove},undefined,generation)) close();
    else setPending(false);
  }
  return <Dialog title="Battery status" close={close}>
    <div className="battery-status">
      <div className="battery-review">
        <p>{newSetup?"Start a new draft with":"Add"} a group of three layers on the arrow keys. Edit both cutoffs together after adding it.</p>
        <div className="battery-legend">
          <span><i style={{background:"#00ff00"}}/><b>Charging pulse</b>Charging · faster at lower levels</span>
          <span><i style={{background:"#ff2323"}}/><b>Critical battery</b>Off charge · below 15%</span>
          <span><i style={{background:"#ffaa00"}}/><b>Low battery</b>Off charge · 15% to below 30%</span>
        </div>
        <p>At 30% or above while not charging, or without battery data, the layers underneath show through.</p>
        <div className="battery-choices">
          <Choice draft={draft} metric="battery.level" options={levels} value={level} select={pickLevel}/>
          <Choice draft={draft} metric="battery.charging" options={chargers} value={charging} select={pickCharger}/>
        </div>
        {pulse && <div className="shared">
          <label><input type="checkbox" checked={replace} onChange={e=>toggle(e.currentTarget.checked)}/>
            Replace this pulse · {layer?.name}</label>
          <p>Keeping a continuous pulse underneath leaves the arrows lit at normal levels.</p>
        </div>}
        {!!shared.length && <p>Also on the arrows · {shared.map(l=>l.name).join(", ")}. The new layers go on top.</p>}
        {newSetup && <p>Your keyboard stays unchanged. Undo restores the previous draft.</p>}
        {(limit||error) && <p className="invalid" role="alert">{limit||error}</p>}
      </div>
      <div className="actions">
        <button disabled={pending} onClick={close}>Cancel</button>
        <button className="primary" disabled={blocked} onClick={apply}>
          {newSetup?"Create setup":remove?"Replace and add group":"Add group"}
        </button>
      </div>
    </div>
  </Dialog>;
}
