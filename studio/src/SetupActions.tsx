import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";
import { cadence, reviewBindings, type List } from "./apiSources";
import { coverage } from "./scale";
import { conditionSummary, layerInputs, layerSignal, reviewCommands } from "./signals";
import type { Commands } from "./commandSources";
import { Dialog } from "./Dialog";
import { visualizationNames, sameOrigin, type Draft, type Edit, type Origin } from "./draft";

export type Output = {
  visualizations:boolean; gradientMeter:boolean; layerGroups:boolean; signalConditions:boolean; signalPulse:boolean; thresholdIndicator:boolean; colorScale:boolean; commands:boolean; commandActivation:boolean; commandFixtures:boolean; commandRevision: string | null;
  apiSources: boolean; apiActivation:boolean; apiReadings:boolean; apiFixtures: boolean;
  state: string; error: boolean; brightness: number;
  liveMetrics: string[]; batch: boolean; setupVersions: number[]; canSave: boolean; canResume: boolean; name?: string;
};
type Props = {
  draft: Draft; edit: (edit: Edit) => void; engine: string; output: Output | null;
  repair:(id:string)=>void;
  active: Origin | null; changed: boolean; batteryWarning: string;
};
function SourceUsage({signals,layers}:{signals:{id:string}[];layers:Draft["layers"]}) {
  if (!layers.length) return <p>No enabled layers</p>;
  const names=layers.map(layer=>{
    const renders=signals.some(s=>s.id===layerSignal(layer));
    const gates=layer.show_when?.conditions.some(row=>signals.some(s=>s.id===row.signal_id));
    return layer.name + (gates ? renders ? " (visualization and condition)" : " (condition only)" : "");
  });
  return <p>Enabled layers · {names.join(", ")}</p>;
}

type Entry = { id: string; name: string; layers: number };
type Confirmation = { commandRevision?: string; action: "save" | "library" | "resume"; expected: Origin; pause: boolean; brightness: number };

function Library({ expected, dirty, open }: { expected: Origin; dirty: boolean; open: (id: string) => void }) {
  const [entries, setEntries] = useState<Entry[]>();
  const [error, setError] = useState("");
  const [selection, select] = useState<Entry>();
  useEffect(() => {
    invoke<Entry[]>("list_setups", { expected }).then(setEntries).catch(e => setError(String(e)));
  }, [expected]);
  if (error) return <p role="alert">{error}</p>;
  if (!entries) return <p>Reading saved setups…</p>;
  if (selection) return <>
    <p>Discard unsaved edits and open <b>{selection.name}</b>? This clears undo history.</p>
    <div className="actions"><button onClick={() => select(undefined)}>Back</button>
      <button className="primary" onClick={() => open(selection.id)}>Discard and open</button></div>
  </>;
  return <>
    <p>Open a setup for editing. Keyboard lighting stays unchanged.</p>
    {!entries.length && <p>No saved setups yet.</p>}
    {entries.map(entry => <div className="line reuse" key={entry.id}>
      <div><b>{entry.name}</b><p>{entry.layers} {entry.layers === 1 ? "layer" : "layers"} · {entry.id === expected.id ? "Selected by engine" : entry.id}</p></div>
      <button onClick={() => dirty ? select(entry) : open(entry.id)}>Open</button>
    </div>)}
  </>;
}

export function SetupActions({ draft, edit, engine, output, active, changed, batteryWarning, repair }: Props) {
  const live = Object.keys(draft.overrides).length === 0;
  const [confirm, setConfirm] = useState<Confirmation>();
  const [copy, setCopy] = useState(false);
  const [name, setName] = useState("");
  const close = () => setConfirm(undefined);
  const running = !!output && (output.state !== "paused" || output.error);
  const supported = output?.canSave && active;
  const hasCommand=draft.command_signals.length>0;
  const needsCommand=draft.command_signals.some(s=>draft.layers.some(l=>l.enabled && layerInputs(l).includes(s.id)));
  const hasApi=draft.api_signals.length>0;
  const offline=draft.api_signals.some(s=>s.offline);
  const kinds = new Set(draft.layers.map(l=>l.visualization?.kind));
  const missingScale = kinds.has("color-scale") && !output?.colorScale;
  const missingThreshold = kinds.has("threshold-indicator") && !output?.thresholdIndicator;
  const missingPulse = kinds.has("signal-pulse") && !output?.signalPulse;
  const grouped = draft.schema_version === 10;
  const conditional = draft.layers.some(layer => layer.show_when);
  const missingGroups = grouped && !output?.layerGroups;
  const missingConditions = conditional && !output?.signalConditions;
  const missingInputs = (conditional || grouped) && ((kinds.has("gradient-meter") && !output?.gradientMeter)
    || (hasApi && (!output?.apiSources || !output?.apiReadings))
    || (hasCommand && (!output?.commands || !output.commandActivation)));
  const compatible = !missingGroups && !missingConditions && !missingInputs && !missingPulse && !missingThreshold && !missingScale && (!hasApi || output?.apiActivation) && output?.setupVersions.includes(draft.schema_version)
    && draft.signals.every(s => output.liveMetrics.includes(s.metric));
  const [list,setList]=useState<List>();
  const [commands,setCommands]=useState<Commands>();
  const [problem,report]=useState("");
  useEffect(()=>{
    if(!confirm || confirm.action==="library" || !hasApi)return;
    let valid=true;
    invoke<List>("api_list",{generation:confirm.expected.generation}).then(data=>{
      if(!valid)return;
      if(data.library_revision!==confirm.expected.library_revision)report("Library changed. Reopen this dialog.");
      else setList(data);
    }).catch(e=>{if(valid)report(String(e));});
    return ()=>{valid=false;};
  },[confirm,hasApi]);
  const reviewCommand=!!output?.commands && hasCommand && (confirm?.action==="save" || needsCommand);
  useEffect(()=>{
    if(!confirm || confirm.action==="library" || !reviewCommand)return;
    let valid=true;
    invoke<Commands>("command_list",{generation:confirm.expected.generation}).then(data=>{
      if(!valid)return;
      if(data.library_revision!==confirm.expected.library_revision || data.revision!==confirm.commandRevision)
        report("Command settings changed. Reopen this dialog.");
      else setCommands(data);
    }).catch(e=>{if(valid)report(String(e));});
    return ()=>{valid=false;};
  },[confirm,reviewCommand]);
  const bindings=hasApi && list?reviewBindings(draft,list):[];
  const commandBindings=commands?reviewCommands(draft,commands):[];
  const pending=(hasApi && !list) || (reviewCommand && !commands);
  const blocked=pending || bindings.some(b=>b.blocked.length) || commandBindings.some(b=>b.blocked.length);
  const commandUnsupported=needsCommand && (!output?.commandActivation || !output.commands || !output.commandRevision);
  const saved = draft.selected && !draft.dirty && !changed;
  const show = (action: Confirmation["action"]) => {
    if (!active || !output) return;
    setList(undefined);setCommands(undefined);report("");
    setName((draft.name + " copy").slice(0,128));
    setCopy(changed);
    setConfirm({ action, commandRevision: (action==="save"?hasCommand:needsCommand) ? output.commandRevision ?? undefined : undefined, expected: active, pause: running, brightness: output.brightness });
  };
  function perform(action: Edit) {
    close();
    edit(action);
  }
  const expired = confirm && ((confirm.action !== "library" && !compatible) || (confirm.action!=="library" && confirm.commandRevision!==undefined && confirm.commandRevision!==output?.commandRevision) || !active || !sameOrigin(confirm.expected, active)
    || (confirm.action !== "library" && running !== confirm.pause)
    || (confirm.action === "resume" && output?.brightness !== confirm.brightness));
  const reason = !output ? "Connect to an engine to save." : !output.canSave ? "Update the engine to save."
    : !active ? "Adopt a setup in the companion app first." : !output.canResume ? "Hardware disabled" : "";
  const status = output?.error && output.state === "paused" ? "Pause incomplete" :
    output?.state === "retrying" ? "Retrying keyboard" : output?.state === "active" ? "Lighting active" :
    output?.state === "error" ? "Lighting error" : "Lighting paused";
  return <>
    {engine === "offline" ? <button className="primary" onClick={() => edit({kind:"start"})}>Start engine</button> :
      !supported ? <span className="action-hint">{reason}</span> : <>
        <button onClick={() => show("library")}>Library</button>
        {!compatible && <span className="action-hint">{missingGroups ? "Update the engine to use layer groups" : missingConditions ? "Update the engine to use layer conditions" : missingPulse ? "Update the engine to save signal pulses" : missingThreshold ? "Update the engine to save threshold indicators" : missingScale ? "Update the engine to save color scales" : "Update the engine to save these signals"}</span>}
        {hasCommand && compatible && !output.commandRevision && <span className="action-hint">Check local command source settings before saving</span>}
        <button className="primary" disabled={offline || !compatible || (hasCommand && !output.commandRevision)} onClick={() => show("save")}>
          {changed ? "Save a copy" : saved ? "Save as…" : !draft.dirty && draft.stored ? "Select setup" : "Save setup"}
        </button>
        <span className={"lighting " + output.state} role="status" title={output.name}>
          {output.canResume ? status : reason}
        </span>
        {running ? <button onClick={() => edit({kind:"pause",expected:active})}>Pause lighting</button>
          : output.canResume && (saved && !live ? <span className="action-hint">Return all to Live to resume</span> :
            commandUnsupported ? <span className="action-hint">Check command settings and update the engine to resume</span> :
            <button className="resume" disabled={!saved || !compatible} title={saved ? "Run the saved setup" : "Save and select the setup first"}
              onClick={() => show("resume")}>Resume lighting</button>)}
      </>}
    {confirm && <Dialog title={confirm.action === "library" ? "Saved setups" :
      confirm.action === "resume" ? "Resume lighting?" : "Save setup"} close={close}>
      {!expired && confirm.action!=="library" && pending && <p role="status">{problem || "Checking sources…"}</p>}
      {!expired && confirm.action!=="library" && draft.schema_version>=6 && <div className="binding-review">
        <b>Enabled layers · top first</b>
        {draft.layers.some(l=>l.enabled && l.show_when) &&
          <p>Hidden layers still use their signals, including scheduled sources.</p>}
        {draft.layers.filter(l=>l.enabled).map(layer=>{
          const id=layerSignal(layer);
          const signal=[...draft.signals,...draft.api_signals,...draft.command_signals].find(s=>s.id===id);
          return <section key={layer.id}>
            <strong>{layer.name}</strong>
            {layer.show_when && <p>{conditionSummary(draft,layer)}</p>}
            <p>{layer.solid?"Solid color":!layer.visualization?"Read-only layer":visualizationNames[layer.visualization.kind]}
              {signal && " · "+signal.name}{layer.target && " · "+coverage(layer.target)}</p>
            {layer.target?.kind==="selection" && layer.target.keys.length>3 &&
              <details><summary>See keys</summary><p>{layer.target.keys.join(", ")}</p></details>}
          </section>;
        })}
        {!draft.layers.some(l=>l.enabled) && <p>No enabled layers.</p>}
      </div>}
      {!expired && confirm.action!=="library" && reviewCommand && <div className="binding-review">
        <b>Local commands</b>
        {commandBindings.map(({id,source,signals,layers,missing,blocked})=><section key={id}>
          <strong>{source?.name??"Missing command"}</strong>
          {source && <p>{commands?.fixture?"Example data":source.format==="disk"?"Disk usage":"Custom program"} · Every {cadence(source.interval_seconds)} · {source.approved?"Approved this session":"Runs off"}</p>}
          <p>Signals · {signals.map(s=>s.name).join(", ")}</p>
          <SourceUsage signals={signals} layers={layers}/>
          {!!missing.length && <p className="invalid">Relink missing fields · {missing.map(s=>s.name).join(", ")}</p>}
          {!!blocked.length && <div className="shared">
            <p>Repair or approve before resuming · {blocked.map(s=>s.name).join(", ")}</p>
            <button className="link" onClick={()=>{close();repair(blocked[0].id);}}>Review in Sources</button>
          </div>}
        </section>)}
        <p>{confirm.action==="save"?"Saving keeps permissions unchanged. Copies share these local commands.":
          "Enabled layers request runs even after Studio closes. Pause ends keyboard demand. Stop live runs in Sources to revoke approval."}</p>
      </div>}
      {!expired && confirm.action!=="library" && hasApi && <div className="binding-review">
        <b>Web API connections</b>
        {bindings.map(({id,source,signals,layers,missing,blocked})=><section key={id}>
          <strong>{source?.name??"Missing connection"}</strong>
          {source && <p>{source.host} · Every {cadence(source.interval_seconds)} · {source.enabled?"Enabled":"Updates off"}</p>}
          <SourceUsage signals={signals} layers={layers}/>
          {!!missing.length && <p className="invalid">Relink in Sources · {missing.join(", ")}</p>}
          {!!blocked.length && <div className="shared">
            <p>Enable or repair before resuming · {blocked.join(", ")}</p>
            <button className="link" onClick={()=>{
              const signal=draft.api_signals.find(s=>s.key.connection_id===id &&
                (!source?.enabled || !source.field_ids.includes(s.key.field_id)) &&
                draft.layers.some(l=>l.enabled && layerInputs(l).includes(s.id)));
              if(signal){close();repair(signal.id);}
            }}>Review in Sources</button>
          </div>}
          {!!source?.references.length && <p>Shared settings · {source.references.join(", ")}</p>}
        </section>)}
        {confirm.action==="resume" && !blocked && <p>Unavailable readings leave their layers idle. Other layers keep running.</p>}
        {confirm.action==="save" && <p>Copies use the same local connections. Saving keeps their permissions unchanged.</p>}
      </div>}
      {expired ? <p role="alert">The engine changed. Close this dialog and check the current setup before continuing.</p>
        : confirm.action === "library" ? <Library expected={confirm.expected} dirty={draft.dirty}
          open={id => perform({kind:"load",selected:[confirm.expected,id]})}/>
        : confirm.action === "resume" ? <>
          <p>Run <b>{draft.name}</b> on your Wooting 80HE with live inputs and engine brightness {confirm.brightness} / 255?</p>
          {draft.layers.some(l=>l.enabled && l.visualization?.kind==="signal-pulse") &&
            <p>Signal pulses breathe on the keyboard even when Steady preview is on.</p>}
          {batteryWarning && <p className="shared">{batteryWarning}</p>}
          <p>Underglow takes control of RGB lighting and keeps running after Studio closes. Pause to release the keyboard.</p>
          <div className="actions"><button onClick={close}>Cancel</button>
            <button className="primary" disabled={!saved || !live || blocked || commandUnsupported} onClick={() => perform({kind:"resume",expected:confirm.expected,commandRevision:commands?.revision,sourceRevision:list?.store_revision})}>Resume lighting</button></div>
        </> : <SaveDialog pending={pending} draft={draft} copy={copy || saved} setCopy={changed || saved ? undefined : setCopy}
          pause={confirm.pause} name={name} setName={setName} close={close}
          save={copyName => perform({kind:"save",commandRevision:confirm.commandRevision,sourceRevision:list?.store_revision,expected:confirm.expected,pause:confirm.pause,copy:copyName})}/>}
    </Dialog>}
  </>;
}

function SaveDialog({ pending,draft, copy, setCopy, pause, name, setName, save, close }: {
  pending:boolean; draft: Draft; copy: boolean; setCopy?: (value:boolean) => void; pause:boolean;
  name: string; setName: (value:string) => void; save: (name:string|null) => void; close: () => void;
}) {
  const invalid = !!document.querySelector('.inspector [aria-invalid="true"], .inspector .unit-review');
  return <>
    <p>{pause ? "Pause the current lighting and save " : "Save "}<b>{draft.name}</b> to the engine library and select it for output. Lighting stays paused until you resume.</p>
    {draft.schema_version >= 3 && <p>This setup requires v{draft.schema_version}. Older engines cannot open a library containing it. The engine backs up your state before the first upgrade.</p>}
    {setCopy && <label className="copy"><input type="checkbox" checked={copy} onChange={e => setCopy(e.target.checked)}/> Save as a new copy</label>}
    {copy && <label className="copy-name">Copy name<input value={name} maxLength={128} onChange={e=>setName(e.target.value)}/></label>}
    <p>Only the setup is saved. Simulated values and preview brightness stay private.</p>
    {invalid && <p className="invalid" role="alert">Resolve pending unit changes or invalid values before saving.</p>}
    <div className="actions"><button onClick={close}>Cancel</button>
      <button className="primary" disabled={pending || invalid || (copy && !name.trim())}
        onClick={() => save(copy ? name : null)}>{pause ? "Pause and save" : copy ? "Save copy" : "Save and select"}</button></div>
  </>;
}
