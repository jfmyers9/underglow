import { useEffect, useState } from "react";
import { useLiveSamples } from "./useLiveSamples";
import { blocks, sharedTarget, type LayerGroup } from "./groups";
import { ThresholdDialog, type OpenThreshold } from "./SharedThresholds";
import { LayerStack } from "./LayerStack";
import { GroupDialog, GroupInspector, type GroupReview, type Review } from "./GroupEditor";
import { hex, useDraft, useFrame, sameOrigin, type Origin } from "./draft";
import { Keyboard } from "./Keyboard";
import { expandBar, isBar } from "./lightBar";
import { Field, Inspector, SolidInspector } from "./Inspector";

import { BatteryPresets } from "./BatteryPresets";
import { covers } from "./scale";
import { BatteryLimits } from "./BatteryControls";
import { BatteryStatus } from "./BatteryStatus";
import { TemperatureWash } from "./TemperatureWash";
import { MyVisualizations } from "./MyVisualizations";
import { Sources } from "./Sources";
import { fieldTokens } from "./liveSamples";
import { type ApiSignal, type CommandSignal } from "./draft";
import { FieldPreview, SignalPreview } from "./SignalPreview";
import { layerInputs, fieldDemand,commandReading,apiReading,nativeValue, nativeBounds,display, idleBatteryLayers, labels, metrics, needsReading, override, reading as sourceReading, signalRange, type Metric } from "./signals";
import { ConditionDialog } from "./ShowWhen";
import { layerReason, visibility } from "./conditions";
import { Dialog } from "./Dialog";
import { SetupActions, type Output } from "./SetupActions";

type Props = { refresh: () => void; output: Output | null; visible: boolean; generation: string | null; engine: string; active: Origin | null };
type Modal = "visualizations" | "save-visualization" | "battery-add" | "battery-new" | "condition" | "wash" | "new" | "sources" | "discard" | "load" | null;

export function Editor({ visible, generation, engine, active, refresh, output }: Props) {
  const { draft, documentRevision, keys, selected, select, selectedGroup, selectGroup, edit, loading, error, setError, formEpoch, stackEpoch } = useDraft(active, refresh);
  const [modal, setModal] = useState<Modal>(null);
  const [picker, setPicker] = useState<{ initial?: string; bind?: boolean; weather?: boolean; wash?:boolean }>({});
  const [brightness, setBrightness] = useState(255);
  const layer = draft?.layers.find(l => l.id === selected);
  const [threshold,setThreshold]=useState<{group:LayerGroup;parameterId?:string;generation:string}>();
  const [groupReview, setGroupReview] = useState<GroupReview>();
  const stack = draft ? blocks(draft) : [];
  const block = stack.find(b => b.group?.id===selectedGroup);
  const parent = layer && stack.find(b=>b.layers.includes(layer))?.group;
  const locked = parent?.kind==="battery-status";
  const battery = block?.group?.kind==="battery-status" ? block.group : locked ? parent : undefined;
  const presetLayer = layer ?? (battery && draft?.layers.find(l=>l.id===battery.members.low));
  const ordered = block?.layers.some(l=>l.visualization?.kind==="gradient-meter");
  const visualization = layer?.visualization;
  const pulse = visualization?.kind==="signal-pulse" ? visualization : undefined;
  const hasPulses = draft?.layers.some(l=>l.enabled && l.visualization?.kind==="signal-pulse");
  const [steady,setSteady] = useState(()=>window.matchMedia("(prefers-reduced-motion: reduce)").matches);
  const indicator = visualization?.kind==="threshold-indicator" ? visualization : undefined;
  const scale = visualization?.kind === "color-scale" ? visualization : undefined;
  const target = block ? sharedTarget(block.layers) : layer?.target;
  const selection = target?.kind === "selection" ? target.keys : undefined;
  const targetCount = selection && expandBar(selection).length;
  const targetUnit = selection?.some(isBar) ? selection.every(isBar) ? "LEDs" : "targets" : "keys";
  const meter = visualization?.kind === "gradient-meter" ? visualization : undefined;
  const signal = draft?.signals.find(s => s.id === visualization?.signal);
  const field=draft?.api_signals.find(s=>s.id===visualization?.signal);
  const command=draft?.command_signals.find(s=>s.id===visualization?.signal);
  const [inspect,focus]=useState<string>();
  const fields=fieldDemand(draft,modal==="sources"?inspect:undefined,!!output?.apiReadings,!!output?.commandActivation);
  // Opening a saved draft only observes the cache. Preview demand is private
  // to this draft and engine session, independent of hardware playback.
  const [watch,setWatch]=useState<string>();
  const previewId=JSON.stringify([generation,formEpoch]);
  const watching=watch===previewId;
  const supported = output?.liveMetrics ?? [];
  const requested = metrics.filter(m => supported.includes(m) &&
    needsReading(draft, m, signal?.id, modal === "condition" || modal === "sources" || (modal === "new" && m !== "battery.charging")));
  // Keep enabled layers ahead of optional Sources panel readings at the protocol limit.
  const priority=(m:Metric)=>needsReading(draft,m,undefined,false)?2:
    Number(needsReading(draft,m,signal?.id,false));
  const demand=requested.sort((a,b)=>priority(b)-priority(a)).slice(0,16-fields.length);
  const {samples,fields:readings} = useLiveSamples(visible ? generation : null, !!output?.batch, demand, fields, watching);
  const commandSample=(s:CommandSignal)=>commandReading(s,readings,engine,!!output?.commandActivation,
    !!output?.commandFixtures,watching);
  const commandFields=readings.filter(r=>r.provider==="command");
  const hardware=commandFields.length>0 && commandFields.every(r=>r.hardware);
  const approved=commandFields.some(r=>r.next_run_ms!=null);
  const apiSample=(s:ApiSignal)=>apiReading(s,readings,engine,!!output?.apiReadings,!!output?.apiFixtures);
  const sample = (metric: Metric) => sourceReading(metric, engine, supported, samples);
  const overrides = Object.keys(draft?.overrides ?? {});
  const { frame, evidence, failed } = useFrame(visible, draft?.generation, !!draft?.animated,
    samples, brightness,
    JSON.stringify([generation, documentRevision]),JSON.stringify(draft?.overrides??{}),fieldTokens(generation,readings,true),steady);
  const reading = evidence?.meters[selected];
  const result = evidence?.visualizations[selected];
  const breath = result?.kind==="signal-pulse" ? result : undefined;
  const hidden = layer?.show_when && !result?.active ? visibility(layer,result) : undefined;
  const alert = result?.kind==="threshold-indicator" ? result : undefined;
  const resolved = result?.kind === "color-scale" ? result.resolved_rgb : null;
  const close = () => setModal(null);
  function sources(initial?: string, bind = false) {
    setError("");
    setPicker({ initial, bind });
    setModal("sources");
  }
  useEffect(() => {
    function keydown(e: KeyboardEvent) {
      if (!visible || modal || loading || document.querySelector("dialog[open]") || !draft?.undo || !(e.metaKey || e.ctrlKey) || e.key.toLowerCase() !== "z"
        || e.shiftKey || e.target instanceof HTMLInputElement) return;
      e.preventDefault();
      void edit({kind:"undo"});
    }
    window.addEventListener("keydown", keydown);
    return () => window.removeEventListener("keydown", keydown);
  }, [draft, modal, visible, loading]);
  if (!draft) return <p role="status">{error || "Opening Studio…"}</p>;

  const closeThreshold=()=>{setThreshold(undefined);setError("");};
  const openThreshold:OpenThreshold=(group,parameterId)=>{
    setError("");
    close();
    setThreshold({group,parameterId,generation:draft.generation});
  };
  const addSolid = (keys:string[]) => edit({kind:"add-solid", color:[154,105,255], keys});
  const review = (action:Review)=>{
    setError("");
    setGroupReview({...action,generation:draft.generation});
  };
  const reason=layer && visualization && layerReason(draft,layer,result);
  const covering=layer && result?.active && draft.layers.slice(0,draft.layers.indexOf(layer)).find(l=>
    (l.solid || evidence?.visualizations[l.id]?.active) && covers(l,layer));
  const offline=draft.api_signals.find(s=>s.offline);
  const idle = idleBatteryLayers(draft, samples);
  const warning = idle.length ? [...new Set(idle.map(l => sample(l.metric).status))].join(". ") +
    ". Affected layers · " + idle.map(l => l.name).join(", ") : "";
  const idleApi=draft.layers.flatMap(l=>layerInputs(l).flatMap(id=>{
    const s=draft.api_signals.find(s=>id===s.id);
    if(!s || !l.enabled || override(draft,s.id)!==undefined)return [];
    const reading=readings.find(r=>r.provider!=="command" && r.key.connection_id===s.key.connection_id && r.key.field_id===s.key.field_id);
    return reading && reading.health!=="warming" && reading.health!=="ready"?
      [{id:s.id,label:l.name+" · "+apiSample(s).status}]:[];
  }));
  const idleCommands=draft.layers.flatMap(l=>layerInputs(l).flatMap(id=>{
    const s=draft.command_signals.find(s=>id===s.id);
    if(!s || !l.enabled || override(draft,s.id)!==undefined)return [];
    const field=commandFields.find(f=>f.key.connection_id===s.key.connection_id && f.key.field_id===s.key.field_id);
    if(field?.health==="unavailable" || field?.health==="stale" || !output?.commandActivation)
      return [{id:s.id,layer:l.name,key:l.id+":"+s.id,status:commandSample(s).status}];
    if(field && !field.hardware && output.state==="active" && draft.selected && !draft.dirty)
      return [{id:s.id,layer:l.name,key:l.id+":"+s.id,status:"Keyboard layer off · Pause and resume after approval"}];
    return [];
  }));
  const changed = !!(draft.origin && active && !sameOrigin(draft.origin, active));
  const issue = error || (failed ? "Could not render this frame." : "");
  return <div className="editor">
    <div className="toolbar" inert={loading}>
      <Field name="Setup name" value={draft.name} commit={name => edit({ kind:"rename", name })}/>
      <span className="badge">{loading ? "Working…" : draft.dirty ? "Unsaved" : draft.stored ? "Saved" : "Draft"}</span>
      <div className="spacer"/>
      <button onClick={() => setModal("new")}>New setup</button>

      <button disabled={!draft.undo} title="Undo (⌘/Ctrl Z)" onClick={() => edit({ kind:"undo" })}>↶ Undo</button>
      <button disabled={!draft.dirty} onClick={() => setModal("discard")}>Discard</button>
      <SetupActions repair={id=>sources(id)} draft={draft} edit={edit} active={active} output={output} engine={engine}
        changed={changed} batteryWarning={warning}/>
    </div>
    {offline ? <div className="preview-banner">
      <span>Berlin example · Preview only</span>
      {(overrides.some(id=>id!==offline.id) || !offline.example) && <button className="link" disabled={loading}
        onClick={()=>edit({kind:"all-live"})}>Return all to Live</button>}
      <button className="link" onClick={()=>sources(offline.id)}>Link weather to save</button>
    </div> : !!overrides.length && <div className="preview-banner">
      <span>Preview only · {overrides.length} {overrides.length === 1 ? "signal" : "signals"} using example or simulated values</span>
      <button className="link" disabled={loading} onClick={() => edit({kind:"all-live"})}>Return all to Live</button>
    </div>}
    {issue && modal !== "condition" && modal !== "sources" && modal !== "wash" && <div className="banner" role="alert">{issue}{error && <button onClick={() => setError("")}>Dismiss</button>}</div>}
    {changed && <div className="banner">The engine changed. Your draft is intact.
      <button onClick={() => draft.dirty ? setModal("load") : edit({kind:"load"})}>Load active</button></div>}
    <div className="workspace" inert={loading}>
      <aside className="sidebar">
        <div className="line"><b>Layers</b><span>{draft.layers.length}</span></div>
        <div className="layer-actions">
          <button className="primary" onClick={() => sources()}>＋ Add layer</button>
          <button onClick={()=>review({kind:"create"})} disabled={draft.layers.length<2}
            title="Group adjacent layers">Group</button>
        </div>
        <button className="link" onClick={()=>void addSolid(selection?.some(isBar) ? selection.filter(isBar) : ["LightBar"])}>
          ＋ Solid light bar color</button>
        <LayerStack key={stackEpoch} stack={stack} selected={selected} select={select}
          selectedGroup={selectedGroup} selectGroup={selectGroup} edit={edit} readings={evidence?.visualizations}/>
        <div className="line"><b>Signals</b><button className="link" onClick={() => sources()}>Sources</button></div>
        {draft.signals.map(s => {
          const bp = override(draft, s.id);
          const current = sample(s.metric).value;
          const detail = bp !== undefined ? "Simulated · " + (bp===null?"Missing":display(s.metric, bp))
            : current !== null ? "Live · " + display(s.metric, current) : labels[s.metric] + " · " + signalRange(s);
          return <button key={s.id} className="signal-row" title={labels[s.metric] + " · " + signalRange(s)} data-simulated={bp !== undefined} onClick={() => sources(s.id)}>
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
              <path d="M1 12h5l3-8 5 16 3-8h6"/></svg>
            <span>{s.name}<small>{detail}</small></span></button>;
        })}
        {draft.api_signals.map(s=>{
          const sim=override(draft,s.id);
          const current=apiSample(s);
          return <button className="signal-row" key={s.id} data-simulated={sim!==undefined}
            title={nativeBounds(s)} onClick={()=>sources(s.id)}>
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2"><circle cx="12" cy="12" r="9"/><path d="M3 12h18M12 3q-8 9 0 18q8-9 0-18"/></svg>
            <span>{s.name}<small>{sim!==undefined?(s.example?"Example · ":"Simulated · ")+(sim===null?"Missing":nativeValue(sim,s.unit)):
              current.value!==null?(output?.apiFixtures?"Example · ":"Live · ")+nativeValue(current.value,s.unit):"API · "+nativeBounds(s)}</small></span>
          </button>;
        })}
        {draft.command_signals.map(s=>{
          const sim=override(draft,s.id);
          const current=commandSample(s);
          return <button className="signal-row" key={s.id} onClick={()=>sources(s.id)}
            title={current.status} data-simulated={sim!==undefined}>
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2"><path d="m4 5 6 6-6 6m9 1h8"/></svg>
            <span>{s.name}<small>{sim!==undefined?"Simulated · "+(sim===null?"Missing":nativeValue(sim,s.unit)):
              current.value!==null?current.status.split(" · ")[0]+" · "+nativeValue(current.value,s.unit):"Command · "+nativeBounds(s)}</small></span>
          </button>;
        })}
        {!draft.signals.length && !draft.api_signals.length && !draft.command_signals.length && <p>Choose a source to create a signal.</p>}
        <div className="spacer"/>
        <p className="privacy">{draft.command_signals.length?"Live preview requests approved commands while visible. Resume keeps them running after Studio closes.":draft.api_signals.length?"Save selects this setup with lighting paused. Resume uses approved API sources and keeps running after Studio closes.":"Edits affect the preview only. Save selects a setup and leaves lighting paused. Resume sends it to your keyboard."}</p>
      </aside>
      <div className="canvas">
        {output?.commandActivation && (watching || fields.some(k=>k.provider==="command")) && <div className="command-preview">
          <span>{watching?"Live preview · Approved commands":hardware?"Command readings from keyboard output":
            approved?"Command preview · Cached readings only":"Command preview · Waiting for approval"}</span>
          {(watching||(!hardware && approved)) && <button aria-pressed={watching} onClick={()=>setWatch(watching?undefined:previewId)}>
            {watching?"Stop live preview":"Start live preview"}</button>}
        </div>}
        {idleCommands.map(c=><p className="context" key={c.key} role="status">
          {c.layer} · {c.status} <button className="link" onClick={()=>sources(c.id)}>Review signal</button>
        </p>)}
        {!!idleApi.length && <p className="context" role="status">API inputs · {idleApi.map(s=>s.label).join(" / ")} <button className="link"
          onClick={()=>sources(idleApi.find(s=>s.id===field?.id)?.id??idleApi[0].id)}>Review in Sources</button></p>}
        {warning && <p className="context" role="status">{warning}</p>}
        {draft.layers.some(l => !l.visualization && !l.solid) && <p className="context">Other layers are read-only. Keyboard input is simulated and external events are unavailable.</p>}
        <div className="stage">
          <div className="line">
            <div><h1>Wooting 80HE <span>ANSI</span></h1></div>
            <span className="count">{block ? block.layers.length+" layers · "+(target?"Shared target":"Mixed targets") : hidden ?? (pulse ? !layer?.enabled ? "Layer off" : !breath?.active || breath.period_ms==null ? "No reading"
              : breath.period_ms/1000+" s per breath" : indicator ? !layer?.enabled ? "Layer off" : alert?.health!=="ready" ? "No reading"
              : alert.band==null ? "Idle" : "Threshold "+(alert.band+1) : scale ? !layer?.enabled ? "Layer off" : !result?.active ? "Layer inactive"
              : target?.kind === "whole" ? "Entire keyboard" : targetCount + " selected"
              : meter && reading && reading.normalized !== null
              ? !layer?.enabled ? "Layer off" : !reading.active ? "Layer inactive" :
                reading.lit + " / " + (targetCount ?? 0) + " " + targetUnit + " filled" : "Preview")}</span>
          </div>
          <Keyboard key={JSON.stringify([formEpoch,selected,selectedGroup,target?.kind])} keys={keys} rgb={frame?.rgb} lightBarLeds={frame?.light_bar_leds}
            target={locked ? undefined : block && !target ? [] : selection} whole={target?.kind === "whole"}
            editWholeBar={!locked && target?.kind==="whole"} createBar={!draft.layers.length}
            scale={block ? !ordered : !!scale || !!indicator || !!pulse || !!layer?.solid} preserveOrder={ordered || (!!parent && !!meter)} setTarget={next => {
            if (block) return review({kind:"target",target:{kind:"selection",keys:next}});
            if (!next.length) { setError("Choose at least one key or LED. You can also switch the layer off."); return; }
            if (!draft.layers.length) return void addSolid(next);
            void edit({kind:"layer", id:selected, change:{kind:"set-target", target:{kind:"selection",keys:next}}});
          }}/>
          {!draft.layers.length && <div className="empty">
            <h2>Add a visualization</h2>
            <p>Click the light bar for a solid color or choose a signal for a meter, color scale, threshold indicator or pulse.</p>
            <button className="primary" onClick={() => sources()}>Choose source</button>
          </div>}
        </div>
        {layer && visualization && (reason || covering || brightness===0) &&
          <p className="preview-reason" role="status"><b>{layer.name}</b> · {reason ||
            (brightness===0 ? "Preview brightness is zero." : "Covered by "+(covering && covering.name)+".")}</p>}
        {presetLayer?.visualization && <BatteryPresets key={presetLayer.id} draft={draft} layer={presetLayer}
          group={battery} selected={selected}
          edit={edit} select={select} sample={sample} readings={evidence?.visualizations}/>}
        {hasPulses && <div className="line scale-reading">
          <button aria-pressed={steady} onClick={()=>setSteady(!steady)}>Steady preview</button>
          {steady && !hidden ? <span>Pulses stay bright here and breathe on the keyboard.</span> :
            pulse && breath?.brightness!=null ? <span>Pulse brightness · {Math.round(breath.brightness/255*100)}%</span> : null}
        </div>}
        {indicator && !hidden && <div className="line scale-reading">
          <span>{alert?.band!=null ? "Threshold at "+nativeValue(indicator.threshold.bands[alert.band]?.value_milli,field?.unit??command?.unit??"%") : "Idle state"}</span>
          {!layer?.enabled ? "Layer off" : alert?.health!=="ready" ? "No reading" :
            alert.resolved_rgb ? <b><i style={{background:hex(alert.resolved_rgb)}}/>{hex(alert.resolved_rgb)}</b> : "Transparent"}
        </div>}
        {scale && !hidden && <div className="line scale-reading">
          <span>Scale color · before brightness</span>
          {resolved ? <b><i style={{background:hex(resolved)}}/>{hex(resolved)}
            {result?.kind==="color-scale" && result.clamped && " · Clamped"}</b> : <span>No reading</span>}
        </div>}
        {field && visualization && <FieldPreview key={field.id} draft={draft} signal={field} sample={apiSample(field)} edit={edit}
          normalized={reading?.normalized} keys={meter ? targetCount : undefined}/>}
        {command && visualization && <FieldPreview key={command.id} draft={draft} signal={command} sample={commandSample(command)} edit={edit}
          normalized={reading?.normalized} keys={meter ? targetCount : undefined}/>}
        {signal && visualization && <SignalPreview draft={draft} signal={signal} sample={sample(signal.metric)} edit={edit} generation={generation}>
          {meter && <div className="line scaled"><span>Normalized · {signalRange(signal)}</span>
            <b>{reading?.normalized == null ? "—" : reading.normalized / 100 + "%"}</b>
          </div>}
          {meter && reading?.active && reading.lit === 0 && signal.metric !== "battery.charging" &&
            <p>Below the first {targetUnit==="LEDs"?"LED":"key"} at {(signal.min_bp + Math.ceil((signal.max_bp - signal.min_bp) / (targetCount ?? 1))) / 100}%.</p>}
        </SignalPreview>}
        <div className="preview-level"><label htmlFor="preview-limit">Preview brightness</label>
          <input id="preview-limit" type="range" min="0" max="255" value={brightness}
            onChange={e => setBrightness(e.currentTarget.valueAsNumber)}/>
          <output>{brightness} / 255</output></div>
      </div>
      {block?.group ? <GroupInspector save={()=>{setError("");setModal("save-visualization");}} key={formEpoch+":"+selectedGroup} draft={draft} edit={edit} select={select}
        group={block.group} layers={block.layers} openThreshold={openThreshold} readings={evidence?.visualizations} review={review}/>
        : layer?.solid ? <SolidInspector key={layer.id} layer={layer} color={layer.solid} edit={edit}/>
        : layer && visualization ? <Inspector parent={parent} selectGroup={selectGroup} key={formEpoch + ":" + layer.id + ":" + visualization.kind} draft={draft} layer={layer} edit={edit}
        value={result?.value_milli ?? (result?.value_bp!=null ? result.value_bp*10 : null)}
        visibility={{result, openThreshold, inspect:id=>sources(id), open:()=>{setError("");setModal("condition");}}}
        band={alert?.band??null} namedKeys={keys.map(([name]) => name)}
        sources={bind => sources(bind ? undefined : visualization.signal, bind)}/>
        : <aside className="inspector"><div className="block">
            {layer && <><b>{layer.name}</b><p>Read-only layer · Brightness {Math.round(layer.brightness / 255 * 100)}%</p></>}
            <b>Signal sources</b><p>Choose a system reading, command or web API field to create a reusable signal.</p>
            <button className="primary" onClick={() => sources()}>Open Sources</button>
          </div></aside>}
    </div>
    {threshold && (threshold.group.kind==="battery-status" ?
      <Dialog title="Battery cutoffs" close={closeThreshold}>
        <BatteryLimits draft={draft} group={threshold.group} edit={edit} close={closeThreshold}/>
        {error && <p role="alert">{error}</p>}
      </Dialog> :
      <ThresholdDialog {...threshold} draft={draft} edit={edit} error={error} close={closeThreshold}/>)}
    {groupReview && <GroupDialog lightBarLeds={frame?.light_bar_leds} action={groupReview} draft={draft} keys={keys} selected={selected}
      group={block?.group} layers={block?.layers??[]} edit={edit} error={error}
      close={()=>{setGroupReview(undefined);setError("");}}/>}
    {modal === "condition" && layer && <ConditionDialog openThreshold={openThreshold} layer={layer} draft={draft}
      sample={sample} apiSample={apiSample} commandSample={commandSample} edit={edit}
      error={error} close={close} sources={()=>sources()}/>}
    {modal === "new" && <Dialog title="New setup" close={close}>
      <div className="starters">
        <button className="starter" onClick={() => {close(); void edit({kind:"dashboard"});}}>
          <span className="line"><b>System dashboard</b><span className="badge">3 meters</span></span>
          {(["cpu.usage","memory.usage","battery.level"] as const).map((m,i) => {
            const {value, status} = sample(m);
            const count = [12,10,4][i];
            return <span className="starter-row" key={m}>
              <span>{labels[m]}<small>{["F1–F12","1–0","Arrow keys"][i]}</small></span>
              <span className="starter-keys" aria-hidden="true">
                {Array.from({length:count},(_,n) => <i key={n} data-lit={value !== null && (n+1)*10000 <= value*count}/>)}
              </span>
              <output>{display(m,value)}</output>
              {value === null && <small>{status}</small>}
            </span>;
          })}
        </button>
        <button className="starter" onClick={()=>{close(); void edit({kind:"light-bar-dashboard"});}}>
          <span className="line"><b>Light bar dashboard</b><span className="badge">10 LEDs</span></span>
          <span className="starter-keys bar-sample" aria-hidden="true">
            {["#2dd4bf","#98c580","#f9a64a","#f64f61","#38bdf8","#557fee","#7a60f3","#a855f7","#34d36a","#ff4150"].map(c=>
              <i key={c} style={{background:c}}/>)}
          </span>
          <small>CPU on 1–4, RAM on 5–8, charging on 9 and a CPU alert at 85% on 10.</small>
        </button>
        <button className="starter" onClick={()=>{setError("");setModal("battery-new");}}>
          <span className="line"><b>Battery status</b><span className="badge">Grouped · 3 layers</span></span>
          <small>Pulse green while charging and show amber or red when low. Adjust both cutoffs on the group.</small>
        </button>
        <button className="starter" onClick={()=>{setError("");setModal("wash");}}>
          <b>Temperature wash</b><span className="wash-strip" aria-hidden="true"/>
          <small>Color the entire keyboard with live weather or try Berlin offline.</small>
        </button>
        {output?.apiSources && <button className="starter" onClick={()=>{setPicker({weather:true});setModal("sources");}}>
          <b>Weather dashboard</b><small>Connect Open-Meteo for temperature, humidity and precipitation. Review before replacing your draft.</small>
        </button>}
        <button className="starter" onClick={() => {close(); void edit({kind:"new"});}}>
          <b>Blank setup</b><small>Choose your own signals, keys and colors.</small>
        </button>
      </div>
      <p>Starts an unsaved draft. Your keyboard keeps its current settings.</p>
      {draft.dirty && <p>Use Undo to recover your current edits before saving the new setup.</p>}
    </Dialog>}
    {modal === "wash" && <TemperatureWash draft={draft} close={close} edit={edit} error={error}
      generation={output?.apiSources && output.apiReadings ? generation : null}
      setup={()=>{setPicker({weather:true,wash:true});setModal("sources");}}/>}
    {(modal==="battery-new" || modal==="battery-add") && <BatteryStatus draft={draft} layer={layer}
      newSetup={modal==="battery-new"} edit={edit} close={close} error={error}/>}
    {(modal==="visualizations" || modal==="save-visualization") && <MyVisualizations
      engine={generation} supported={!!output?.visualizations} draft={draft} keys={keys} edit={edit} close={close}
      error={error} sources={()=>sources()} save={modal==="save-visualization"?block:undefined}/>}
    {modal === "sources" && <Sources visualizations={()=>{setError("");setModal("visualizations");}} key={generation} battery={()=>{setError("");setModal("battery-add");}} wash={picker.wash} commands={!!output?.commands} changed={refresh} apiActivation={!!output?.apiActivation} focus={focus} commandSample={commandSample} apiSample={apiSample} apiReadings={!!output?.apiReadings} api={!!output?.apiSources} fixtures={!!output?.apiFixtures} weather={picker.weather} draft={draft} keys={keys} sample={sample} generation={generation}
      edit={edit} error={error} close={close} initial={picker.initial} bind={picker.bind ? layer : undefined}/>}
    {(modal === "discard" || modal === "load") && <Dialog title="Discard draft changes?" close={close}>
      <p>{modal === "load" ? "Load the active setup from the engine" : "Restore the original draft"} and clear undo history. This cannot be undone.</p>
      <div className="actions"><button onClick={close}>Cancel</button><button className="primary"
        onClick={() => {void edit({kind:modal}); close();}}>{modal === "load" ? "Load active" : "Discard changes"}</button></div>
    </Dialog>}
  </div>;
}
