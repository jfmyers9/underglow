import {useEffect,useState} from "react";
import {invoke} from "@tauri-apps/api/core";
import {useCommandTest} from "./CommandBuilder";
import {cadence} from "./apiSources";
import {nativeValue} from "./signals";
import {fieldName,type CommandField,type CommandForm,type Commands,type CommandSource} from "./commandSources";

type Reading={key:{field_id:string};value_milli:number|null;health:string;reason?:string;age_ms:number|null;next_run_ms?:number;revision:string};
export function CommandDetail({source,list,generation,values,refresh,select,duplicate,remove,used}:{
  source:CommandSource;list:Commands;generation:string;values?:(number|null)[];
  refresh:()=>void;select:(field:CommandField)=>void;duplicate:(form:CommandForm)=>void;remove:()=>void;used:boolean
}){
  const id=source.connection_id;
  const args={generation,id};
  const {busy,run,reset,error,report,receipt}=useCommandTest(generation);
  const [waiting,wait]=useState(false);
  const [details,show]=useState<CommandForm>();
  const [preview,watch]=useState(false);
  const [readings,read]=useState<Reading[]>([]);
  const [deleting,confirm]=useState(false);
  const [tested,mark]=useState(source.tested);
  const pending=busy||waiting;
  const enabled=source.approved;
  useEffect(()=>{
    if(!preview||!enabled){read([]);return;}
    let active=true;
    let timer:number;
    async function poll(){
      try{
        if(document.visibilityState==="visible"){
          const result=await invoke<{fields:Reading[]}>("command_read",{generation,id});
          if(!active)return;
          const failure=result.fields.find(f=>f.revision!==source.execution_revision||(!f.next_run_ms&&f.next_run_ms!==0));
          if(failure)throw Error("Runs stopped. Review and test again. "+(failure.reason??""));
          read(result.fields);
        }else read([]);
        if(active)timer=window.setTimeout(poll,1000);
      }catch(e){if(active){report(String(e));watch(false);refresh();}}
    }
    void poll();
    return ()=>{active=false;clearTimeout(timer);};
  },[id,enabled,preview,generation,source.execution_revision]);
  async function action(name:"allow"|"details"|"stop"|"delete"){
    wait(true);report("");
    try{
      if(name==="details"){
        const reply=await invoke<{form:CommandForm;revision:string}>("command_details",args);
        if(reply.revision!==source.revision)throw Error("Source changed. Review again.");
        show(reply.form);
      }else if(name==="delete"){
        await invoke("command_delete",{...args,revision:list.revision,libraryRevision:list.library_revision});
        remove();
      }else{
        if(name==="stop")watch(false);
        await invoke("command_"+name,args);
        mark(false);reset();refresh();
      }
    }catch(e){report(String(e));refresh();}
    finally{wait(false);}
  }
  const first=readings[0];
  return <div className="api-work command-work">
    <div className="api-heading">
      <div className="line"><h2>{source.name}</h2><span className="api-status" data-on={enabled}>{enabled?"Approved":tested?"Tested · runs off":"Runs off"}</span></div>
      <p>{source.format==="disk"?"Disk usage":"Custom program"} · Every {cadence(source.interval_seconds)} on demand · {source.timeout_seconds} s timeout</p>
    </div>
    <div className="api-content">
      <div className="api-note">
        <h3>{preview?(list.fixture?"Example readings":"Live readings"):enabled?"Approved for this session":tested?"Ready for approval":"Review required"}</h3>
        <p>{enabled?preview?(first?.age_ms!=null?"Updated "+Math.floor(first.age_ms/1000)+" s ago · next run in "+Math.ceil((first.next_run_ms??0)/1000)+" s":"Waiting for readings…"):
          "Show readings to request updates here. The editor and active lighting can also request updates.":tested?"Allow live runs to request updates. Approval expires when the engine stops.":"Run a one-time test before approving this source."}</p>
        {!enabled && source.reason && <p>{source.reason.replaceAll("_"," ")}</p>}
        {source.hardware && <p>Keyboard lighting is requesting this command. Stopping runs turns off its layers until you approve and resume again.</p>}
        {enabled&&<button onClick={()=>watch(!preview)}>{preview?"Hide readings":"Show readings"}</button>}
        {list.fixture&&<p>Simulator · No program will run.</p>}
      </div>
      {(error||busy)&&<p role="status" className={error?"invalid":""}>{error||"Waiting for the reviewed test…"}</p>}
      <h3>{preview?"Fields":receipt||values?"Fields · test values":"Fields"}</h3>
      <div className="api-card">{source.fields.map((f,i)=>{
        const r=readings.find(v=>v.key.field_id===f.field_id);
        const example=receipt?.nodes.find(n=>JSON.stringify(n.path)===f.selector)?.milli??
          (f.selector==="used_percent"?receipt?.nodes[0]?.milli:f.selector==="available_gib"?receipt?.nodes[1]?.milli:undefined)??values?.[i];
        return <div className="api-value" key={f.field_id}>
          <span>{fieldName(f)}</span>
          <output>{preview&&r?.value_milli==null?r?.reason??"Running…":nativeValue(preview?r?.value_milli:example,f.unit)}</output>
          <button disabled={pending} onClick={()=>select(f)}>Use field</button>
        </div>;
      })}</div>
      <p>Use a field to create a signal or layer. Start live preview in the editor to request updates.</p>
      <p>{source.references.length?"Saved setups · "+source.references.join(", "):"No saved setups use this source."}</p>
      {!details?<button onClick={()=>action("details")} disabled={pending}>View command details</button>:
        <div className="api-note command-details">
          <h3>Local command</h3>
          <code>{JSON.stringify(details.program)}</code>
          {details.args.map((arg,i)=><code key={i}>Argument {i+1} · {JSON.stringify(arg)}</code>)}
          <code>Folder · {details.working_dir}</code>
          <p>Output · {details.format.kind} · Minimal environment, C locale</p>
          <button disabled={pending} onClick={()=>duplicate({...details,name:(source.name+" copy").slice(0,128)})}>Duplicate and edit</button>
        </div>}
      {used||source.references.length?<p>Remove all references before deleting this source.</p>:!enabled&&
        (deleting?<div className="line"><button onClick={()=>confirm(false)}>Keep source</button><button disabled={pending} onClick={()=>action("delete")}>Confirm deletion</button></div>:
        <button className="link remove" disabled={pending} onClick={()=>confirm(true)}>Delete source</button>)}
    </div>
    <div className="api-footer">
      {enabled?<button onClick={()=>action("stop")}>Stop live runs</button>:busy?<button onClick={()=>{reset();mark(false);}}>Cancel test</button>:<>
        <button disabled={waiting} onClick={async()=>{mark(false);if(await run(list.revision,undefined,id))mark(true);refresh();}}>Run once</button>
        <button className="primary" disabled={!tested||waiting} onClick={()=>action("allow")}>Allow live runs</button></>}
    </div>
  </div>;
}
