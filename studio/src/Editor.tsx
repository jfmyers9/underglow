import { useEffect, useState } from "react";
import { useLiveSamples } from "./useLiveSamples";
import { ramp, useDraft, useFrame, sameOrigin, type Origin } from "./draft";
import { Keyboard } from "./Keyboard";
import { Field, Inspector } from "./Inspector";

import { Sources } from "./Sources";
import { fieldTokens } from "./liveSamples";
import { type ApiSignal } from "./draft";
import { FieldPreview, SignalPreview } from "./SignalPreview";
import { fieldDemand,apiReading,nativeValue, nativeBounds,display, idleBatteryLayers, labels, metrics, needsReading, override, reading as sourceReading, signalRange, type Metric } from "./signals";
import { Dialog } from "./Dialog";
import { SetupActions, type Output } from "./SetupActions";

type Props = { refresh: () => void; output: Output | null; visible: boolean; generation: string | null; engine: string; active: Origin | null };
type Modal = "new" | "sources" | "discard" | "load" | null;

export function Editor({ visible, generation, engine, active, refresh, output }: Props) {
  const { draft, documentRevision, keys, selected, select, edit, loading, error, setError, formEpoch } = useDraft(active, refresh);
  const [modal, setModal] = useState<Modal>(null);
  const [picker, setPicker] = useState<{ initial?: string; bind?: boolean; weather?: boolean }>({});
  const [brightness, setBrightness] = useState(255);
  const layer = draft?.layers.find(l => l.id === selected);
  const meter = layer?.meter;
  const signal = draft?.signals.find(s => s.id === meter?.signal);
  const field=draft?.api_signals.find(s=>s.id===meter?.signal);
  const command=draft?.command_signals.find(s=>s.id===meter?.signal);
  const [inspect,focus]=useState<string>();
  const fields=output?.apiReadings ? fieldDemand(draft,modal==="sources"?inspect:undefined):[];
  const supported = output?.liveMetrics ?? [];
  const requested = metrics.filter(m => supported.includes(m) &&
    needsReading(draft, m, signal?.id, modal === "sources" || (modal === "new" && m !== "battery.charging")));
  // Keep enabled meters ahead of optional Sources panel readings at the protocol limit.
  const priority=(m:Metric)=>needsReading(draft,m,undefined,false)?2:
    Number(needsReading(draft,m,signal?.id,false));
  const demand=requested.sort((a,b)=>priority(b)-priority(a)).slice(0,16-fields.length);
  const {samples,fields:readings} = useLiveSamples(visible ? generation : null, !!output?.batch, demand, fields);
  const apiSample=(s:ApiSignal)=>apiReading(s,readings,engine,!!output?.apiReadings,!!output?.apiFixtures);
  const sample = (metric: Metric) => sourceReading(metric, engine, supported, samples);
  const overrides = Object.keys(draft?.overrides ?? {});
  const { frame, failed } = useFrame(visible, draft?.generation, !!draft?.animated,
    samples, brightness,
    JSON.stringify([generation, documentRevision, overrides]),fieldTokens(generation,readings));
  const reading = frame?.meters[selected];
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

  const idle = idleBatteryLayers(draft, samples);
  const warning = idle.length ? [...new Set(idle.map(l => sample(l.metric).status))].join(". ") +
    ". Idle until available · " + idle.map(l => l.name).join(", ") : "";
  const idleApi=draft.layers.flatMap(l=>{
    const s=draft.api_signals.find(s=>l.meter?.signal===s.id);
    if(!s || !l.enabled || override(draft,s.id)!==undefined)return [];
    const reading=readings.find(r=>r.key.connection_id===s.key.connection_id && r.key.field_id===s.key.field_id);
    return reading && reading.health!=="warming" && reading.health!=="ready"?[l.name+" · "+apiSample(s).status]:[];
  });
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
    {!!overrides.length && <div className="preview-banner">
      <span>Preview only · {overrides.length} {overrides.length === 1 ? "signal" : "signals"} using example or simulated values</span>
      <button className="link" disabled={loading} onClick={() => edit({kind:"all-live"})}>Return all to Live</button>
    </div>}
    {issue && modal !== "sources" && <div className="banner" role="alert">{issue}{error && <button onClick={() => setError("")}>Dismiss</button>}</div>}
    {changed && <div className="banner">The engine changed. Your draft is intact.
      <button onClick={() => draft.dirty ? setModal("load") : edit({kind:"load"})}>Load active</button></div>}
    <div className="workspace" inert={loading}>
      <aside className="sidebar">
        <div className="line"><b>Layers</b><span>{draft.layers.length}</span></div>
        <button className="primary" onClick={() => sources()}>＋ Add layer</button>
        <div className="layers">
          {draft.layers.map((item, index) => <div key={item.id} className="layer" data-selected={selected === item.id}>
            <button disabled={!item.meter} onClick={() => select(item.id)} aria-pressed={item.id === selected}>
              <i style={{ background: item.meter ? ramp(item.meter.colors) : "#666478" }}/>
              <span>{item.name}<small>{!item.enabled ? "Disabled" : item.meter
                ? item.meter.keys.length + (item.meter.keys.length === 1 ? " key" : " keys") : "Read-only"}</small></span>
            </button>
            {item.id === selected && draft.layers.length > 1 && <div className="order">
              {[true,false].map(up => <button key={String(up)} aria-label={up ? "Move layer up" : "Move layer down"}
                disabled={up ? index === 0 : index === draft.layers.length - 1}
                onClick={() => edit({ kind:"meter", id:item.id, change:{kind:"move",up} })}>{up ? "↑" : "↓"}</button>)}
            </div>}
          </div>)}
          {!draft.layers.length && <p>Add a layer to start lighting keys.</p>}
        </div>
        <div className="line"><b>Signals</b><button className="link" onClick={() => sources()}>Sources</button></div>
        {draft.signals.map(s => {
          const bp = override(draft, s.id);
          const current = sample(s.metric).value;
          const detail = bp !== undefined ? "Simulated · " + display(s.metric, bp)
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
            <span>{s.name}<small>{sim!==undefined?(s.example?"Example · ":"Simulated · ")+nativeValue(sim,s.unit):
              current.value!==null?(output?.apiFixtures?"Example · ":"Live · ")+nativeValue(current.value,s.unit):"API · "+nativeBounds(s)}</small></span>
          </button>;
        })}
        {draft.command_signals.map(s=><button className="signal-row" key={s.id} onClick={()=>sources(s.id)}
          data-simulated={override(draft,s.id)!==undefined}>
          <span>{s.name}<small>{override(draft,s.id)===undefined?"Command · Preview off":"Simulated · "+nativeValue(override(draft,s.id),s.unit)}</small></span>
        </button>)}
        {!draft.signals.length && !draft.api_signals.length && !draft.command_signals.length && <p>Choose a source to create a signal.</p>}
        <div className="spacer"/>
        <p className="privacy">{draft.command_signals.length?"Command signals are saved locally. Disable command layers to resume other lighting.":draft.api_signals.length?"Save selects this setup with lighting paused. Resume uses approved API sources and keeps running after Studio closes.":"Edits affect the preview only. Save selects a setup and leaves lighting paused. Resume sends it to your keyboard."}</p>
      </aside>
      <div className="canvas">
        {!!idleApi.length && <p className="context" role="status">Idle API meters · {idleApi.join(" / ")}</p>}
        {warning && <p className="context" role="status">{warning}</p>}
        {draft.layers.some(l => !l.meter) && <p className="context">Other layers are read-only. Keyboard input is simulated and external events are unavailable.</p>}
        <div className="stage">
          <div className="line">
            <div><h1>Wooting 80HE <span>ANSI</span></h1></div>
            <span className="count">{meter && reading && reading.normalized !== null
              ? !layer?.enabled ? "Layer off" : !reading.active ? "Layer inactive" :
                reading.lit + " / " + meter.keys.length + " keys filled" : "Preview"}</span>
          </div>
          <Keyboard key={formEpoch + ":" + selected} keys={keys} rgb={frame?.rgb} target={meter?.keys} setTarget={next => {
            if (!next.length) { setError("Choose at least one target key. You can also switch the layer off."); return; }
            void edit({kind:"meter", id:selected, change:{kind:"target", keys:next}});
          }}/>
          {!meter && <div className="empty">
            <h2>Add a gradient meter</h2>
            <p>Choose a reading or reuse a signal, then pick colors and keys.</p>
            <button className="primary" onClick={() => sources()}>Choose source</button>
          </div>}
        </div>
        {field && meter && <FieldPreview key={field.id} draft={draft} signal={field} sample={apiSample(field)} edit={edit}
          normalized={reading?.normalized} keys={meter.keys.length}/>}
        {command && meter && <FieldPreview key={command.id} draft={draft} signal={command} edit={edit}
          normalized={reading?.normalized} keys={meter.keys.length}/>}
        {signal && meter && <SignalPreview draft={draft} signal={signal} sample={sample(signal.metric)} edit={edit} generation={generation}>
          <div className="line scaled"><span>Normalized · {signalRange(signal)}</span>
            <b>{reading?.normalized == null ? "—" : reading.normalized / 100 + "%"}</b>
          </div>
          {reading?.active && reading.lit === 0 && signal.metric !== "battery.charging" &&
            <p>Below the first key at {(signal.min_bp + Math.ceil((signal.max_bp - signal.min_bp) / meter.keys.length)) / 100}%.</p>}
        </SignalPreview>}
        <div className="preview-level"><label htmlFor="preview-limit">Preview brightness</label>
          <input id="preview-limit" type="range" min="0" max="255" value={brightness}
            onChange={e => setBrightness(e.currentTarget.valueAsNumber)}/>
          <output>{brightness} / 255</output></div>
      </div>
      {layer && meter ? <Inspector key={formEpoch + ":" + layer.id} draft={draft} layer={layer} edit={edit}
        sources={bind => sources(bind ? undefined : meter.signal, bind)}/>
        : <aside className="inspector"><div className="block">
            <b>Signal sources</b><p>Choose a system reading or web API field to create a reusable signal.</p>
            <button className="primary" onClick={() => sources()}>Open Sources</button>
          </div></aside>}
    </div>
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
        {output?.apiSources && <button className="starter" onClick={()=>{setPicker({weather:true});setModal("sources");}}>
          <b>Weather dashboard</b><small>Connect Open-Meteo for temperature, humidity and precipitation. Review before replacing your draft.</small>
        </button>}
        <button className="starter" onClick={() => {close(); void edit({kind:"new"});}}>
          <b>Blank setup</b><small>Choose your own signals, keys and gradients.</small>
        </button>
      </div>
      <p>Starts an unsaved draft. Your keyboard keeps its current settings.</p>
      {draft.dirty && <p>Use Undo to recover your current edits before saving the new setup.</p>}
    </Dialog>}
    {modal === "sources" && <Sources key={generation} commands={!!output?.commands} changed={refresh} apiActivation={!!output?.apiActivation} focus={focus} apiSample={apiSample} apiReadings={!!output?.apiReadings} api={!!output?.apiSources} fixtures={!!output?.apiFixtures} weather={picker.weather} draft={draft} keys={keys} sample={sample} generation={generation}
      edit={edit} error={error} close={close} initial={picker.initial} bind={picker.bind ? layer : undefined}/>}
    {(modal === "discard" || modal === "load") && <Dialog title="Discard draft changes?" close={close}>
      <p>{modal === "load" ? "Load the active setup from the engine" : "Restore the original draft"} and clear undo history. This cannot be undone.</p>
      <div className="actions"><button onClick={close}>Cancel</button><button className="primary"
        onClick={() => {void edit({kind:modal}); close();}}>{modal === "load" ? "Load active" : "Discard changes"}</button></div>
    </Dialog>}
  </div>;
}
