import {invoke} from "@tauri-apps/api/core";
import {useEffect,useState} from "react";
import {Credit} from "./ApiBuilder";
import {weatherChoice,cadence, count, friendly, pathName, type Details, type Form, type List, type Source} from "./apiSources";

type Props={
  choose?:(field:Details["fields"][number])=>void;
  inDraft:number;
  wash?:(field:Details["fields"][number])=>Promise<boolean>;
  dashboard?:(fields:Details["fields"])=>Promise<boolean>;
  dirty:boolean;configure:boolean;
  source:Source; generation:string; list:List; duplicate:(form:Form)=>void;
  update:(list:List,deleted:boolean)=>void; refresh:()=>void;
};

export function ApiSourceDetail({wash,dashboard,dirty,configure,choose,inDraft,source,generation,list,duplicate,update,refresh}:Props) {
  const [details,setDetails]=useState<Details>();
  const [error,fail]=useState("");
  const [confirm,setConfirm]=useState<"enable"|"delete">();
  const [busy,setBusy]=useState(false);
  const {id,name,host,revision,enabled,interval_seconds:seconds,references}=source;
  const [title,rename]=useState(name);
  const [interval,setIntervalSeconds]=useState(seconds);
  const changed=interval!==seconds;
  useEffect(()=>{
    let live=true;
    invoke<Details>("api_details",{generation,id}).then(d=>{
      if(!live)return;
      if(d.revision===revision)setDetails(d);
      else fail("Source changed. Refresh to review it again.");
    }).catch(e=>{if(live)fail(String(e));});
    return ()=>{live=false;};
  },[generation,id,revision]);
  async function change(action:"enable"|"disable"|"delete"|"configure"){
    setBusy(true);fail("");
    const guard={id,revision,library_revision:list.library_revision};
    try {
      const next=await invoke<List>("api_"+action,{generation,guard,
        ...action==="configure"?{name:title.trim(),intervalSeconds:interval}:action==="enable"?{host}:action==="delete"?{storeRevision:list.store_revision}:{}});
      update(next,action==="delete");
    } catch(e){fail(String(e));}
    finally {setBusy(false);setConfirm(undefined);}
  }
  const temperature=details && weatherChoice(source,details);
  const weather=source.weather && details && dashboard?
    ["Temperature","Humidity","Precipitation"].flatMap(name=>details.fields.filter(f=>friendly(f)===name && f.unit)):[];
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
        {temperature && wash && <div className="api-note">
          <h3>Temperature wash</h3>
          <p>{temperature.location} · {temperature.field.unit} · Entire keyboard</p>
          <p>{enabled?"Uses live weather.":"Updates are off. You can still simulate a reading."}
            {dirty?" Replaces your unsaved draft. Undo restores it.":" Starts a new draft."}</p>
          <button className="primary" disabled={busy || !!confirm} onClick={async()=>{
            setBusy(true);
            if(!await wash(temperature.field)){setBusy(false);fail("Could not create the temperature wash. Check your draft and retry.");}
          }}>Create temperature wash</button>
        </div>}
        {weather.length===3 && dashboard && <div className="api-note">
          <h3>Weather dashboard</h3>
          <p>Temperature on F1–F12, humidity on 1–0 and precipitation on the arrows.</p>
          <p>{enabled?"Uses live updates.":"Enable updates for live data."} {dirty?"Replaces your unsaved draft. Undo restores it.":"Starts a new draft."}</p>
          <button className="primary" disabled={busy || !!confirm} onClick={async()=>{
            setBusy(true);
            if(!await dashboard(weather)){setBusy(false);fail("Could not create the dashboard. Check your draft and retry.");}
          }}>Create weather dashboard</button>
        </div>}
        <div><h3>Saved fields</h3><p>{choose?"Choose a field to set its range and preview it on the keyboard.":"Update the engine to use these fields in Studio."}</p></div>
        <div className="api-card">{details.fields.map(field=><div className="api-value" key={JSON.stringify(field.path)}>
          <span>{(source.weather && friendly(field)) || pathName(field.path)}
            {source.weather && <small>{pathName(field.path)}</small>}</span>
          <output>{field.unit}</output>
          {choose && <button aria-label={"Use field "+pathName(field.path)} disabled={busy || !!confirm} onClick={()=>choose(field)}>Use field</button>}</div>)}</div>
        {configure && <details className="api-request">
          <summary>Edit shared settings</summary>
          <label>Source name<input maxLength={128} value={title} onChange={e=>rename(e.target.value)}/></label>
          <label>Refresh interval<select value={interval} onChange={e=>setIntervalSeconds(Number(e.target.value))}>
            {[...new Set([60,300,900,1800,3600,21600,86400,seconds])].map(t=><option key={t} value={t}>Every {cadence(t)}</option>)}
          </select></label>
          <p>{references.length?"Affects "+references.join(", ")+".":"Changes this local connection."}</p>
          {changed && <p className="shared">Changing the interval turns updates off for every setup. Enable again to approve the new schedule.</p>}
          <button disabled={!title.trim() || (!changed && title.trim()===name) || busy || !!confirm}
            onClick={()=>change("configure")}>Save shared settings</button>
        </details>}
        <details className="api-request">
          <summary>Request settings</summary>
          <p>GET · {details.form.endpoint}</p>
          {details.form.query.map(([key,value])=><div key={key} className="line"><span>{key}</span><span>{value}</span></div>)}
        </details>
        {source.weather && <Credit/>}
        <p>{inDraft?"Used by "+inDraft+" signal"+(inDraft===1?"":"s")+" in this draft. ": ""}{references.length?"Used in "+references.join(", "):"No saved setup uses this source."}</p>
        <div className="line">
          <button disabled={busy || !!confirm} onClick={()=>duplicate({...details.form,name:name+" copy"})}>Duplicate and edit</button>
          {!enabled && !inDraft && !references.length && <button className="link remove" disabled={busy} onClick={()=>setConfirm("delete")}>Delete source</button>}
        </div>
      </>}
    </div>
    {confirm?<div className="api-confirm">
      <b>{confirm==="enable"?"Allow background requests?":"Delete "+name+"?"}</b>
      <p>{confirm==="enable"?"When a live layer needs data, the engine can contact "+host+" every "+cadence(seconds)+", even with Studio closed. Up to "+Math.ceil(86400/seconds)+" scheduled requests per day, plus tests and retries. Disable updates here at any time.":
        "This permanently removes the local connection and its selected fields."}</p>
      <div className="api-footer"><button disabled={busy} onClick={()=>setConfirm(undefined)}>Cancel</button>
        <button className="primary" disabled={busy} onClick={()=>change(confirm)}>{confirm==="enable"?"Allow live updates":"Delete permanently"}</button></div>
    </div>:<div className="api-footer">
      <small>{enabled?"Requests run only while a layer needs data.":"Testing and saving do not start polling."}</small>
      {enabled?<button disabled={busy} onClick={()=>change("disable")}>Disable live updates</button>:
        <button className="primary" disabled={busy||!details} onClick={()=>setConfirm("enable")}>Enable live updates</button>}
    </div>}
  </div>;
}
