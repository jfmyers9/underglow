import {useEffect,useRef,useState} from "react";
import {invoke} from "@tauri-apps/api/core";
import {ResponseBrowser} from "./ResponseBrowser";
import {count,pathName} from "./apiSources";
import {nativeValue} from "./signals";
import {formats,output,preset,problem,type Commands,type CommandForm,type Receipt} from "./commandSources";
import "./commandSources.css";

function Pick({folder=false,change}:{folder?:boolean;change:(path:string)=>void}){
  const [failure,report]=useState("");
  return <><button className="link" onClick={async()=>{
    report("");
    try{const path=await invoke<string|null>("command_pick",{folder});if(path)change(path);}
    catch{report("Could not open the system picker.");}
  }}>{folder?"Choose folder":"Choose program"}</button>{failure&&<p className="invalid">{failure}</p>}</>;
}

function Program({form,change}:{form:CommandForm;change:(f:Partial<CommandForm>)=>void}){
  const fmt=form.format;
  return <>
    <p className="api-demo">Programs can change files and use your network. Choose a trusted executable. Keep passwords and tokens out of arguments.</p>
    <div className="line"><label htmlFor="command-program">Program path</label><Pick change={program=>change({program})}/></div>
    <input id="command-program" spellCheck={false} value={form.program} placeholder="/usr/bin/printf" onChange={e=>change({program:e.target.value})}/>
    <div className="command-args">
      <div className="line"><strong>Arguments</strong><button className="link" disabled={form.args.length>=64} onClick={()=>change({args:[...form.args,""]})}>+ Add argument</button></div>
      {form.args.map((arg,i)=><div key={i}>
        <span>{i+1}</span><input spellCheck={false} aria-label={"Argument "+(i+1)} value={arg} placeholder="Empty argument"
          onChange={e=>change({args:form.args.map((a,j)=>i===j?e.target.value:a)})}/>
        <button aria-label={"Remove argument "+(i+1)} onClick={()=>change({args:form.args.filter((_,j)=>i!==j)})}>×</button>
      </div>)}
      <p>One literal argument per row. Spaces stay together. No shell expansion.</p>
    </div>
    <label>Working directory<input value={form.working_dir} spellCheck={false} onChange={e=>change({working_dir:e.target.value})}/></label>
    <label>Read output as<select value={fmt.kind} onChange={e=>change({format:output(e.target.value)})}>
      {Object.entries(formats).map(([key,label])=><option value={key} key={key}>{label}</option>)}</select></label>
    {fmt.kind==="number" && <label>Exact suffix (optional)<input placeholder="e.g. %" maxLength={32} value={fmt.suffix} onChange={e=>change({format:{...fmt,suffix:e.target.value}})}/></label>}
    {fmt.kind==="lines" && <p>Only the number of nonblank lines is shown. An empty result counts as zero.</p>}
    {fmt.kind==="json" && <p>Pick numeric fields from the response. String values and sensitive branches stay hidden.</p>}
    {fmt.kind==="table" && <label>Separate columns by<select value={fmt.tabs?"tabs":"spaces"} onChange={e=>change({format:{...fmt,tabs:e.target.value==="tabs"}})}><option value="spaces">Whitespace</option><option value="tabs">Tabs only</option></select></label>}
    {(fmt.kind==="table"||fmt.kind==="lines") && <label className="command-option"><input type="checkbox" checked={fmt.header} onChange={e=>change({format:{...fmt,header:e.target.checked}})}/>{fmt.kind==="lines"?"Skip the first nonblank line":"First row contains column names"}</label>}
    {fmt.kind==="table" && <><label className="command-option"><input type="checkbox" checked={fmt.keyed} onChange={e=>change({format:{...fmt,keyed:e.target.checked}})}/>Show and match unique names in the first column</label>
      {(!fmt.keyed||!fmt.header)&&<p>Numbered positions start at 0. If rows or columns move, a position may point to a different value.</p>}</>}
  </>;
}

export function useCommandTest(generation:string){
  const active=useRef<string|undefined>(undefined);
  const [busy,wait]=useState(false);
  const [receipt,show]=useState<Receipt>();
  const [error,report]=useState("");
  function release(){
    const session=active.current;
    active.current=undefined;
    if(session)void invoke("command_cancel",{generation,session}).catch(()=>{});
  }
  useEffect(()=>release,[generation]);
  function reset(){release();wait(false);report("");show(undefined);}
  async function run(revision:string,form?:CommandForm,id?:string,example=false){
    reset();wait(true);
    const session=Array.from(crypto.getRandomValues(new Uint32Array(4))).join("-");
    active.current=session;
    try{
      let result=example?await invoke<Receipt>("command_example",{generation,form}):
        await invoke<Receipt>("command_test",{generation,session,form:form??null,id:id??null,revision});
      while(result.state==="running" && active.current===session){
        await new Promise(resolve=>setTimeout(resolve,150));
        if(active.current!==session)return;
        result=await invoke<Receipt>("command_result",{generation,session});
      }
      if(active.current!==session)return;
      if(result.state==="failed")throw Error(result.reason);
      show(result);
      return result;
    }catch(e){if(active.current===session)report(String(e));}
    finally{if(active.current===session)wait(false);}
  }
  return {active,busy,receipt,error,report,reset,run};
}

export function CommandBuilder({generation,list,initial,saved,refresh}:{
  generation:string;list:Commands;initial?:CommandForm;saved:(id:string,values:(number|null)[])=>void;refresh:()=>void
}){
  const [form,set]=useState(()=>initial??preset(true));
  const [selected,select]=useState<number[]>([]);
  const [saving,save]=useState(false);
  const {active,busy,receipt,error,report,reset,run}=useCommandTest(generation);
  const disk=form.format.kind==="disk";
  const issue=problem(form);
  const example=receipt?.state==="example";
  const nodes=receipt?.nodes??[];
  const change=(f:Partial<CommandForm>)=>{report("");set({...form,...f});};
  async function test(offline=false){
    const next=await run(list.revision,{...form,name:form.name.trim()},undefined,offline);
    const first=next?.nodes.findIndex(n=>n.selectable)??-1;
    select(first>=0 && (disk||next?.nodes.length===1)?[first]:[]);
  }
  async function commit(){
    const session=active.current;
    if(!session||saving)return;
    save(true);
    try{
      const result=await invoke<{saved:string}>("command_save",{generation,session,selected});
      if(active.current!==session)return;
      active.current=undefined;
      saved(result.saved,selected.map(i=>nodes[i].milli));
    }catch(e){report(String(e));refresh();save(false);}
  }
  const mount=form.folder ?? (navigator.platform.startsWith("Mac")?"Data volume · /System/Volumes/Data":"Root filesystem · /");
  return <div className="api-work command-work">
    <div className="api-heading">
      <h2>{receipt?form.name:initial?"Duplicate command":"Add command"}</h2>
      <ol>{["Configure","Choose fields","Allow runs"].map((s,i)=><li key={s} aria-current={i===(receipt?1:0)?"step":undefined} data-done={receipt&&i===0}><span>{i+1}</span>{s}</li>)}</ol>
    </div>
    <div className="api-content" key={busy?"busy":receipt?"fields":"form"}>
      {busy?<div role="status" className="api-loading"><i/><p>Checking the command and waiting for the test…</p></div>:receipt?<>

        <div className={example||receipt.fixture?"api-demo":"api-success"}>{example||receipt.fixture?"Example data · no program ran":"One-time test complete · live runs off"}</div>
        <div><h3>Choose numeric fields</h3><p>{disk?receipt.mount??mount:form.program}</p></div>
        {form.format.kind==="json"?<ResponseBrowser key={active.current} nodes={nodes} weather={false} selected={selected} change={select} truncated={receipt.truncated}/>:
          <div className="api-tree">{nodes.map((n,i)=><label key={i} className="api-row" data-selected={selected.includes(i)} data-available={n.selectable}>
            <input type="checkbox" checked={selected.includes(i)} disabled={!n.selectable||(!selected.includes(i)&&selected.length===32)}
              onChange={()=>select(selected.includes(i)?selected.filter(j=>j!==i):[...selected,i])}/>
            <span>{pathName(n.path)}</span><output>{nativeValue(n.milli,n.unit??"")}</output>
          </label>)}</div>}
        {form.format.kind==="table" && receipt.truncated && <p>Showing the first 100 numbers. Narrow the command output to see other fields.</p>}
        {!nodes.some(n=>n.selectable)&&<p role="alert" className="invalid">No numeric fields found. Check the output format.</p>}
        <p>{example?"Run a reviewed test before saving.":count(selected.length)+" selected. Change selections without another run. Saving keeps live runs off."}</p>
      </>:<>
        <div className="api-presets">{["Disk usage","Custom program"].map((label,i)=><button key={label} aria-pressed={disk===(i===0)}
          onClick={()=>{if(disk!==(i===0))set(preset(i===0));}}>{label}</button>)}</div>
        <label>Source name<input maxLength={128} value={form.name} placeholder="e.g. Build queue" onChange={e=>change({name:e.target.value})}/></label>
        {disk?<div className="api-note"><h3>{mount}</h3><p>Read space used (%) and available space (GiB) from the system df utility. No files are listed.</p>
          <div className="line"><Pick folder change={folder=>change({folder})}/>
            {form.folder&&<button className="link" onClick={()=>change({folder:null})}>Use default</button>}</div>
        </div>:
          <Program form={form} change={change}/>}
        <div className="api-grid">
          <label>Interval (seconds)<input type="number" min={10} max={86400} value={form.interval_seconds||""} onChange={e=>change({interval_seconds:Number(e.target.value)})}/></label>
          <label>Timeout (seconds)<input type="number" min={1} max={10} value={form.timeout_seconds||""} onChange={e=>change({timeout_seconds:Number(e.target.value)})}/></label>
        </div>
        <p>{issue||"Approve each test separately. Live runs need a second approval and a request for readings."}</p>
        {list.fixture&&<p className="api-demo">Simulator · Run once uses recorded data.</p>}
      </>}
      {error&&<p role="alert" className="invalid">{error}</p>}
    </div>
    <div className="api-footer">
      {busy?<button onClick={reset}>Cancel test</button>:receipt?<><button disabled={saving} onClick={reset}>Back</button>
        {example?<button className="primary" onClick={()=>test()}>Run once</button>:<button className="primary" disabled={saving||!selected.length} onClick={commit}>Save source</button>}</>:
      <><button disabled={!!issue} onClick={()=>test(true)}>Try example data</button><button className="primary" disabled={!!issue} onClick={()=>test()}>Run once</button></>}
    </div>
  </div>;
}
