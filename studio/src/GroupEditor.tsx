import { useState } from "react";
import { batteryCandidate, statusTarget } from "./batteryGroup";
import { BatteryLimits, BatteryReview, BatteryStyles } from "./BatteryControls";
import { Dialog } from "./Dialog";
import { SharedThresholds, type OpenThreshold } from "./SharedThresholds";
import { Field } from "./Inspector";
import { Keyboard } from "./Keyboard";
import { layerReason } from "./conditions";
import { adjacent, enabledState, parentOf, sharedTarget, type LayerGroup } from "./groups";
import { coverage, covers, overlaps } from "./scale";
import type { Draft, Edit, Key, Layer, RGB, Target, VisualizationReading, useDraft } from "./draft";

type EditorEdit = ReturnType<typeof useDraft>["edit"];
export type Review = {kind:"create"|"convert-battery"|"duplicate"|"remove"|"ungroup"} | {kind:"target"; target?:Target};
export type GroupReview = Review & {generation:string};

function describe(target?:Target) {
  if (!target) return "Mixed";
  if (target.kind==="whole") return "Entire keyboard";
  if (!target.keys.length) return "Choose keys";
  return coverage(target);
}

export function GroupInspector({save,draft,group,layers,edit,select,readings,review,openThreshold}:{
  save:()=>void; openThreshold:OpenThreshold;
  draft:Draft; group:LayerGroup; layers:Layer[]; edit:EditorEdit; select:(id:string)=>void;
  readings?:Record<string,VisualizationReading>; review:(action:Review)=>void;
}) {
  const state = enabledState(layers);
  const candidate=group.kind==="custom" && batteryCandidate(draft,group.members);
  const target = sharedTarget(layers);
  return <aside className="inspector group-inspector">
    <div className="block">
      <div className="line"><b>{group.kind==="custom"?"Custom group":"Battery status"}</b>
        <span className="badge">{state}</span></div>
      <Field name="Group name" value={group.name} commit={name=>edit({kind:"group",id:group.id,change:{kind:"name",name}})}/>
      <div className="group-actions">{[true,false].map(enabled=>
        <button key={String(enabled)} disabled={state===(enabled?"On":"Off")}
          onClick={()=>edit({kind:"group",id:group.id,change:{kind:"enable",enabled}})}>
          {enabled?"Enable all":"Disable all"}</button>)}</div>
      <button onClick={save}>Save as visualization</button>
    </div>
    {candidate && !candidate.problem && <div className="block">
      <button onClick={()=>review({kind:"convert-battery"})}>Group as Battery status</button>
    </div>}
    {group.kind==="battery-status" ? <BatteryLimits draft={draft} group={group} edit={edit}/> :
      <SharedThresholds draft={draft} group={group} layers={layers} open={openThreshold}/>}
    <div className="block">
      <div className="line"><b>Shared target</b><span>{group.kind==="battery-status"?statusTarget(layers[0]):describe(target)}</span></div>
      {!target && <p>Members use different keys or key orders. Changing the target replaces all of them.</p>}
      <button className="primary" onClick={()=>review({kind:"target"})}>Edit shared target</button>
    </div>
    {group.kind==="battery-status" && <BatteryStyles group={group} layers={layers} edit={edit} select={select}/>}
    <div className="block">
      <div className="line"><b>Edit individual layers</b><span>{layers.length}</span></div>
      {layers.map(layer=>{
        const reading = readings?.[layer.id];
        const covering = reading?.active && draft.layers.slice(0,draft.layers.indexOf(layer))
          .find(above=>(above.solid || readings?.[above.id]?.active) && covers(above,layer));
        return <button className="member-detail" key={layer.id} onClick={()=>select(layer.id)}>
          <span>{layer.name}<small>{describe(layer.target!)}</small>
            <small>{layerReason(draft,layer,reading) || (covering ? "Covered by "+covering.name :
              reading?.active ? "Active" : reading ? "Inactive" : "Waiting for preview")}</small></span>
        </button>;
      })}
    </div>
    <div className="block">
      <button onClick={()=>review({kind:"duplicate"})}>Duplicate group</button>
      <button onClick={()=>review({kind:"ungroup"})}>Ungroup</button>
      <button className="link remove" onClick={()=>review({kind:"remove"})}>Delete group</button>
    </div>
  </aside>;
}

export function GroupDialog({draft,action,group,layers,keys,selected,edit,error,close,lightBarLeds}:{
  lightBarLeds?: RGB[]; draft:Draft; action:GroupReview; group?:LayerGroup; layers:Layer[]; keys:Key[]; selected:string;
  edit:EditorEdit; error:string; close:()=>void;
}) {
  const [pending,setPending] = useState(false);
  const [name,setName] = useState("New group");
  const available = (layer:Layer)=>!!layer.visualization && !parentOf(draft,layer.id);
  const [ids,setIds] = useState(()=>draft.layers.filter(l=>l.id===selected && available(l)).map(l=>l.id));
  const shared = sharedTarget(layers);
  const initial = (action.kind==="target" && action.target) || shared;
  const [whole,setWhole] = useState(initial?.kind==="whole");
  const [picks,setPicks] = useState(initial?.kind==="selection" ? initial.keys : []);
  const target:Target = whole ? {kind:"whole"} : {kind:"selection",keys:picks};
  const meter = layers.some(l=>l.visualization?.kind==="gradient-meter");
  const stale = draft.generation!==action.generation;
  const create = action.kind==="create";
  const converting=action.kind==="convert-battery";
  const candidate=batteryCandidate(draft,converting && group?.kind==="custom" ? group.members : ids);
  const picking = action.kind==="target";
  const duplicate = action.kind==="duplicate";
  const limit = duplicate && draft.layers.length+layers.length>64;
  const valid = create ? adjacent(draft.layers,ids) && !!name.trim() && new TextEncoder().encode(name.trim()).length<=128 :
    !!group && !limit && (!picking || (target.kind==="selection" ? target.keys.length>0 : !meter));
  const title = {create:"Group layers","convert-battery":"Group as Battery status",target:"Shared target",duplicate:"Duplicate group",
    ungroup:"Ungroup layers",remove:"Delete group"}[action.kind];
  const overlapsWith = picking && draft.layers.filter(l=>!layers.includes(l) && overlaps(target,l));
  async function apply(asBattery:boolean) {
    if (!valid || pending || stale) return;
    let request:Edit;
    if (asBattery || action.kind==="convert-battery") {
      if (!candidate || candidate.problem) return;
      request={kind:"group-battery-status",members:candidate.ids,
        name:converting ? group!.name : name==="New group"?"Battery status":name,
        custom_id:converting?group!.id:undefined};
    } else if (action.kind==="create") {
      request={kind:"create-group",members:ids,name};
    } else {
      request={kind:"group",id:group!.id,change:action.kind==="target" ? {kind:"set-target",target} : {kind:action.kind}};
    }
    setPending(true);
    if (await edit(request,undefined,action.generation)) close();
    else setPending(false);
  }
  return <Dialog title={title} close={close}>
    {create ? <>
      <label>Group name<input aria-label="Group name" maxLength={128} value={name}
        onFocus={e=>e.currentTarget.select()} onChange={e=>setName(e.currentTarget.value)}/></label>
      <p>Choose two or more adjacent layers. Their order, targets and signals stay the same.</p>
      <div className="group-list">
        {draft.layers.map(l=>{
          const parent = parentOf(draft,l.id);
          return <label key={l.id}>
            <input type="checkbox" checked={ids.includes(l.id)} disabled={!available(l)}
              onChange={e=>setIds(e.currentTarget.checked ? [...ids,l.id] : ids.filter(id=>id!==l.id))}/>
            <span>{l.name}<small>{parent ? "In "+parent.name : l.target ? describe(l.target) : "Read-only"}</small></span>
          </label>;
        })}
      </div>
      <p role="status">{ids.length} selected{ids.length>1 && !adjacent(draft.layers,ids) &&
        " · Select every layer in between or move them together first."}</p>
      {candidate && (candidate.problem ? <p>Battery status · {candidate.problem} You can still create a custom group.</p> :
        <BatteryReview draft={draft} ids={candidate.ids}/>)}
    </> : converting ? <>
      {candidate && !candidate.problem && <BatteryReview draft={draft} ids={candidate.ids}/>}
      {group?.kind==="custom" && !!group.parameters?.length &&
        <p>Replace the custom controls ({group.parameters.map(p=>p.name).join(", ")}) with built-in critical and warning cutoffs. The current values stay the same.</p>}
    </> : <>
      <b>{group?.name} · {layers.length} layers</b>
      {picking && <>
        <p>Replace all member targets together. One Undo restores the original selections.</p>
        <div className="group-actions">
          <button aria-pressed={target.kind==="selection"} onClick={()=>setWhole(false)}>Named keys</button>
          <button aria-pressed={target.kind==="whole"} disabled={meter}
            onClick={()=>setWhole(true)}>Entire keyboard</button>
        </div>
        {meter && <p>Gradient meters need an ordered selection.</p>}
        {target.kind==="whole" ? <p>Includes unnamed positions. The indicator light bar stays separate.</p> :
          <div className="group-picker">
            <Keyboard keys={keys} lightBarLeds={lightBarLeds} scale={!meter} preserveOrder={meter} target={target.keys} whole={false}
              setTarget={setPicks}/>
            <p>New target · {target.keys.join(", ") || "Choose at least one key"}</p>
          </div>}
      </>}
      {duplicate && <p>The copy goes directly above this group on the same keys. It may cover the originals.
        Both groups will use the same signals.</p>}
      {action.kind==="remove" && <p>These layers will be deleted. All signals will stay in this setup.</p>}
      {action.kind==="ungroup" && <p>Keep these layers, their order and all current values. Group controls and links will be removed.</p>}
      <div className="group-list">{layers.map(l=><div key={l.id} className="line">
        <span>{l.name}</span><span>{l.target?.kind==="selection" ? l.target.keys.join(", ") : describe(l.target!)}
          {picking && " → "+describe(target)}</span>
      </div>)}</div>
      {overlapsWith && !!overlapsWith.length && <p>Also on these keys · {overlapsWith.map(l=>l.name).join(", ")}</p>}
      {limit && <p>Duplicating would exceed 64 layers.</p>}
    </>}
    {(stale || error) && <p role="alert">{stale?"The draft changed. Close this review and try again.":error}</p>}
    <div className="actions">
      <button disabled={pending} onClick={close}>Cancel</button>
      {action.kind!=="convert-battery" && <button className={candidate && !candidate.problem?"":"primary"}
        disabled={pending || stale || !valid} onClick={()=>apply(false)}>
        {({create:"Create group",target:"Apply target",duplicate:"Duplicate",remove:"Delete group",ungroup:"Ungroup"})[action.kind]}
      </button>}
      {candidate && !candidate.problem && <button className="primary" disabled={pending || stale || !valid}
        onClick={()=>apply(true)}>Group as Battery status</button>}
    </div>
  </Dialog>;
}
