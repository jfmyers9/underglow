import { needsUnitReview } from "./scale";
import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { CommandBuilder } from "./CommandBuilder";
import { CommandDetail } from "./CommandDetail";
import {fieldName,type Commands,type CommandField,type CommandForm} from "./commandSources";
import { ApiBuilder } from "./ApiBuilder";
import { ApiSourceDetail } from "./ApiSourceDetail";
import { count, friendly, temperatureField, partName, pathName, type Details, type Form, type List, type Source } from "./apiSources";
import { Dialog } from "./Dialog";
import { linkSignal, UnitReview, VisualizationPicker } from "./VisualizationPicker";
import type { Destination, ApiSignal, FieldSettings, Draft, Edit, Key, Layer, Signal } from "./draft";
import { NativeFields, EditFieldSignal, fieldKey, RangeFields, SignalFields } from "./Inspector";
import { FieldPreview, SignalPreview } from "./SignalPreview";
import { layerInputs, nativeBounds, type ApiReading, display, labels, metrics, override, range, signalRange, type Metric, type SourceReading } from "./signals";

const descriptions: Record<Metric, string> = {
  "cpu.usage": "Overall processor use across all cores.",
  "memory.usage": "Physical RAM in use as a percentage of total RAM. Excludes swap.",
  "battery.level": "Remaining capacity as a percentage of full capacity.",
  "battery.charging": "Reports whether the battery is charging.",
};
function uniqueName(draft: Draft, metric: Metric) {
  const base = labels[metric];
  let name = base;
  for (let i = 2; draft.signals.some(s => s.name === name); i++) name = base + " " + i;
  return name;
}

type Props = {
  battery:()=>void; visualizations:()=>void;
  commandSample:(signal:Draft["command_signals"][number])=>ApiReading; commands:boolean;changed:()=>void;
  focus:(id?:string)=>void; apiReadings:boolean; apiSample:(signal:ApiSignal)=>ApiReading;
  api:boolean; apiActivation:boolean; fixtures:boolean; weather?:boolean; wash?:boolean;
  draft: Draft; keys: Key[]; generation: string | null; error: string;
  initial?: string; bind?: Layer; sample: (metric: Metric) => SourceReading;
  edit: (edit: Edit) => Promise<Draft | undefined>; close: () => void;
};

export function Sources(props: Props) {
  const { draft, initial, sample, close } = props;
  const [id, select] = useState(initial);
  const [metric, choose] = useState<Metric>("cpu.usage");
  const [example,setExample]=useState<{source:string;values:Record<string,number>}>();
  const [chosen,pick]=useState<Details["fields"][number]>();
  function open(next?:string){pick(undefined);chooseCommand(undefined);setPage(next);}
  const [page, setPage] = useState<string | undefined>(props.weather ? "new" : undefined);
  const [copy, setCopy] = useState<Form>();
  const [list, setList] = useState<List>();
  const [problem, report] = useState("");
  const [reload, refresh] = useState(0);
  const { api, fixtures, generation } = props;
  useEffect(() => {
    if (!api || !generation) return;
    let mounted = true;
    report("");
    invoke<List>("api_list", {generation}).then(data => {
      if (!mounted) return;
      setList(data);
      if (page && page !== "new" && !data.sources.some(s => s.id === page)) open(undefined);
    }).catch(e => {if (mounted) report(String(e));});
    return () => {mounted = false;};
  }, [api, generation, reload]);
  const [commands,setCommands]=useState<Commands>();
  const [commandError,showError]=useState("");
  const [version,reloadCommands]=useState(0);
  const [copyCommand,duplicate]=useState<CommandForm>();
  const [choice,chooseCommand]=useState<CommandField>();
  const [test,setTest]=useState<{id:string;values:(number|null)[]}>();
  const commandPage=page?.startsWith("command:");
  const current=commands?.sources.find(s=>"command:"+s.connection_id===page);
  useEffect(()=>{
    if(!props.commands||!generation)return;
    let active=true;
    invoke<Commands>("command_list",{generation}).then(list=>{
      if(active){setCommands(list);showError("");}
    }).catch(e=>{if(active)showError(String(e));});
    return ()=>{active=false};
  },[generation,props.commands,version]);
  function renew(){reloadCommands(n=>n+1);props.changed();}
  function build(form?:CommandForm){duplicate(form);open("command:new");}
  const source = list?.sources.find(s => s.id === page);
  function create(form?:Form) { setCopy(form); open("new"); }
  const signal = draft.signals.find(s => s.id === id);
  const active = signal?.metric ?? metric;
  const field=draft.api_signals.find(s=>s.id===id);
  const command=draft.command_signals.find(s=>s.id===id);
  const total=draft.signals.length+draft.api_signals.length+draft.command_signals.length;
  useEffect(()=>{props.focus(page?undefined:field?.id??command?.id);return ()=>props.focus(undefined);},[field?.id,command?.id,page,props.focus]);
  return <Dialog title="Sources" close={close}>
    <div className="sources" data-api={!!page}>
      <div className="source-list">
        <div className="label">System readings</div>
        {metrics.map(m => {
          const reading = sample(m);
          return <button key={m} aria-pressed={!page && !signal && !field && !command && metric === m} title={descriptions[m]}
            onClick={() => {open(undefined); select(undefined); choose(m);}}>
            <span>{labels[m]}<small>{reading.status}</small></span>
            <output>{display(m, reading.value)}</output>
          </button>;
        })}
        {!props.bind && !props.weather && <>
          <div className="label">Visualizations</div>
          <button className="add-api" onClick={props.visualizations}>My visualizations</button>
          <button className="add-api" onClick={props.battery}>
            <span>Battery status<small>Grouped · Arrow keys</small></span>
          </button>
        </>}
        <div className="label">Commands</div>
        {generation && props.commands?<>
          <button className="add-api" aria-pressed={page==="command:new"} onClick={()=>build()}>+ Add command</button>
          {commands?.sources.map(s=><button key={s.connection_id} aria-pressed={s===current} onClick={()=>open("command:"+s.connection_id)}>
            <span>{s.name}<small>{count(s.fields.length)} · {s.approved?"Approved":"Runs off"}</small></span></button>)}
          {commandError&&<p className="invalid">{commandError} <button className="link" onClick={renew}>Retry</button></p>}
        </>:<p>{generation?"Update the engine to add commands.":"Connect to the engine to add commands."}</p>}
        <div className="label">Web APIs</div>
        {api && generation ? <>
          <button className="add-api" aria-pressed={page==="new"} onClick={()=>create()}>+ Add web API</button>
          {list?.sources.map(s=><button key={s.id} aria-pressed={s.id===page} onClick={()=>open(s.id)}>
            <span>{s.name}<small>{count(s.field_count)} · {s.enabled?"Enabled":"Updates off"}</small></span>
          </button>)}
          {problem && <p className="invalid" role="alert">{problem} <button className="link" onClick={()=>refresh(n=>n+1)}>Retry</button></p>}
        </> : <p>{generation?"Update the engine to connect web APIs.":"Connect to the engine to add a web API."}</p>}
        <div className="label">Your signals · {total}</div>
        {!total && <p>Choose a reading above to create your first signal.</p>}
        {draft.signals.map(s => {
          const bp = override(draft, s.id);
          return <button key={s.id} aria-pressed={!page && signal?.id === s.id} onClick={() => {open(undefined);select(s.id);}}>
            <span>{s.name}<small>{s.name !== labels[s.metric] && labels[s.metric] + " · "}{signalRange(s)}</small></span>
            {bp !== undefined && <em>Simulated</em>}
          </button>;
        })}
        {draft.api_signals.map(s=><button key={s.id} aria-pressed={!page && field?.id===s.id}
          onClick={()=>{open();select(s.id);}}><span>{s.name}<small>API · {nativeBounds(s)}</small></span>
          {override(draft,s.id)!==undefined && <em>{s.example?"Example":"Simulated"}</em>}</button>)}
        {draft.command_signals.map(s=><button key={s.id} aria-pressed={!page && command?.id===s.id}
          onClick={()=>{open();select(s.id);}}><span>{s.name}<small>Command · {nativeBounds(s)}</small></span>
          {override(draft,s.id)!==undefined && <em>Simulated</em>}</button>)}
        {!!Object.keys(draft.overrides).length && <button className="link restore" onClick={() => props.edit({kind:"all-live"})}>Return all to Live</button>}
      </div>
      {commandPage && generation ? (
        !commands?<p>{commandError||"Loading commands…"}</p>:
        page==="command:new"?<CommandBuilder generation={generation} list={commands} initial={copyCommand} refresh={renew}
          saved={(id,values)=>{setTest({id,values});open("command:"+id);renew();}}/>:
        !current?<div><p>{commandError||"Reading saved source…"}</p><button onClick={renew}>Refresh</button></div>:
        choice?<CommandSignalForm key={choice.field_id} field={choice} source={current.connection_id} {...props}
          back={()=>chooseCommand(undefined)} done={id=>{open();select(id)}}/>:
        <CommandDetail key={current.connection_id} source={current} list={commands} generation={generation}
          values={test?.id===current.connection_id?test.values:undefined} refresh={renew} select={chooseCommand}
          duplicate={build} used={draft.command_signals.some(s=>s.key.connection_id===current.connection_id)}
          remove={()=>{open();renew();}}/>
      ):page && generation ? (!list ? <div><p>{problem || "Loading sources…"}</p></div> :
        source && chosen ? <FieldDetail key={chosen.id} {...props} selected={chosen} source={source}
          back={()=>pick(undefined)} select={id=>{open();select(id);}}/> :
        source ? <ApiSourceDetail dirty={draft.dirty} configure={props.apiActivation}
          wash={props.apiReadings && !props.bind?async field=>{
            const next=await props.edit({kind:"temperature-wash",connection_id:source.id,field:{
              field_id:field.id,unit:field.unit!,example:!source.enabled && example?.source===source.id?
                example.values[JSON.stringify(field.path)]??null:null
            }});
            if(next)close();
            return !!next;
          }:undefined}
          dashboard={props.apiReadings && !props.bind?async fields=>{
            const next=await props.edit({kind:"weather-dashboard",connection_id:source.id,fields:fields.map(f=>({
              field_id:f.id,unit:f.unit!,example:!source.enabled && example?.source===source.id?
                example.values[JSON.stringify(f.path)]??null:null
            }))});
            if(next)close();
            return !!next;
          }:undefined}
          inDraft={draft.api_signals.filter(s=>s.key.connection_id===source.id).length}
          choose={props.apiReadings?pick:undefined} key={source.id+source.revision+reload} generation={generation} list={list} source={source}
          duplicate={create} refresh={()=>refresh(n=>n+1)}
          update={(next,deleted)=>{setList(next);if(deleted) open(undefined);}}/> :
        <ApiBuilder wash={props.wash && !copy} generation={generation} list={list} fixtures={fixtures} initial={copy}
          refresh={()=>refresh(n=>n+1)} saved={(next,values)=>{if(next.saved)setExample({source:next.saved,values});setList(next);open(next.saved??undefined);}}/>) :
      command ? <CommandSignalDetail key={command.id} {...props} signal={command} commandsList={commands}
        manage={()=>open("command:"+command.key.connection_id)} removed={()=>select(undefined)}/> :
      field ? <FieldDetail key={field.id} {...props} available={list?.sources} signal={field} select={select}
        source={list?.sources.find(s=>s.id===field.key.connection_id)} back={()=>open(field.key.connection_id)}/> :
      <SourceDetail key={signal?.id ?? "new " + active} {...props}
        metric={active} signal={signal} select={select}/>}
    </div>
  </Dialog>;
}

function SourceDetail({ draft, keys, edit, bind, signal, sample, metric, generation, select, close, error }:
  Props & { metric: Metric; signal?: Signal; select: (id?: string) => void }) {
  const [name, setName] = useState(() => uniqueName(draft, metric));
  const [fields, change] = useState(["0", "100"]);
  const [pending, setPending] = useState(false);
  const [rangeValid, setRangeValid] = useState(true);
  const matching = draft.signals.filter(s => s.metric === metric);
  const linked = draft.layers.filter(l => signal && layerInputs(l).includes(signal.id));
  const charging = metric === "battery.charging";
  const bounds = charging ? {min_bp:0, max_bp:10000} : range(fields);
  const valid = signal ? rangeValid : (!!name.trim() && !!bounds && draft.signals.length+draft.api_signals.length+draft.command_signals.length < 16);
  async function submit(destination:Destination) {
    if (pending || !valid || !bounds) return;
    const action:Edit = signal ? linkSignal(signal.id,destination)
      : {kind:"create-signal",name,metric,...bounds,destination};
    setPending(true);
    const next = await edit(action);
    setPending(false);
    if (!next) return;
    if (destination.kind!=="standalone") close();
    else select(next.signals.at(-1)?.id);
  }
  return <div className="source-detail">
    <div className="line">
      <h2>{signal ? "Edit signal" : "New signal"}</h2>
      {signal && !linked.length && <button className="link remove" onClick={async () => {
        if (await edit({kind:"delete-signal",id:signal.id})) select(undefined);
      }}>Delete signal</button>}
    </div>
    {signal ? <>
      <SignalFields key={fieldKey(signal)} draft={draft} signal={signal} edit={edit} pickMetric onValidity={setRangeValid}/>
      {linked.length < 2 && <p>{linked.length ? "Linked to " + linked[0].name : "No linked layers yet"}</p>}
      <SignalPreview draft={draft} signal={signal} sample={sample(metric)} edit={edit} generation={generation}/>
    </> : <>
      <p><b>{labels[metric]}</b> · {descriptions[metric]}</p>
      <SignalReading metric={metric} sample={sample(metric)}/>
      {!!matching.length && <div className="matches"><p>Reuse an existing signal or create a separate range.</p>
        {matching.map(s => <button key={s.id} onClick={() => select(s.id)}>{s.name} · {signalRange(s)}</button>)}</div>}
      <label>Signal name<input aria-label="Signal name" value={name} maxLength={128} onChange={e => setName(e.target.value)}/></label>
      {charging ? <p>Charging has a fixed on/off range.</p> :
        <RangeFields fields={fields} initial={["0","100"]} update={change}/>}
      {draft.signals.length+draft.api_signals.length+draft.command_signals.length >= 16 && <p className="invalid">This setup already has 16 signals. Reuse one or delete an unused signal.</p>}
    </>}
    {metric.startsWith("battery.") && sample(metric).value === null &&
      <p className="shared">{sample(metric).status}. You can still simulate this signal.</p>}
    {error && <p className="invalid" role="alert">{error}</p>}
    <VisualizationPicker key={metric} draft={draft} keys={keys} metric={metric} existing={!!signal}
      bind={bind} unit={charging?"charging":"%"} disabled={!valid || pending} submit={submit}/>
  </div>;
}

function SignalReading({ metric, sample }: { metric: Metric; sample: SourceReading }) {
  if (metric === "battery.charging" || (metric === "battery.level" && sample.value === null)) return null;
  return <div className="source-reading">
    <div className="line"><span>{sample.status}</span><output>{display(metric, sample.value)}</output></div>
    <div><i style={{width: (sample.value ?? 0) / 100 + "%"}}/></div>
  </div>;
}

type Saved = Details["fields"][number];
function suggest(field:Saved,source:Source) {
  const label=source.weather?friendly(field):undefined;
  const last=field.path.at(-1);
  const unit=field.unit??"";
  const name=label || (last && partName(last)) || source.name;
  const [min,max,preset]:[number,number,string]=label==="Temperature" ?
    (unit==="°F"?[14,86,"F1–F12"]:[-10,30,"F1–F12"]):
    label==="Humidity"?[0,100,"Number row"]:label==="Precipitation"?[0,unit==="inch"?0.08:2,"Arrows"]:[0,100,"F1–F12"];
  return {settings:{name,unit,min_milli:min*1000,max_milli:max*1000},preset};
}

function FieldDetail(props:Props & {available?:Source[];source?:Source;selected?:Saved;signal?:ApiSignal;back:()=>void;select:(id?:string)=>void}){
  const {draft,source,selected,signal,keys,bind,close,edit,back,select,error,apiSample}=props;
  const [saved,setSaved]=useState<{source:Source; field:Saved}>();
  useEffect(()=>{
    if (!signal || !source?.weather || !props.generation) return;
    // Read local field metadata only. Never infer a weather field from its display name.
    let active=true;
    invoke<Details>("api_details",{generation:props.generation,id:source.id}).then(details=>{
      const field=details.fields.find(f=>f.id===signal.key.field_id);
      if (active && field && details.revision===source.revision) setSaved({source,field});
    }).catch(()=>{ /* The ordinary two-stop scale still works offline. */ });
    return ()=>{active=false;};
  },[props.generation,source,signal?.key.field_id]);
  const suggestion=selected && source?suggest(selected,source):undefined;
  const [settings,update]=useState<FieldSettings|undefined>(suggestion?.settings);
  const unit=signal?.unit??settings?.unit??"";
  const temperature=temperatureField(source,selected??(saved && saved.source===source && saved.field.id===signal?.key.field_id?saved.field:undefined),unit);
  const [pending,wait]=useState(false);
  const [valid,validate]=useState(true);
  const linked=signal?draft.layers.filter(l=>layerInputs(l).includes(signal.id)):[];
  const full=!signal && draft.signals.length+draft.api_signals.length+draft.command_signals.length>=16;
  const disabled=pending || full || !valid || (!signal && !settings);
  async function submit(destination:Destination) {
    if (disabled) return;
    let action:Edit;
    if (signal) action=linkSignal(signal.id,destination);
    else if(source && selected && settings) action={kind:"create-field",key:{connection_id:source.id,field_id:selected.id},settings,destination};
    else return;
    wait(true);
    const next=await edit(action);
    wait(false);
    if(!next)return;
    if(destination.kind!=="standalone")close();
    else select(next.api_signals.at(-1)?.id);
  }
  return <div className="source-detail">
    <div className="line">
      <h2>{signal?"Edit API signal":"New API signal"}</h2>
      {source && <button className="link" onClick={back}>← {source.name}</button>}
    </div>
    {selected && <p>{pathName(selected.path)}{selected.unit && " · "+selected.unit}</p>}
    {source && !source.enabled && <p className="shared">Updates are off. You can simulate this signal or <button
      className="link" onClick={back}>review source permissions</button>.</p>}
    {signal ? <>
      {props.generation && props.available && <Repair signal={signal} linked={linked} available={props.available} generation={props.generation} edit={edit}/>}
      <EditFieldSignal key={signal.id} signal={signal} draft={draft} edit={edit} change={validate}/>
      <FieldPreview signal={signal} draft={draft} sample={apiSample(signal)} edit={edit}/>
      {!linked.length?<button className="link remove" onClick={async()=>{
        if(await edit({kind:"delete-signal",id:signal.id}))select(undefined);
      }}>Delete signal</button>:<p>Linked to {linked.map(l=>l.name).join(", ")}</p>}
    </> : suggestion && <NativeFields initial={suggestion.settings} change={update}/>}
    {full && <p className="invalid">This draft already has 16 signals. Remove an unused signal to continue.</p>}
    {error && <p className="invalid" role="alert">{error}</p>}
    <VisualizationPicker draft={draft} keys={keys} preset={suggestion?.preset} existing={!!signal} disabled={disabled}
      bind={bind} unit={unit} temperature={temperature} submit={submit}/>
    <p>Save your setup to keep these signals and layers. Simulated values stay in the preview.</p>
  </div>;
}

function Repair({signal,linked,available,generation,edit}:{
  signal:ApiSignal;linked:Layer[];available:Source[];generation:string;edit:Props["edit"];
}) {
  const current=available.find(s=>s.id===signal.key.connection_id);
  const missing=!current?.field_ids?.includes(signal.key.field_id);
  const [open,setOpen]=useState(!!signal.offline);
  const [id,setId]=useState("");
  const [fields,setFields]=useState<Saved[]>([]);
  const [field,setField]=useState("");
  const [error,report]=useState("");
  const [pending,wait]=useState(false);
  const source=available.find(s=>s.id===id);
  useEffect(()=>{
    if(!open || !source)return;
    let active=true;
    invoke<Details>("api_details",{generation,id:source.id}).then(details=>{
      if(!active)return;
      if(details.revision===source.revision)setFields(signal.offline ?
        details.fields.filter(f=>temperatureField(source,f,f.unit??"")) : details.fields);
      else report("This source changed. Reopen Sources to review it.");
    }).catch(e=>{if(active)report(String(e));});
    return ()=>{active=false;};
  },[generation,source,open,signal.offline]);
  const choice=fields.find(f=>f.id===field);
  return <div className="api-note">
    {signal.offline?<p>Choose a saved Open-Meteo temperature field to keep your edits, or add a web API first.</p>:
      missing && <p className="invalid">Needs connection. Save a replacement source, then relink this signal.</p>}
    <button className="link" onClick={()=>setOpen(!open)}>{open?"Cancel relink":"Relink field"}</button>
    {open && <>
      <label>Replacement source<select value={id} onChange={e=>{
        setId(e.target.value);setFields([]);setField("");report("");
      }}><option value="">Choose a source…</option>
        {available.filter(s=>!signal.offline || s.weather).map(s=><option key={s.id} value={s.id}>{s.name} · {s.host}</option>)}</select></label>
      {source && <label>Replacement field<select value={field} onChange={e=>setField(e.target.value)}>
        <option value="">Choose a field…</option>
        {fields.map(f=><option key={f.id} value={f.id} disabled={id===signal.key.connection_id && f.id===signal.key.field_id}>
          {pathName(f.path)} {f.unit}</option>)}</select></label>}
      {choice && choice.unit!=null && choice.unit!==signal.unit && linked.some(l=>needsUnitReview(l, signal.id)) ?
        <UnitReview from={signal.unit} to={choice.unit} layers={linked} disabled={pending} choose={async policy=>{
          wait(true);
          if(await edit({kind:"relink-field",id:signal.id,key:{connection_id:id,field_id:field},unit:choice.unit!,policy}))setOpen(false);
          wait(false);
        }}/> : choice && <>
        <p>Keep the current unit and range. Check them against the new field. {linked.length?"Updates "+linked.map(l=>l.name).join(", ")+".":""}</p>
        <button disabled={pending} onClick={async()=>{
          wait(true);
          if(await edit({kind:"relink-field",id:signal.id,key:{connection_id:id,field_id:field}}))setOpen(false);
          wait(false);
        }}>Confirm relink</button>
      </>}
      {error && <p className="invalid" role="alert">{error}</p>}
    </>}
  </div>;
}

function CommandSignalForm({field,source,back,done,draft,edit,bind,close,keys,error}:Props&{
  field:CommandField;source:string;back:()=>void;done:(id?:string)=>void
}){
  const [initial]=useState<FieldSettings>(()=>({name:fieldName(field).slice(0,128),unit:field.unit,min_milli:0,max_milli:field.unit==="GiB"?1000000:100000}));
  const [settings,update]=useState<FieldSettings|undefined>(initial);
  const [busy,wait]=useState(false);
  const full=draft.signals.length+draft.api_signals.length+draft.command_signals.length>=16;
  async function submit(destination:Destination){
    if(!settings||busy||full)return;
    wait(true);
    const next=await edit({kind:"create-command-field",key:{connection_id:source,field_id:field.field_id},settings,
      destination});
    wait(false);
    if(next){if(destination.kind!=="standalone")close();else done(next.command_signals.at(-1)?.id);}
  }
  return <div className="source-detail">
    <div className="line"><h2>New command signal</h2><button className="link" onClick={back}>Back</button></div>
    <NativeFields initial={initial} change={update}/>
    {full&&<p className="invalid">This draft already has 16 signals.</p>}
    {error&&<p className="invalid" role="alert">{error}</p>}
    <VisualizationPicker draft={draft} keys={keys} existing={false} disabled={full||busy||!settings} submit={submit}
      bind={bind} unit={settings?.unit??""} preset={field.unit==="GiB"?"Number row":"F1–F12"}/>
    <p>Start live preview for approved commands or simulate a value in the editor.</p>
  </div>;
}

function CommandSignalDetail({draft,signal,commandsList,commandSample,manage,removed,keys,bind,edit,close,error}:Props&{
  signal:Draft["command_signals"][number];commandsList?:Commands;manage:()=>void;removed:()=>void
}){
  const [valid,validate]=useState(true);
  const [pending,wait]=useState(false);
  const [replacement,choose]=useState("");
  const linked=draft.layers.filter(l=>layerInputs(l).includes(signal.id));
  const source=commandsList?.sources.find(s=>s.connection_id===signal.key.connection_id);
  const choices=commandsList?.sources.flatMap(s=>s.fields.map(f=>({
    unit:f.unit,key:{connection_id:s.connection_id,field_id:f.field_id},label:s.name+" · "+fieldName(f)+" "+f.unit
  })))??[];
  const next=choices.find(f=>JSON.stringify(f.key)===replacement);
  async function submit(action:Edit,done:()=>void){
    wait(true);
    if(await edit(action))done();
    wait(false);
  }
  return <div className="source-detail">
    <h2>Edit command signal</h2>
    {source && <button className="link" onClick={manage}>{source.name} · {source.approved?"Manage live runs":"Review and approve"}</button>}
    {commandsList && <div className="api-note">
      {!source?.fields.some(f=>f.field_id===signal.key.field_id) && <p className="invalid">Missing field. Choose a saved field or add a command.</p>}
      <label>Relink command field<select value={replacement} onChange={e=>choose(e.target.value)}>
        <option value="">Keep current field</option>
        {choices.map(f=><option key={JSON.stringify(f.key)} value={JSON.stringify(f.key)}
          disabled={f.key.connection_id===signal.key.connection_id && f.key.field_id===signal.key.field_id}>{f.label}</option>)}
      </select></label>
      {next && next.unit!==signal.unit && linked.some(l=>needsUnitReview(l, signal.id)) ?
        <UnitReview from={signal.unit} to={next.unit} layers={linked} disabled={pending}
          choose={policy=>submit({kind:"relink-command-field",id:signal.id,key:next.key,unit:next.unit,policy},()=>choose(""))}/> :
        next && <><p>Keep this range, unit and all linked layers. Check them against the replacement field.</p>
        <button disabled={pending} onClick={()=>submit({kind:"relink-command-field",id:signal.id,key:next.key},()=>choose(""))}>Confirm relink</button></>}
    </div>}
    <EditFieldSignal key={signal.id} signal={signal} draft={draft} edit={edit} change={validate}/>
    <FieldPreview signal={signal} sample={commandSample(signal)} draft={draft} edit={edit}/>
    {!linked.length && <button className="link remove" disabled={pending} onClick={()=>submit({kind:"delete-signal",id:signal.id},removed)}>Delete signal</button>}
    {error && <p className="invalid" role="alert">{error}</p>}
    <VisualizationPicker draft={draft} keys={keys} existing disabled={pending||!valid} bind={bind} unit={signal.unit}
      submit={destination=>submit(linkSignal(signal.id,destination),close)}/>
  </div>;
}
