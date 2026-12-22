import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";
import { Intervals } from "./BatteryControls";
import { statusTarget } from "./batteryGroup";
import { Dialog } from "./Dialog";
import { visualizationNames, type Draft, type Key, type Target, type useDraft } from "./draft";
import { sharedTarget, type Block } from "./groups";
import { insertion, type Review } from "./insertion";
import { Keyboard } from "./Keyboard";
import { labels, nativeBounds, override, signalRange } from "./signals";
import { batteryBounds } from "./thresholdLinks";

type Summary = {id:string;name:string;inputs:number;layers:number};
type Catalog = {revision:string;items:Summary[];review:Review|null};
type Props = {
  draft:Draft; keys:Key[]; engine:string|null; supported:boolean; save?:Block;
  edit:ReturnType<typeof useDraft>["edit"]; close:()=>void; sources:()=>void; error:string;
};

function Contents({layers,group}:Block) {
  const bounds=group && batteryBounds(group,{layers});
  if (bounds && group?.kind==="battery-status") return <Intervals draft={{layers}} group={group} {...bounds}/>;
  return <div className="preset-members">{layers.map(l=><div className="line" key={l.id}>
    <span>{l.name}{!l.enabled && " (off)"}<small>{visualizationNames[l.visualization!.kind]}</small></span>
    <span>{statusTarget(l)}</span>
  </div>)}</div>;
}

function Insert({item,draft,keys,pending,apply,back,sources}:Pick<Props,"draft"|"keys"|"sources"> & {
  item:Review; pending:boolean; apply:(choices:Record<string,string>,target?:Target)=>void; back:()=>void;
}) {
  const [choices,setChoices]=useState<Record<string,string>>({});
  const [target,setTarget]=useState<Target>();
  const original=sharedTarget(item.layers);
  const meter=item.layers.some(l=>l.visualization?.kind==="gradient-meter");
  const {inputs,signalCount,layerCount,shared,missing,limit,blocked}=insertion(draft,item,choices,target);
  return <>
    <div className="line"><b>{item.name}</b><span>{layerCount} / 64 layers · {signalCount} / 16 signals after adding</span></div>
    <Contents {...item}/>
    <div className="preset-inputs">
      {inputs.map(({slot,options,selected,create,members})=>{
        const input=slot.input;
        const label=input.kind==="system" ? labels[input.metric]+" · "+signalRange({...input,id:slot.id,name:slot.name}) :
          (input.provider==="api"?"API":"Command")+" · "+nativeBounds({...input,name:slot.name});
        return <div key={slot.id}>
          <b>{slot.name}</b>
          <small>{label} · {members.map(l=>l.name).join(", ")}{!members.some(l=>l.enabled) && " (all off)"}</small>
          {create ? <span>Create system signal</span> : !options.length ? <span className="invalid">No compatible signal</span> :
            input.kind==="system" && options.length===1 ? <span>Reuse {selected?.name}</span> :
            <select aria-label={"Signal for "+slot.name} value={selected?.id??""}
              onChange={e=>setChoices({...choices,[slot.id]:e.currentTarget.value})}>
              <option value="" disabled>Choose a signal…</option>
              {options.map(s=><option key={s.id} value={s.id}>{s.name} · {s.id}</option>)}
            </select>}
          {selected && override(draft,selected.id)!==undefined && <small>Simulated in this preview</small>}
        </div>;
      })}
    </div>
    {inputs.some(i=>i.slot.input.kind==="field") && <p>Uses this setup’s sources and their current permissions.
      {missing && " Create a signal in Sources with the same provider, unit and range, then try again."}</p>}
    <div className="line"><b>Target</b>
      <select aria-label="Visualization target" value={target?.kind??"saved"}
        onChange={e=>setTarget(e.currentTarget.value==="saved"?undefined:e.currentTarget.value==="whole"?{kind:"whole"}:
          {kind:"selection",keys:original?.kind==="selection"?original.keys:[]})}>
        <option value="saved">Keep saved · {original?statusTarget(item.layers[0]):"Mixed"}</option>
        <option value="selection">Choose keys or light bar</option>
        {!meter && <option value="whole">Entire keyboard</option>}
      </select>
    </div>
    {target?.kind==="selection" && <div className="group-picker">
      <Keyboard keys={keys} scale={!meter} preserveOrder={meter} target={target.keys} whole={false}
        setTarget={keys=>setTarget({kind:"selection",keys})}/>
      <p>{target.keys.join(", ") || "Choose at least one key."}</p>
    </div>}
    <p>The copy goes on top. {shared.length>0 && "It may cover "+shared.map(l=>l.name).join(", ")+". "}
      Save the setup separately to use it on your keyboard.</p>
    {limit && <p role="alert">{limit}</p>}
    <div className="actions"><button onClick={back}>Back</button>
      {missing && <button onClick={sources}>Open Sources</button>}
      <button className="primary" disabled={pending || blocked} onClick={()=>apply(choices,target)}>Add group</button>
    </div>
  </>;
}

export function MyVisualizations({draft,keys,engine,supported,save,edit,close,sources,error}:Props) {
  const [session]=useState({engine,generation:draft.generation});
  const [catalog,setCatalog]=useState<Catalog>();
  const [manage,setManage]=useState<{kind:"rename"|"delete";item:Summary}>();
  const [name,setName]=useState(save?.group?.name??"");
  const [pending,setPending]=useState(false);
  const [problem,report]=useState("");
  const [message,notify]=useState("");
  const [applying,setApplying]=useState(false);
  const stale=engine!==session.engine || draft.generation!==session.generation;
  const unavailable=!engine?"Connect to the engine to use My visualizations.":
    !supported?"Update the engine to use My visualizations.":stale?"The setup or engine changed. Close and reopen this dialog.":"";
  const item=catalog?.review;
  const blocked=save?.layers.find(l=>l.external_activation);
  const valid=!!name.trim() && new TextEncoder().encode(name.trim()).length<=128;
  function back() {
    setManage(undefined);
    setApplying(false);
    report("");notify("");
    if (catalog) setCatalog({...catalog,review:null});
  }
  async function run(kind:"list"|"review"|"save"|"rename"|"delete",id?:string) {
    if (pending || unavailable) return;
    const revision=catalog?.revision;
    const action=kind==="list"?{kind}:kind==="review"?{kind,id,revision}:
      kind==="save"?{kind,revision,group:save?.group?.id,name}:
      kind==="rename"?{kind,revision,id,name}:{kind,revision,id,confirmed:true};
    report("");notify("");setPending(true);setApplying(false);
    try {
      const next=await invoke<Catalog>("visualizations",{...session,action});
      setCatalog(next);setManage(undefined);
      if (kind==="save") notify("Saved “"+name.trim()+"” in My visualizations.");
      if (kind==="delete") notify("Visualization deleted. Existing copies are unchanged.");
      if (kind==="rename") notify("Visualization renamed.");
    } catch (e) {report(String(e));}
    finally {setPending(false);}
  }
  useEffect(()=>{void run("list");},[]);
  async function apply(choices:Record<string,string>,target?:Target) {
    if (!engine || !item || !catalog || pending || stale) return;
    report("");setApplying(true);setPending(true);
    const added=await edit({kind:"insert-visualization",engine,revision:catalog.revision,id:item.id,choices,target},undefined,session.generation);
    if (added) close();
    else setPending(false);
  }
  const title=save?"Save as visualization":manage?.kind==="delete"?"Delete visualization?":
    manage?"Rename visualization":item?"Add visualization":"My visualizations";
  const issue=problem || (applying && error);
  return <Dialog title={title} close={()=>{if(!pending) close();}}>
    <fieldset className="preset-dialog" disabled={pending}>
      {message && <p role="status">{message}</p>}
      {unavailable ? <p>{unavailable}</p> : !catalog ? pending && <p>Reading My visualizations…</p> :
        save && message ? <div className="actions"><button className="primary" onClick={close}>Done</button></div> :
        manage?.kind==="delete" ? <>
          <p>Delete <b>{manage.item.name}</b> from My visualizations? Existing copies stay in your setups. Undo cannot restore the saved visualization.</p>
          <div className="actions"><button onClick={back}>Cancel</button>
            <button className="remove" onClick={()=>run("delete",manage.item.id)}>Confirm delete</button></div>
        </> : save || manage ? <>
          {save && <>
            <div className="line"><b>{save.group?.name}</b><span>{sharedTarget(save.layers)?statusTarget(save.layers[0]):"Mixed targets"}</span></div>
            <Contents {...save}/>
            <p>Save {save.layers.length} layers with their applied settings and targets. Simulations, source connections and permissions stay out of the copy.</p>
            {blocked && <p role="alert">{blocked.name} uses external activation. Remove external activation before saving this group.</p>}
            {catalog.items.length>=64 && <p role="alert">My visualizations is full. Delete a saved visualization first.</p>}
          </>}
          <label>Visualization name<input autoFocus aria-label="Visualization name" value={name}
            maxLength={128} onFocus={e=>e.currentTarget.select()} onChange={e=>setName(e.currentTarget.value)}/></label>
          {!valid && <small>Enter a name up to 128 bytes.</small>}
          {save && catalog.items.some(i=>i.name===name.trim()) && <p>A visualization with this name exists. Saving creates another copy.</p>}
          <div className="actions"><button onClick={save?close:back}>Cancel</button>
            <button className="primary" disabled={!valid || !!blocked || (!!save && catalog.items.length>=64)}
              onClick={()=>save?run("save"):run("rename",manage!.item.id)}>{save?"Save visualization":"Rename"}</button></div>
        </> : item ? <Insert {...{draft,keys,item,apply,back,sources,pending}}/> : <>
          <p>{catalog.items.length ? "Add an independent copy to this setup." :
            "Select a group in Layers and choose Save as visualization to reuse it here."}</p>
          {catalog.items.map((v,i)=><div className="line reuse" key={v.id}>
            <div><b>{v.name}</b><small>#{i+1} · {v.layers} layers · {v.inputs} {v.inputs===1?"input":"inputs"}</small></div>
            <button onClick={()=>{back();setName(v.name);setManage({kind:"rename",item:v});}}>Rename</button>
            <button className="link remove" onClick={()=>{back();setManage({kind:"delete",item:v});}}>Delete</button>
            <button className="primary" onClick={()=>run("review",v.id)}>Review</button>
          </div>)}
          <div className="actions"><button onClick={sources}>Back to Sources</button></div>
        </>}
      {issue && <p role="alert">{issue} <button onClick={()=>run("list")}>Refresh list</button></p>}
    </fieldset>
  </Dialog>;
}
