import {invoke} from "@tauri-apps/api/core";
import {useEffect,useState} from "react";
import {Credit} from "./ApiBuilder";
import {cadence, count, friendly, pathName, type Details, type Form, type List, type Source} from "./apiSources";

type Props={
  source:Source; generation:string; list:List; duplicate:(form:Form)=>void;
  update:(list:List,deleted:boolean)=>void; refresh:()=>void;
};

export function ApiSourceDetail({source,generation,list,duplicate,update,refresh}:Props) {
  const [details,setDetails]=useState<Details>();
  const [error,fail]=useState("");
  const [confirm,setConfirm]=useState<"enable"|"delete">();
  const [busy,setBusy]=useState(false);
  const {id,name,host,revision,enabled,interval_seconds:seconds,references}=source;
  useEffect(()=>{
    let live=true;
    invoke<Details>("api_details",{generation,id}).then(d=>{
      if(!live)return;
      if(d.revision===revision)setDetails(d);
      else fail("Source changed. Refresh to review it again.");
    }).catch(e=>{if(live)fail(String(e));});
    return ()=>{live=false;};
  },[generation,id,revision]);
  async function change(action:"enable"|"disable"|"delete"){
    setBusy(true);fail("");
    const guard={id,revision,library_revision:list.library_revision};
    try {
      const next=await invoke<List>("api_"+action,{generation,guard,
        ...action==="enable"?{host}:action==="delete"?{storeRevision:list.store_revision}:{}});
      update(next,action==="delete");
    } catch(e){fail(String(e));}
    finally {setBusy(false);setConfirm(undefined);}
  }
  return <div className="api-work">
    <div className="api-heading">
      <div className="line"><h2>{name}</h2><span className="api-status" data-on={enabled}>{enabled?"Updates enabled":"Updates off"}</span></div>
      <p>{host} · Every {cadence(seconds)} · {count(source.field_count)}</p>
    </div>
    <div className="api-content">
      {list.saved===id && <p className="api-success" role="status">Source saved on this computer. Your draft is unchanged.</p>}
      {error && <div className="line"><p className="invalid" role="alert">{error}</p>
        <button onClick={()=>{fail("");refresh();}}>Refresh</button></div>}
      {details && <>
        <div><h3>Saved fields</h3><p>Linking API fields to meters isn’t available in this version of Studio.</p></div>
        <div className="api-card">{details.fields.map(field=><div className="api-value" key={JSON.stringify(field.path)}>
          <span>{(source.weather && friendly(field)) || pathName(field.path)}
            {source.weather && <small>{pathName(field.path)}</small>}</span>
          <output>{field.unit}</output></div>)}</div>
        <details className="api-request">
          <summary>Request settings</summary>
          <p>GET · {details.form.endpoint}</p>
          {details.form.query.map(([key,value])=><div key={key} className="line"><span>{key}</span><span>{value}</span></div>)}
        </details>
        {source.weather && <Credit/>}
        <p>{references.length?"Used in "+references.join(", "):"No saved setup uses this source."}</p>
        <div className="line">
          <button onClick={()=>duplicate({...details.form,name:name+" copy"})}>Duplicate and edit</button>
          {!enabled && !references.length && <button className="link remove" disabled={busy} onClick={()=>setConfirm("delete")}>Delete source</button>}
        </div>
      </>}
    </div>
    {confirm?<div className="api-confirm">
      <b>{confirm==="enable"?"Allow background requests?":"Delete "+name+"?"}</b>
      <p>{confirm==="enable"?"When a live meter needs data, the engine can contact "+host+" every "+cadence(seconds)+", even with Studio closed. Up to "+Math.ceil(86400/seconds)+" scheduled requests per day, plus tests and retries. Disable updates here at any time.":
        "This permanently removes the local connection and its selected fields."}</p>
      <div className="api-footer"><button disabled={busy} onClick={()=>setConfirm(undefined)}>Cancel</button>
        <button className="primary" disabled={busy} onClick={()=>change(confirm)}>{confirm==="enable"?"Allow live updates":"Delete permanently"}</button></div>
    </div>:<div className="api-footer">
      <small>{enabled?"Requests run only while a meter needs data.":"Testing and saving do not start polling."}</small>
      {enabled?<button disabled={busy} onClick={()=>change("disable")}>Disable live updates</button>:
        <button className="primary" disabled={busy||!details} onClick={()=>setConfirm("enable")}>Enable live updates</button>}
    </div>}
  </div>;
}
