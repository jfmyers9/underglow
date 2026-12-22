import { invoke } from "@tauri-apps/api/core";
import { useEffect, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import { waitingForWeather } from "./signals";
import { Editor } from "./Editor";
import "./studio.css";
import "./editor.css";
import "./scale.css";

type Details = {
  weather_wait: {next_run_ms:number|null}|null;
  command_activation:boolean; command_fixtures:boolean; command_builder:boolean; api_sources: boolean; api_readings:boolean; api_activation:boolean; api_fixtures: boolean;
  live_metrics: string[];
  batch: boolean;
  color_scale: boolean;
  signal_conditions: boolean;
  layer_groups: boolean;
  visualizations: boolean;
  gradient_meter: boolean;
  signal_pulse: boolean;
  threshold_indicator: boolean;
  can_save: boolean;
  can_resume: boolean;
  generation: string;
  setup_versions: number[];
  library_revision: string;
  command_revision: string | null;
  active_setup: { id: string; name: string; revision: string } | null;
};

type Status = {
  kind: "connected";
  state: string;
  brightness: number;
  has_error: boolean;
  mode: string;
  protocol: number;
  studio: Details | null;
};

const messages = {
  connecting: ["Connecting", "Looking for the local Underglow engine…"],
  offline: ["Engine offline", "Use Start engine in the editor. Studio reconnects automatically."],
  incompatible: ["Incompatible protocol", "This engine uses a different control protocol. Update Studio and the engine to matching versions."],
  failed: ["Couldn’t read engine status", "Check access to the local engine and verify that it responds to the CLI."],
};

type Connection = Status | { kind: keyof typeof messages };

function useEngine() {
  const [connection, setConnection] = useState<Connection>({ kind: "connecting" });
  const [busy, setBusy] = useState(false);
  const refresh = useRef<() => void>(() => {});

  useEffect(() => {
    let disposed = false;
    let pending = false;
    let timer: number;
    async function check() {
      if (pending || disposed || document.hidden) return;
      window.clearTimeout(timer);
      pending = true;
      setBusy(true);
      try {
        const result = await invoke<Connection>("engine_status");
        if (!disposed) setConnection(result);
      } catch {
        if (!disposed) setConnection({ kind: "failed" });
      } finally {
        pending = false;
        if (!disposed) {
          setBusy(false);
          timer = window.setTimeout(check, 2000);
        }
      }
    }
    refresh.current = check;
    void check();
    document.addEventListener("visibilitychange", check);
    return () => {
      disposed = true;
      window.clearTimeout(timer);
      document.removeEventListener("visibilitychange", check);
    };
  }, []);
  return { connection, busy, refresh: () => refresh.current() };
}

function Brand() {
  return <div className="brand">
    <svg aria-hidden="true" viewBox="0 0 28 28" fill="none">
      <path d="m3 16 3-8M8 21 14 5m0 18 6-16m0 13 4-10" stroke="url(#mark)" strokeWidth="3.8" strokeLinecap="round" />
      <defs><linearGradient id="mark"><stop stopColor="#548aff"/><stop offset=".54" stopColor="#a569ff"/><stop offset="1" stopColor="#ff65ad"/></linearGradient></defs>
    </svg>
    Underglow <span>Studio</span>
  </div>;
}

function SetupArt() {
  return <svg className="art" aria-hidden="true" viewBox="0 0 440 180" preserveAspectRatio="none" fill="none">
    <defs><linearGradient id="wave">
      <stop stopColor="#7066ff" stopOpacity="0"/><stop offset=".42" stopColor="#8570ff"/>
      <stop offset=".68" stopColor="#cf9aff"/><stop offset="1" stopColor="#fc60aa"/>
    </linearGradient></defs>
    {Array.from({length: 32}, (_, i) =>
      <path key={i} stroke="url(#wave)" strokeWidth="1.2"
        d={`M0 ${105+i*2} C125 ${270-i*8} 165 ${-135+i*10} 264 ${73+i*2} S375 ${128-i*6} 465 ${30+i*3}`}/>)}
  </svg>;
}

function Overview({ status }: { status: Status }) {
  const { studio, brightness, state } = status;
  const setup = studio?.active_setup;
  return <>
    {studio ? <section className="setup">
      <SetupArt/>
      <div className="setup-info">
        <div className="label">{setup ? "Current setup" : "Legacy profile"}</div>
        <h2>{setup?.name ?? status.mode}</h2>
        {setup ? <div className="metadata"><span>Setup ID <code>{setup.id}</code></span>
          <span>Revision <code>{setup.revision}</code></span></div>
          : <p>This profile has no setup ID or revision.</p>}
      </div>
    </section> : <section className="notice">
      <h2>Basic status only</h2>
      <p>Upgrade the engine to see setup details.</p>
    </section>}
    <div className="stats">
      <section>
        <h3>Lighting</h3>
        <strong className="state">{state}</strong>
        <p>{status.has_error ? "The engine reported an error. Check CLI status for details."
          : state === "paused" ? "Resume a saved setup from the editor."
          : studio?.weather_wait ? waitingForWeather(studio.weather_wait.next_run_ms)
          : state === "active" ? "The engine is driving the keyboard."
          : state === "retrying" ? "The engine is retrying the connection."
          : "Check engine diagnostics for details."}</p>
      </section>
      <section>
        <h3>Brightness</h3>
        <strong>{brightness} <small>/ 255</small></strong>
        <progress aria-label="Brightness" value={brightness} max={255}/>
      </section>
    </div>
    <section className="details">
      <h3>Engine details</h3>
      <dl>
        <div><dt>Protocol</dt><dd>v{status.protocol}</dd></div>
        {studio && <>
          <div><dt>Live metrics</dt><dd>{studio.live_metrics.join(", ") || "Unavailable"}</dd></div>
          <div><dt>Setup versions</dt><dd>{studio.setup_versions.map(v => "v" + v).join(", ")}</dd></div>
          <div><dt>Library revision</dt><dd>{studio.library_revision}</dd></div>
          <div><dt>Engine generation</dt><dd>{studio.generation}</dd></div>
        </>}
      </dl>
    </section>
  </>;
}

function App() {
  const { connection, busy, refresh } = useEngine();
  const connected = connection.kind === "connected";
  const [preview, setPreview] = useState(true);
  return <>
    <header>
      <Brand/>
      <nav aria-label="Studio views">
        <button aria-pressed={preview} onClick={() => setPreview(true)}>Editor</button>
        <button aria-pressed={!preview} onClick={() => setPreview(false)}>Engine</button>
      </nav>
      <div role="status" className={"connection " + connection.kind}>
        {connected ? "Engine connected" : messages[connection.kind][0]}
      </div>
    </header>
    <main className={preview ? "editing" : undefined}>
      <div hidden={!preview}>
        <Editor visible={preview} refresh={refresh}
          output={connected ? {
            state: connection.state, error: connection.has_error, brightness: connection.brightness,
            commands: !!connection.studio?.command_builder,
            commandActivation: !!connection.studio?.command_activation,
            commandFixtures: !!connection.studio?.command_fixtures,
            apiSources: !!connection.studio?.api_sources, apiReadings:!!connection.studio?.api_readings,apiActivation:!!connection.studio?.api_activation, apiFixtures: !!connection.studio?.api_fixtures,
            commandRevision: connection.studio?.command_revision ?? null,
            setupVersions: connection.studio?.setup_versions ?? [],
            liveMetrics: connection.studio?.live_metrics ?? [], batch: !!connection.studio?.batch,
            colorScale: !!connection.studio?.color_scale,
            signalPulse: !!connection.studio?.signal_pulse,
            signalConditions: !!connection.studio?.signal_conditions,
            visualizations: !!connection.studio?.visualizations,
            layerGroups: !!connection.studio?.layer_groups,
            gradientMeter: !!connection.studio?.gradient_meter,
            thresholdIndicator: !!connection.studio?.threshold_indicator,
            canSave: !!connection.studio?.can_save, canResume: !!connection.studio?.can_resume,
            name: connection.studio?.active_setup?.name,
          } : null}
          active={connected && connection.studio?.active_setup ? {
            generation: connection.studio.generation, library_revision: connection.studio.library_revision,
            id: connection.studio.active_setup.id, revision: connection.studio.active_setup.revision,
          } : null}
          generation={connected && connection.studio?.live_metrics.length ? connection.studio.generation : null}
          engine={connection.kind}/>
      </div>
      <div hidden={preview}>
        <div className="title">
          <h1>Engine overview</h1>
          <button onClick={refresh} disabled={busy}>
            <svg aria-hidden="true" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round">
              <path d="M20 5v6h-6M20 11a8 8 0 1 0-1.4 6"/>
            </svg>
            {connected ? "Refresh" : "Retry"}
          </button>
        </div>
        {connected ? <Overview status={connection}/> : <section className="notice">
          <h2>{messages[connection.kind][0]}</h2><p>{messages[connection.kind][1]}</p>
        </section>}
        <footer>Read-only · {connected ? "Updates automatically" : "Checking for an engine automatically"}</footer>
      </div>
    </main>
  </>;
}

createRoot(document.getElementById("root")!).render(<App/>);
