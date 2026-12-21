import {invoke} from "@tauri-apps/api/core";
import {useEffect, useRef, useState} from "react";
import {temperatureField,cadence, count, destination, friendly, numeric, pathName, preset, splitQuery, validation,
  type Form, type List, type Node, type Page, type Pair} from "./apiSources";
import {ResponseBrowser} from "./ResponseBrowser";
import "./apiSources.css";

type Props = {
  generation:string; wash?:boolean; fixtures:boolean; initial?:Form; list:List;
  saved:(result:List,examples:Record<string,number>)=>void; refresh:()=>void;
};
type Step="connection"|"testing"|"fields"|"review";
type Session={editor:string; revision:number};

export function Credit() {
  return <p className="api-credit">Weather data by <a href="https://open-meteo.com/" target="_blank" rel="noreferrer">Open-Meteo</a>
    {" · "}<a href="https://creativecommons.org/licenses/by/4.0/" target="_blank" rel="noreferrer">CC BY 4.0</a>
    {" · "}Noncommercial demo. Values rounded to thousandths.</p>;
}

export function ApiBuilder({generation,wash,fixtures,initial,list,saved,refresh}:Props) {
  const [form,setForm]=useState<Form>(()=>initial??preset("weather"));
  const [step,setStep]=useState<Step>("connection");
  const [failure,fail]=useState("");
  const [nodes,setNodes]=useState<Node[]>([]);
  const [selected,select]=useState<number[]>([]);
  const [truncated,truncate]=useState(false);
  const [elapsed,setElapsed]=useState(0);
  const [saving,setSaving]=useState(false);
  const [editor]=useState(()=>Array.from(crypto.getRandomValues(new Uint32Array(4))).join("-"));
  const revision=useRef(0);
  const current=useRef<Session|null>(null);
  const view=useRef<HTMLDivElement>(null);
  const host=destination(form.endpoint);
  const issue=validation(form);
  const weather=form.weather;
  const sensor=fixtures && form.endpoint===preset("sensor").endpoint;
  const card=weather?"weather":sensor?"sensor":"custom";
  const cancel=(session:Session)=>invoke("api_test_cancel",{generation,session}).catch(()=>{});
  function release(){
    const session=current.current;
    current.current=null;
    if(session) void cancel(session);
  }
  useEffect(()=>()=>release(),[generation]);
  useEffect(()=>{if(view.current)view.current.scrollTop=0;},[step]);
  useEffect(()=>{
    if(failure)view.current?.querySelector('[role="alert"]')?.scrollIntoView({block:"nearest"});
  },[failure]);
  useEffect(()=>{
    if(step!=="testing")return;
    const start=performance.now();
    const id=setInterval(()=>setElapsed(performance.now()-start),100);
    return ()=>clearInterval(id);
  },[step]);
  function edit(){
    release(); setNodes([]);select([]);fail("");setStep("connection");
  }
  async function test(){
    if(issue || current.current)return;
    const session={editor,revision:++revision.current};
    const started=performance.now();
    current.current=session; fail(""); setStep("testing"); setElapsed(0);
    try {
      await invoke("api_test_start",{generation,session,host,form:{...form,name:form.name.trim()}});
      // The dialog can close before the engine acknowledges the start.
      if(current.current!==session){void cancel(session);return;}
      const rows:Node[]=[];
      let page=0;
      while(current.current===session){
        const result=await invoke<Page>("api_test_result",{generation,session,page});
        if(current.current!==session)return;
        if(result.kind==="pending"){
          await new Promise(resolve=>setTimeout(resolve,240));
          continue;
        }
        rows.push(...result.nodes);
        if(result.more){page++;continue;}
        setElapsed(result.elapsed_ms);truncate(result.truncated);setNodes(rows);
        select(weather?rows.flatMap((n,i)=>n.selectable && (!wash || temperatureField({weather},n,n.unit??""))?[i]:[]):[]);
        setStep("fields");
        return;
      }
    } catch(error){
      if(current.current===session){edit();fail("Test failed after "+Math.round(performance.now()-started)+" ms. "+String(error));}
    }
  }
  async function save(){
    const session=current.current;
    if(!session || !selected.length || saving)return;
    fail("");setSaving(true);
    try {
      const result=await invoke<List>("api_save",{generation,session,storeRevision:list.store_revision,selected});
      if(current.current===session){ release();saved(result,Object.fromEntries(selected.map(i=>[JSON.stringify(nodes[i].path),nodes[i].milli!]))); }
    } catch(error){
      if(current.current===session){fail(String(error));refresh();}
    } finally {setSaving(false);}
  }
  return <div className="api-work">
    <div className="api-heading">
      <h2>{initial?"Duplicate web API":"Add web API"}</h2>
      <ol aria-label="Source creation steps">{["Connection","Fields","Review"].map((name,i)=>{
        const active=step==="review"?2:step==="fields"?1:0;
        return <li key={name} aria-current={i===active?"step":undefined} data-done={i<active}>
          <span>{i<active?"✓":i+1}</span>{name}</li>;
      })}</ol>
    </div>
    <div className="api-content" ref={view}>
      {fixtures && <p className="api-demo">Simulation · Fixed example values and units. No network requests.</p>}
      {step==="connection" && <>
        <div className="api-presets">
          {(["weather","custom","sensor"] as const).map(mode=>mode!=="sensor" || fixtures ?
            <button key={mode} aria-pressed={mode===card} onClick={()=>{
              if(mode!==card){fail("");setForm(preset(mode));}
            }}>{mode==="weather"?"Weather":mode==="custom"?"Custom API":"Sensor example"}</button> : null)}
        </div>
        <Connection form={form} update={next=>{setForm(next);fail("");}}/>
        {issue && <p className="api-hint">{issue}</p>}
      </>}
      {step==="testing" && <div className="api-loading" role="status">
        <i/><h3>{fixtures?"Reading example":"Testing "+host}</h3>
        <p>{(elapsed/1000).toFixed(1)} s · You can cancel at any time.</p>
      </div>}
      {step==="fields" && <>
        <div className="line api-success"><strong>{fixtures?"Example loaded":"HTTP 200"} · {elapsed} ms</strong><span>{host}</span></div>
        <div><h3>Choose numeric fields</h3>
          <p>{weather?wash?"Temperature is enough for a wash. Review the selected field below.":"Current conditions are selected. Precipitation covers 15 minutes.":"Pick numbers from the response. Text and other values cannot drive layers."}</p></div>
        <ResponseBrowser nodes={nodes} weather={weather} selected={selected} change={select} truncated={truncated}/>
      </>}
      {step==="review" && <>
        <div><h3>{form.name}</h3><p>GET · {host} · Every {cadence(form.interval_seconds)} · Up to {Math.ceil(86400/form.interval_seconds)} scheduled requests/day</p></div>
        <div className="api-card">{selected.map(i=><div key={i} className="api-value">
          <span>{(weather && friendly(nodes[i])) || pathName(nodes[i].path)}
            {weather && <small>{pathName(nodes[i].path)}</small>}</span>
          <output>{numeric(nodes[i])}</output>
        </div>)}</div>
        <p>These are example values. Studio saves the request settings and selected field paths on this computer. Response data is discarded.</p>
        <div className="api-note"><b>Live updates start off</b>
          <p>Enable them separately after saving. This leaves your draft and keyboard unchanged.</p></div>
        {weather && <Credit/>}
      </>}
      {failure && <p className="invalid" role="alert">{failure}</p>}
    </div>
    <div className="api-footer">
      {step==="connection" && <button className="primary" disabled={!!issue} onClick={test}>
        {fixtures?"Test with example data":host?"Send one request to "+host:"Test connection"}</button>}
      {step==="testing" && <button onClick={edit}>Cancel test</button>}
      {step==="fields" && <>
        <button onClick={edit}>Edit connection</button>
        <button className="primary" disabled={!selected.length} onClick={()=>setStep("review")}>Review {count(selected.length)} →</button>
      </>}
      {step==="review" && <>
        <button disabled={saving} onClick={()=>{fail("");setStep("fields");}}>Back to fields</button>
        <button disabled={saving} className="primary" onClick={save}>{saving?"Saving…":"Save source"}</button>
      </>}
    </div>
  </div>;
}

function Connection({form,update}:{form:Form;update:(form:Form)=>void}) {
  const {query,weather}=form;
  const patch=(values:Partial<Form>)=>update({...form,...values});
  const pair=(key:string)=>({
    value:query.find(([k])=>key===k)?.[1]??"",
    onChange:(e:{target:{value:string}})=>patch({query:[...query.filter(([k])=>key!==k),[key,e.target.value]]}),
  });
  function change(i:number,c:number,value:string){
    const next=query.slice();
    next[i]=[...query[i]];next[i][c]=value;
    patch({query:next});
  }
  const times=[60,300,900,1800,3600,21600,86400];
  if (!times.includes(form.interval_seconds))times.push(form.interval_seconds);
  return <>
    <div className="api-grid">
      <label>Source name<input value={form.name} placeholder="Name your source" maxLength={128} onChange={e=>patch({name:e.target.value})}/></label>
      <label>Refresh interval<select value={form.interval_seconds} onChange={e=>patch({interval_seconds:Number(e.target.value)})}>
        {times.map(t=><option key={t} value={t}>Every {cadence(t)}</option>)}
      </select></label>
    </div>
    {weather ? <>
      <div className="api-note">
        <div className="line"><b>Current weather</b><span>Open-Meteo</span></div>
        <p>Temperature, humidity and precipitation. Berlin is the example location. Change both coordinates to use another location.</p>
      </div>
      <div className="api-grid">
        <label>Latitude<input {...pair("latitude")}/></label>
        <label>Longitude<input {...pair("longitude")}/></label>
        <label>Temperature<select {...pair("temperature_unit")}><option value="celsius">Celsius · °C</option><option value="fahrenheit">Fahrenheit · °F</option></select></label>
        <label>Precipitation<select {...pair("precipitation_unit")}><option value="mm">Millimeters · mm</option><option value="inch">Inches · in</option></select></label>
      </div>
      <Credit/>
    </> : <>
      <label>HTTPS URL<input placeholder="https://example.org/readings" autoComplete="off" spellCheck={false}
        value={form.endpoint} onChange={e=>{
          const endpoint=e.target.value;
          // Split a pasted URL immediately. Let a typed query finish before moving it.
          patch(endpoint.length>form.endpoint.length+1?splitQuery(endpoint,query):{endpoint});
        }} onBlur={e=>patch(splitQuery(e.target.value,query))}/></label>
      <div className="api-params">
        <div className="line"><b>Query parameters</b><button className="link" disabled={query.length>=64} onClick={()=>patch({query:[...query,["",""]]})}>+ Add parameter</button></div>
        {query.map(([name,value]:Pair,i)=><div key={i}>
          <input aria-label={"Parameter name "+(i+1)} placeholder="Name" value={name} maxLength={256} onChange={e=>change(i,0,e.target.value)}/>
          <input aria-label={"Parameter value "+(i+1)} placeholder="Value" value={value} maxLength={2048} onChange={e=>change(i,1,e.target.value)}/>
          <button aria-label={"Remove parameter "+(i+1)} onClick={()=>patch({query:query.filter((_,k)=>i!==k)})}>×</button>
        </div>)}
      </div>
      <p>Public JSON APIs only. Leave out passwords, tokens and API keys.</p>
    </>}
    <div className="api-destination">
      <b>GET</b><span>{destination(form.endpoint)||"Public HTTPS host"}</span>
      <small>{weather?"Coordinates, units and requested conditions":"Path and "+query.length+" query parameters"} · {Math.ceil(86400/form.interval_seconds)} scheduled requests/day with continuous use</small>
    </div>
  </>;
}
