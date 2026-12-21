import { useEffect, useState } from "react";
import { useLiveSamples } from "./useLiveSamples";
import { ramp, useDraft, useFrame, sameOrigin, type Origin } from "./draft";
import { Keyboard } from "./Keyboard";
import { Field, Inspector } from "./Inspector";

import { Sources } from "./Sources";
import { SignalPreview } from "./SignalPreview";
import { display, idleBatteryLayers, labels, metrics, needsReading, override, reading as sourceReading, signalRange, type Metric } from "./signals";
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
  const supported = output?.liveMetrics ?? [];
  const requested = metrics.filter(m => supported.includes(m) &&
    needsReading(draft, m, signal?.id, modal === "sources" || (modal === "new" && m !== "battery.charging")));
  const samples = useLiveSamples(visible ? generation : null, !!output?.batch, requested);
  const sample = (metric: Metric) => sourceReading(metric, engine, supported, samples);
  const overrides = Object.keys(draft?.overrides ?? {});
  const { frame, failed } = useFrame(visible, draft?.generation, !!draft?.animated,
    samples, brightness,
    JSON.stringify([generation, documentRevision, overrides]));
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
      <SetupActions draft={draft} edit={edit} active={active} output={output} engine={engine}
        changed={changed} batteryWarning={warning}/>
    </div>
    {!!overrides.length && <div className="preview-banner">
      <span>Preview only · {overrides.length} {overrides.length === 1 ? "signal" : "signals"} simulated</span>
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
        {!draft.signals.length && <p>Choose a source to create a signal.</p>}
        <div className="spacer"/>
        <p className="privacy">Edits affect the preview only. Save selects a setup and leaves lighting paused. Resume sends it to your keyboard.</p>
      </aside>
      <div className="canvas">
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
        sources={bind => sources(bind ? undefined : signal?.id, bind)}/>
        : <aside className="inspector"><div className="block">
            <b>System readings</b><p>Create a reusable signal or add a meter to your keyboard.</p>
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
          <b>Weather source</b><small>Connect Open-Meteo and choose fields. Keeps your current setup.</small>
        </button>}
        <button className="starter" onClick={() => {close(); void edit({kind:"new"});}}>
          <b>Blank setup</b><small>Choose your own signals, keys and gradients.</small>
        </button>
      </div>
      <p>Starts an unsaved draft. Your keyboard keeps its current settings.</p>
      {draft.dirty && <p>Use Undo to recover your current edits before saving the new setup.</p>}
    </Dialog>}
    {modal === "sources" && <Sources key={generation} api={!!output?.apiSources} fixtures={!!output?.apiFixtures} weather={picker.weather} draft={draft} keys={keys} sample={sample} generation={generation}
      edit={edit} error={error} close={close} initial={picker.initial} bind={picker.bind ? layer : undefined}/>}
    {(modal === "discard" || modal === "load") && <Dialog title="Discard draft changes?" close={close}>
      <p>{modal === "load" ? "Load the active setup from the engine" : "Restore the original draft"} and clear undo history. This cannot be undone.</p>
      <div className="actions"><button onClick={close}>Cancel</button><button className="primary"
        onClick={() => {void edit({kind:modal}); close();}}>{modal === "load" ? "Load active" : "Discard changes"}</button></div>
    </Dialog>}
  </div>;
}
