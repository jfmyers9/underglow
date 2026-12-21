import { useEffect, useState } from "react";
import { useLiveSamples } from "./useLiveSamples";
import { ramp, useDraft, useFrame, sameOrigin, type Origin, type Signal } from "./draft";
import { Keyboard } from "./Keyboard";
import { Field, Inspector } from "./Inspector";

import { Dialog } from "./Dialog";
import { SetupActions, type Output } from "./SetupActions";

function signalRange(signal: Signal) {
  return signal.metric === "battery.charging" ? "On / off" : `${signal.min_bp / 100}–${signal.max_bp / 100}%`;
}

function History({ sequence, value }: { sequence?: string; value: number | null }) {
  const [points, setPoints] = useState<number[]>([]);
  useEffect(() => {
    setPoints(before => value === null ? [] : [...before.slice(-59), value]);
  }, [sequence, value]);
  const path = points.map((n, i) => (i === 0 ? "M" : "L") + (60 - points.length + i) * 10 + " " + (100 - n / 100)).join(" ");
  return <svg className="history" viewBox="0 0 590 100" preserveAspectRatio="none" aria-label="Recent CPU usage">
    <defs><linearGradient id="trace" x1="0" y1="0" x2="0" y2="1">
      <stop stopColor="#54e7c3" stopOpacity=".36"/><stop offset="1" stopColor="#54e7c3" stopOpacity=".02"/>
    </linearGradient></defs>
    {[0,25,50,75,100].map(y => <path key={y} d={"M0 "+y+" h590"} stroke="#34343d" strokeDasharray="4 5"/>)}
    {points.length > 0 && <>
      <path d={path + " V100 H" + (60-points.length)*10 + " Z"} fill="url(#trace)"/>
      <path d={path} stroke="#5adbb9" strokeWidth="2" fill="none" vectorEffect="non-scaling-stroke"/>
    </>}
  </svg>;
}

type Props = { refresh: () => void; output: Output | null; visible: boolean; generation: string | null; engine: string; active: Origin | null };
type Modal = "sources" | "discard" | "load" | null;

export function Editor({ visible, generation, engine, active, refresh, output }: Props) {
  const { draft, keys, selected, select, edit, loading, error, setError, formEpoch } = useDraft(active, refresh);
  const [modal, setModal] = useState<Modal>(null);
  const [live, setLive] = useState(true);
  const [simulated, setSimulated] = useState(5000);
  const [brightness, setBrightness] = useState(255);
  const hasMemory = !!output?.liveMetrics.includes("memory.usage");
  const memoryEnabled = !!draft?.layers.some(l => l.enabled && l.meter &&
    draft.signals.some(s => s.id === l.meter?.signal && s.metric === "memory.usage"));
  const samples = useLiveSamples(visible ? generation : null, !!output?.batch,
    live && !!output?.liveMetrics.includes("cpu.usage"), hasMemory && (memoryEnabled || modal === "sources"));
  const sample = samples["cpu.usage"];
  const ram = samples["memory.usage"];
  const memoryBp = ram?.value_bp ?? null;
  const ramPercent = memoryBp === null ? "—" : (memoryBp / 100).toFixed(2) + "%";
  const ramMessage = !output ? "Connect to the engine to read RAM."
    : !hasMemory ? "Update the engine for live RAM usage."
    : !ram || ram.health === "warming" ? "Reading physical memory…"
    : ram.health === "stale" ? "Waiting for fresh memory data…"
    : ram.health === "unavailable" ? "RAM usage unavailable. Retrying…"
    : "Sample age " + ((ram.age_ms ?? 0) / 1000).toFixed(1) + " s";
  const valueBp = live ? sample?.value_bp ?? null : simulated;
  const message = !generation
    ? engine === "connected" || engine === "incompatible" ? "Update the engine for live CPU usage."
    : engine === "connecting" ? "Connecting…" : "Engine offline. Choose Simulate to preview."
    : !sample ? "Waiting for the engine…"
    : sample.health === "warming" ? "Measuring the first CPU interval…"
    : sample.health === "stale" ? "Sample expired. Waiting for fresh data…"
    : sample.health === "unavailable" ? "CPU usage unavailable. Retrying…"
    : "Sample age " + ((sample.age_ms ?? 0) / 1000).toFixed(1) + " s";
  const { frame, failed } = useFrame(visible, draft?.generation, !!draft?.animated,
    valueBp, memoryEnabled ? memoryBp : null, brightness, (generation ?? "offline") + (live ? ":live" : ":simulation"));
  const layer = draft?.layers.find(l => l.id === selected);
  const meter = layer?.meter;
  const signal = draft?.signals.find(s => s.id === meter?.signal);
  const reading = frame?.meters[selected];
  const percent = valueBp === null ? "—" : (valueBp / 100).toFixed(2) + "%";
  const close = () => setModal(null);
  const sources = () => setModal("sources");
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

  const changed = !!(draft.origin && active && !sameOrigin(draft.origin, active));
  function showSignal(id: string) {
    const linked = draft?.layers.find(l => l.meter?.signal === id);
    if (linked) {
      select(linked.id);
      requestAnimationFrame(() => document.querySelector<HTMLInputElement>('[aria-label="Signal name"]')?.focus());
    } else sources();
  }
  function add(signal: string | null, metric?: "memory.usage") {
    close();
    void edit({ kind:"add", signal, metric });
  }
  const issue = error || (failed ? "Could not render this frame." : "");
  return <div className="editor">
    <div className="toolbar" inert={loading}>
      <Field name="Setup name" value={draft.name} commit={name => edit({ kind:"rename", name })}/>
      <span className="badge">{loading ? "Working…" : draft.dirty ? "Unsaved" : draft.stored ? "Saved" : "Draft"}</span>
      <div className="spacer"/>
      <button onClick={() => edit({ kind:"new" })}>New setup</button>

      <button disabled={!draft.undo} title="Undo (⌘/Ctrl Z)" onClick={() => edit({ kind:"undo" })}>↶ Undo</button>
      <button disabled={!draft.dirty} onClick={() => setModal("discard")}>Discard</button>
      <SetupActions draft={draft} edit={edit} active={active} output={output} engine={engine}
        live={live} changed={changed}/>
    </div>
    {issue && <div className="banner" role="alert">{issue}{error && <button onClick={() => setError("")}>Dismiss</button>}</div>}
    {changed && <div className="banner">The engine changed. Your draft is intact.
      <button onClick={() => draft.dirty ? setModal("load") : edit({kind:"load"})}>Load active</button></div>}
    <div className="workspace" inert={loading}>
      <aside className="sidebar">
        <div className="line"><b>Layers</b><span>{draft.layers.length}</span></div>
        <button className="primary" onClick={sources}>＋ Add layer</button>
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
        <div className="line"><b>Signals</b><button className="link" onClick={sources}>Sources</button></div>
        {draft.signals.map(signal => <button key={signal.id} className="signal-row" onClick={() => showSignal(signal.id)}>
          <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
            <path d="M1 12h5l3-8 5 16 3-8h6"/></svg>
          <span>{signal.name}<small>{signalRange(signal)}</small></span></button>)}
        {!draft.signals.length && <p>Choose a source to create a signal.</p>}
        <div className="spacer"/>
        <p className="privacy">Edits affect the preview only. Save selects a setup and leaves lighting paused. Resume sends it to your keyboard.</p>
      </aside>
      <div className="canvas">
        {draft.signals.some(s => s.metric.startsWith("battery.")) && <p className="context">Battery meters stay idle until battery sampling is available.</p>}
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
            <h2>Add a CPU gradient meter</h2>
            <p>Connect system CPU usage to F1–F12, then pick your own colors and keys.</p>
            <button className="primary" onClick={sources}>Choose source</button>
          </div>}
        </div>
        <div className="monitor">
          <div className="line"><b>{live ? "System CPU usage" : "Simulated CPU usage"}</b>
            <div className="modes" role="group" aria-label="CPU input">
              <button aria-pressed={live} onClick={() => setLive(true)}>Live</button>
              <button aria-pressed={!live} onClick={() => setLive(false)}>Simulate</button>
            </div>
          </div>
          <div className="measure">
            <div><output aria-label="CPU usage">{percent}</output>
              <p>{live ? message : "Private simulation"}</p></div>
            {live ? <History key={generation} sequence={sample?.sequence} value={valueBp}/> :
              <div className="simulation">
                <input aria-label="Simulated CPU usage" type="range" min="0" max="10000" value={simulated}
                  aria-valuetext={percent} onChange={e => setSimulated(e.currentTarget.valueAsNumber)}/>
                <div className="shortcuts">{[0,2500,5000,7500,9999,10000].map(bp =>
                  <button key={bp} aria-pressed={bp===simulated} onClick={() => setSimulated(bp)}>{bp/100}%</button>)}</div>
              </div>}
          </div>
          {memoryEnabled && <div className="line scaled">
            <span>System RAM usage · {ramMessage}</span>
            <output aria-label="RAM usage">{ramPercent}</output>
          </div>}
          {signal?.metric === "cpu.usage" && <div className="line scaled">
            <span>{signal.name} · normalized</span>
            <b>{reading?.normalized == null ? "—" : reading.normalized / 100 + "%"}</b>
          </div>}
        </div>
        <div className="preview-level"><label htmlFor="preview-limit">Preview brightness</label>
          <input id="preview-limit" type="range" min="0" max="255" value={brightness}
            onChange={e => setBrightness(e.currentTarget.valueAsNumber)}/>
          <output>{brightness} / 255</output></div>
      </div>
      {layer && meter ? <Inspector key={formEpoch + ":" + layer.id} draft={draft} layer={layer} edit={edit} sources={sources}/>
        : <aside className="inspector"><div className="block">
            <b>System source</b><h2>CPU usage</h2><p>Create a named signal and a linked gradient meter in one step.</p>
            <button className="primary" onClick={() => add(null)}>Use in Studio</button>
          </div></aside>}
    </div>
    {modal === "sources" && <Dialog title="Sources" close={close}>
      <div className="source">
        <div className="label">System</div>
        <div className="line"><h2>CPU usage</h2><output>{percent}</output></div>
        <p>{live ? message : "Simulated input · switch to Live for real CPU usage"}</p>
        <p>Create a signal spanning 0–100% and a gradient meter on F1–F12.</p>
        <button className="primary" onClick={() => add(null)}>Use in Studio</button>
      </div>
      <div className="source memory">
        <div className="label">System</div>
        <div className="line"><h2>RAM usage</h2><output>{ramPercent}</output></div>
        <p>{ramMessage}</p>
        <p>Show physical memory in use on the number row, from 1 through 0. Swap is excluded.</p>
        <button className="primary" disabled={!hasMemory} onClick={() => add(null, "memory.usage")}>Add RAM meter</button>
      </div>
      {!!draft.signals.length && <><h3>Reuse a signal</h3>
        {draft.signals.map(s => {
          const count = draft.layers.filter(l => l.meter?.signal === s.id).length;
          return <div className="line reuse" key={s.id}>
            <div>{s.name}<p>{signalRange(s)} · {count} linked {count === 1 ? "layer" : "layers"}</p></div>
            {!count && <button onClick={() => edit({kind:"delete-signal", id:s.id})}>Delete</button>}
            <button onClick={() => add(s.id)}>Add meter</button>
          </div>;
        })}</>}
    </Dialog>}
    {(modal === "discard" || modal === "load") && <Dialog title="Discard draft changes?" close={close}>
      <p>{modal === "load" ? "Load the active setup from the engine" : "Restore the original draft"} and clear undo history. This cannot be undone.</p>
      <div className="actions"><button onClick={close}>Cancel</button><button className="primary"
        onClick={() => {void edit({kind:modal}); close();}}>{modal === "load" ? "Load active" : "Discard changes"}</button></div>
    </Dialog>}
  </div>;
}
