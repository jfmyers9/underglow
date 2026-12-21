import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import berlin from "../../tests/fixtures/open_meteo_current.json";
import { Credit } from "./ApiBuilder";
import { cadence, preferredWeather, weatherChoice, type Details, type List, type WeatherChoice } from "./apiSources";
import { Dialog } from "./Dialog";
import type { Draft, Edit } from "./draft";

type Props = {
  generation:string|null; draft:Draft; close:()=>void; setup:()=>void; error:string;
  edit:(edit:Edit)=>Promise<Draft|undefined>;
};

export function TemperatureWash({generation,draft,setup,close,error,edit}:Props) {
  const [options,setOptions]=useState<WeatherChoice[]>();
  const [selection,select]=useState<string>();
  const [revision,refresh]=useState(0);
  const [issue,report]=useState("");
  const [busy,wait]=useState(false);
  const choice=options?.find(c=>c.source.id===selection);
  useEffect(()=>{
    let active=true;
    setOptions(undefined); select(undefined); report("");
    if (!generation) return;
    async function load() {
      const list=await invoke<List>("api_list",{generation});
      const matches:WeatherChoice[]=[];
      for (const source of list.sources.filter(s=>s.weather)) {
        if (!active) return;
        const details=await invoke<Details>("api_details",{generation,id:source.id});
        if (source.revision!==details.revision) throw Error("A connection changed. Refresh the list.");
        const option=weatherChoice(source,details);
        if (option) matches.push(option);
      }
      if (active) {setOptions(matches);select(preferredWeather(matches));}
    }
    load().catch(e=>{if(active)report(String(e));});
    return ()=>{active=false;};
  },[generation,revision]);

  async function create(saved?:WeatherChoice) {
    if (busy) return;
    wait(true);
    try {
      if (saved) {
        const current=await invoke<List>("api_list",{generation});
        if (!current.sources.some(s=>s.id===saved.source.id && s.revision===saved.source.revision)) {
          report("This connection changed. Refresh before creating the draft.");
          return;
        }
      }
      const next=await edit({kind:"temperature-wash",connection_id:saved?.source.id??"example:berlin",
        field:saved?{field_id:saved.field.id,unit:saved.field.unit!,example:null}:
          {field_id:"temperature_2m",unit:berlin.current_units.temperature_2m,example:null}});
      if(next)close();
    } catch(e) {report(String(e));}
    finally {wait(false);}
  }
  return <Dialog title="Temperature wash" close={()=>{if(!busy)close();}}>
    <div className="wash-options" inert={busy}>
      <div className="wash-strip" aria-hidden="true"/>
      <p>One color across the entire keyboard, with five editable temperature stops.</p>
      {draft.dirty && <p className="shared">Starting a draft replaces your unsaved edits. Undo restores them.</p>}
      {!generation?<p>Connect to a compatible engine to use saved weather.</p>:
        issue?<p role="alert" className="invalid">{issue} <button className="link" onClick={()=>refresh(n=>n+1)}>Refresh</button></p>:
        !options?<p role="status">Checking saved weather connections…</p>:
        options.length===0?<p>No saved Open-Meteo temperature field yet.</p>:
        <>
          <b>Weather connection</b>
          {options.map(({source,field,location})=><button key={source.id} aria-pressed={selection===source.id}
            className="wash-source" onClick={()=>select(source.id)}>
            <span>{source.name}{source.used_by_active?" · Current setup":""}</span>
            <small>{location} · {field.unit} · Every {cadence(source.interval_seconds)} · {source.enabled?"Enabled":"Updates off"}</small>
          </button>)}
          {choice && !choice.source.enabled && <p>Updates are off. Simulate a temperature or enable updates in Sources.</p>}
          <button className="primary" disabled={!choice} onClick={()=>create(choice)}>Create draft</button>
        </>}
      {error && <p className="invalid" role="alert">{error}</p>}
      <div className="line">
        <button disabled={!generation} onClick={setup}>Set up weather</button>
        <button onClick={()=>create()}>Try example</button>
      </div>
      <p>Try the recorded Berlin reading of {berlin.current.temperature_2m} °C offline. Link a saved field before saving.</p>
      <Credit/>
      <button className="link" onClick={close}>Cancel</button>
    </div>
  </Dialog>;
}
