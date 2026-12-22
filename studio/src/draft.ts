import { selectionAfter, type Selection, type LayerGroup, type ComparisonRef } from "./groups";
import { Channel, invoke } from "@tauri-apps/api/core";
import { useEffect, useRef, useState } from "react";

import type { LiveMetric, Samples, FieldKey } from "./liveSamples";

export type RGB = [number, number, number];
export type Stops = [RGB, RGB, RGB];
export type Key = [name: string, row: number, column: number];
export type Signal = {
  metric: LiveMetric;
  id: string; name: string; min_bp: number; max_bp: number;
};
export type FieldSettings = {name:string;unit:string;min_milli:number;max_milli:number};
export type CommandSignal = FieldSettings & {id:string;key:FieldKey};
export type ApiSignal = FieldSettings & {offline?:boolean; example:boolean; id:string;key:FieldKey};
export type ColorStop = { value_milli: number; color: RGB };
export type Target = { kind: "whole" } | { kind: "selection"; keys: string[] };
export type Threshold = { bands: ColorStop[]; idle_color?: RGB; deadband_milli: number };
export type SignalPulse = {
  color: RGB; period_at_min_ms: number; period_at_max_ms: number;
  low_brightness: number; high_brightness: number;
};
export const visualizationNames = {
  "signal-pulse":"Signal pulse", "threshold-indicator":"Threshold indicator",
  "gradient-meter":"Gradient meter", "color-scale":"Color scale",
};
export type Visualization =
  | { kind: "signal-pulse"; signal: string; pulse: SignalPulse }
  | { kind: "threshold-indicator"; signal: string; threshold: Threshold }
  | { kind: "gradient-meter"; signal: string; colors: Stops }
  | { kind: "color-scale"; signal: string; stops: ColorStop[] };
export type StopPolicy = "keep" | "reset";
export type Condition = {signal_id:string} & (
  | {op:"is-on" | "is-off"}
  | {op:"lt" | "lte" | "gt" | "gte" | "eq" | "ne"; value_milli:number}
);
export type ConditionGroup = { match: "all" | "any"; conditions: Condition[] };
export type ExternalActivation = {source:string; instance?:string} & (
  | {kind:"while-state"; state?:string}
  | {kind:"on-event"; event:string; duration_ms:number}
  | {kind:"on-transition"; from_state?:string; state:string; duration_ms:number}
);
type Verdict = "pass" | "fail" | "unknown";
type Health = "ready" | "warming" | "stale" | "unavailable";
export type Layer = { solid?: RGB; show_when?:ConditionGroup; external_activation?: ExternalActivation; opaque: boolean; id: string; name: string; enabled: boolean; brightness: number;
  visualization: Visualization | null; target: Target | null };
export type VisualizationReading = {
  signal_id: string; active: boolean; health: Health;
  activation_active?: boolean;
  show_when?: {result: Verdict; rows: {index:number; signal_id:string; result:Verdict; health:Health; value_milli:number|null}[]};
  value_bp: number | null; value_milli: number | null; unit: string | null;
} & (
  | { kind: "gradient-meter"; normalized_bp: number | null; lit_count: number }
  | { kind: "signal-pulse"; period_ms: number | null; brightness: number | null }
  | { kind: "threshold-indicator"; band: number | null; resolved_rgb: RGB | null }
  | { kind: "color-scale"; resolved_rgb: RGB | null; clamped: boolean }
);
export type Origin = { generation: string; id: string; revision: string; library_revision: string };
export type Draft = {
  layer_groups: LayerGroup[];
  battery_candidates: {ids:string[]; problem:string|null}[];
  schema_version: number;
  generation: string; name: string; dirty: boolean; undo: boolean; selected: boolean; stored: boolean;
  overrides: Record<string, number | null>;
  command_signals: CommandSignal[];
  origin: Origin | null; api_signals:ApiSignal[]; signals: Signal[]; layers: Layer[]; animated: boolean;
};
export type Change =
  | { kind:"set-solid"; color:RGB }
  | { kind: "set-conditions"; group: ConditionGroup; create: Pick<Signal,"id"|"name"|"metric">[] }
  | { kind: "clear-condition" }
  | { kind: "set-pulse"; pulse: SignalPulse }
  | { kind: "set-threshold"; threshold: Threshold }
  | { kind: "set-target"; target: Target }
  | { kind: "set-stops"; stops: ColorStop[] }
  | { kind: "insert-stop"; after:number }
  | { kind: "move-to-bottom" }
  | { kind: "bind-keeping-stops" | "bind-resetting-stops"; signal: string }
  | { kind: "convert"; visualization: Visualization["kind"]; target?: Target }
  | { kind: "name"; name: string }
  | { kind: "target"; keys: string[] }
  | { kind: "colors"; colors: Stops }
  | { kind: "brightness"; brightness: number }
  | { kind: "enable"; enabled: boolean }
  | { kind: "move"; up: boolean }
  | { kind: "bind"; signal: string }
  | { kind: "remove" };
export type Destination = {kind:"signal-pulse"; target:Target} | {kind:"threshold-indicator"; target:Target} | {kind:"color-scale"; target:Target; stops?:ColorStop[]; temperature?:boolean} | { kind: "standalone" } | { kind: "meter"; keys: string[] } | { kind: "bind"; layer: string; policy?:StopPolicy };
export type PreviewInput = {id:string; value:
  | {kind:"system"; value_bp:number} | {kind:"field"; value_milli:number}
  | {kind:"unavailable"} | {kind:"live"}};
export type GroupChange = Extract<Change,{kind:"move"|"enable"|"name"|"set-target"|"remove"}> |
  {kind:"duplicate"|"ungroup"} |
  {kind:"link-thresholds"; name:string; signal_id:string; comparisons:ComparisonRef[]; value_milli:number} |
  {kind:"update-threshold"; parameter_id:string; name:string; value_milli:number} |
  {kind:"unlink-threshold"; parameter_id:string};
export type Edit =
  | {kind:"insert-visualization";engine:string;revision:string;id:string;choices:Record<string,string>;target?:Target}
  | {kind:"edit-battery-status";id:string;critical_milli:number;warning_milli:number;target?:Target}
  | {kind:"resolve-layer";id:string;group_id:string;unlink:string[];convert_battery:boolean;change:Change}
  | { kind:"group-battery-status"; members:string[]; name:string; custom_id?:string }
  | { kind:"add-solid"; keys:string[]; color:RGB }
  | { kind:"create-group"; name:string; members:string[] }
  | { kind:"group"; id:string; change:GroupChange }
  | {kind:"simulate-batch"; inputs:PreviewInput[]}
  | { kind:"battery-status"; new_setup:boolean; level?:string; charging?:string; replace?:string }
  | { kind:"add-pulse"; signal:string; target:Target }
  | { kind:"edit-pulse"; id:string; update:Partial<SignalPulse> }
  | { kind:"edit-threshold"; id:string; update:(current:Threshold)=>Threshold }
  | { kind:"add-threshold"; signal:string; target:Target }
  | { kind:"edit-stops"; id:string; update:(stops:ColorStop[])=>ColorStop[] }
  | { kind: "temperature-wash"; connection_id:string; field:{field_id:string;unit:string;example:number|null} }
  | { kind: "add-scale"; signal:string; target:Target; stops?:ColorStop[]; temperature?:boolean }
  | { kind: "layer"; id:string; change:Change }
  | { kind: "new" | "dashboard" | "light-bar-dashboard" | "undo" | "discard" }
  | { kind: "load"; selected?: [Origin, string] }
  | { kind: "save"; commandRevision?:string; sourceRevision?:string; expected: Origin; pause: boolean; copy: string | null }
  | { kind: "resume" | "pause"; commandRevision?:string; sourceRevision?:string; expected: Origin }
  | { kind: "start" }
  | { kind: "rename"; name: string }
  | { kind: "add"; signal: string; keys: string[] }
  | ({ kind: "create-signal"; destination: Destination } & Omit<Signal, "id">)
  | { kind: "signal"; id: string; policy?:StopPolicy; changes: Partial<Omit<Signal, "id">> }
  | { kind: "simulate"; id: string; value_bp: number | null }
  | {kind:"weather-dashboard";connection_id:string;fields:{field_id:string;unit:string;example:number|null}[]}
  | {kind:"relink-field"|"relink-command-field";id:string;key:FieldKey;unit?:string;policy?:StopPolicy}
  | {kind:"create-field"|"create-command-field";key:FieldKey;settings:FieldSettings;destination:Destination}
  | {kind:"update-field";id:string;settings:FieldSettings;policy?:StopPolicy}
  | {kind:"simulate-field";id:string;value_milli:number|null}
  | { kind: "all-live" }
  | { kind: "delete-signal"; id: string }
  | { kind: "meter"; id: string; change: Change };

export const hex = (rgb: RGB) => "#" + rgb.map(n => n.toString(16).padStart(2, "0")).join("").toUpperCase();
export const ramp = (colors: Stops) => "linear-gradient(90deg," + colors.map(hex).join(",") + ")";

export function sameOrigin(a: Origin, b: Origin) {
  return a.generation === b.generation && a.id === b.id && a.revision === b.revision && a.library_revision === b.library_revision;
}

export function useDraft(active: Origin | null, refresh: () => void) {
  const [draft, setDraft] = useState<Draft>();
  const [keys, setKeys] = useState<Key[]>([]);
  const [error, setError] = useState("");
  const [loading, setLoading] = useState(false);
  const [stackEpoch, resetStack] = useState(0);
  const [formEpoch, resetForms] = useState(0);
  const [selection, setSelection] = useState<Selection>({kind:"layer",id:""});
  const selected = selection.kind==="layer" ? selection.id : "";
  const selectedGroup = selection.kind==="group" ? selection.id : "";
  const select = (id:string) => setSelection({kind:"layer",id});
  const selectGroup = (id:string) => setSelection({kind:"group",id});
  const current = useRef<Draft | undefined>(undefined);
  const chain = useRef<Promise<Draft | undefined>>(Promise.resolve(undefined));
  const [documentRevision, setDocumentRevision] = useState("0");
  const started = useRef(false);
  const queuedInput = useRef<Extract<Edit, {kind:"simulate"|"simulate-field"}> | null>(null);

  function accept(next: Draft, first: boolean) {
    if (first) resetStack(n=>n+1);
    const previous = first ? undefined : current.current;
    current.current = next;
    setDraft(next);
    setSelection(previousSelection => selectionAfter(previous, next, previousSelection));
  }

  // Serialize edits so even consecutive keystrokes use the accepted generation.
  function edit(edit: Edit, group?: string, reviewed?: string) {
    // Once a user starts a draft, a late first connection must never replace it.
    if (edit.kind !== "start") started.current = true;
    // A drag can outpace host round trips. Replace the last unsent position
    // only when no other signal, mode switch or document edit intervened.
    if (edit.kind === "simulate" && edit.value_bp !== null && queuedInput.current?.kind==="simulate" && queuedInput.current.id === edit.id) {
      queuedInput.current.value_bp = edit.value_bp;
      return chain.current;
    }
    if(edit.kind==="simulate-field" && edit.value_milli!==null && queuedInput.current?.kind==="simulate-field" && queuedInput.current.id===edit.id) {
      queuedInput.current.value_milli=edit.value_milli;
      return chain.current;
    }
    queuedInput.current = (edit.kind === "simulate" && edit.value_bp !== null) ||
      (edit.kind==="simulate-field" && edit.value_milli!==null) ? edit : null;
    chain.current = chain.current.then(async () => {
      if (queuedInput.current === edit) queuedInput.current = null;
      const generation = current.current?.generation;
      if (generation === undefined) return;
      try {
        setError("");
        if (reviewed !== undefined && reviewed !== generation)
          throw new Error("The draft has changed. Close this review and try again.");
        let next: Draft;
        switch (edit.kind) {
          case "insert-visualization":
            next = await invoke<Draft>("insert_visualization", {generation, engine:edit.engine, revision:edit.revision,
              id:edit.id, choices:edit.choices, target:edit.target??null});
            break;
          case "start":
            setLoading(true);
            await invoke("start_engine");
            return;
          case "pause": case "resume":
            setLoading(true);
            await invoke(edit.kind + "_lighting", { generation, expected: edit.expected, commandRevision:edit.commandRevision??null, sourceRevision:edit.sourceRevision??null });
            return;
          case "load":
            setLoading(true);
            next = await invoke<Draft>("load_active", { generation, selected: edit.selected ?? null });
            break;
          case "save":
            setLoading(true);
            next = await invoke<Draft>("save_setup", { generation, expected: edit.expected, pause: edit.pause, copy: edit.copy, commandRevision:edit.commandRevision??null, sourceRevision:edit.sourceRevision??null });
            break;
          case "edit-pulse": {
            const view = current.current?.layers.find(l => l.id === edit.id)?.visualization;
            if (view?.kind !== "signal-pulse") throw new Error("Select a signal pulse.");
            const pulse = {...view.pulse, ...edit.update};
            next = await invoke<Draft>("edit_draft", {generation, group:group ?? null,
              edit:{kind:"layer", id:edit.id, change:{kind:"set-pulse",pulse}}});
            break;
          }
          case "edit-threshold": {
            const view = current.current?.layers.find(l => l.id === edit.id)?.visualization;
            if (view?.kind !== "threshold-indicator") throw new Error("Select a threshold indicator.");
            const threshold = edit.update(view.threshold);
            next = await invoke<Draft>("edit_draft", {generation, group:group ?? null,
              edit:{kind:"layer", id:edit.id, change:{kind:"set-threshold",threshold}}});
            break;
          }
          case "edit-stops": {
            // A blur can enqueue a value just before a click on Reverse or Remove.
            // Always work from the last accepted stops, not a stale render.
            const view = current.current?.layers.find(l => l.id === edit.id)?.visualization;
            if (view?.kind !== "color-scale") throw new Error("Select a color scale.");
            const stops = edit.update(view.stops);
            next = await invoke<Draft>("edit_draft", {generation, group:group ?? null,
              edit:{kind:"layer", id:edit.id, change:{kind:"set-stops",stops}}});
            break;
          }
          case "signal": {
            // Resolve fields after any preceding blur edit has been accepted.
            const signal = current.current?.signals.find(s => s.id === edit.id);
            if (!signal) throw new Error("Signal no longer exists.");
            const { name, metric, min_bp, max_bp } = signal;
            next = await invoke<Draft>("edit_draft", { generation, group: null,
              edit: { kind: "signal", id: edit.id, name, metric, min_bp, max_bp, policy:edit.policy, ...edit.changes } });
            break;
          }
          default:
            next = await invoke<Draft>("edit_draft", { generation, edit, group: group ?? null });
        }
        const added = edit.kind === "add-solid" || edit.kind === "add-pulse" || edit.kind === "add-threshold" || edit.kind === "add-scale" || edit.kind === "add" ||
          ((edit.kind === "create-signal" || edit.kind==="create-field" || edit.kind==="create-command-field") &&
            ["meter","color-scale","threshold-indicator","signal-pulse"].includes(edit.destination.kind));
        const newGroup = edit.kind==="battery-status" || edit.kind==="insert-visualization" ? next.layer_groups.at(-1) :
          (edit.kind==="create-group" || edit.kind==="group-battery-status" ||
            (edit.kind==="group" && edit.change.kind==="duplicate")) &&
          next.layer_groups.find(g => !current.current?.layer_groups.some(old => old.id===g.id));
        const created = added && next.layers.find(l=>!current.current?.layers.some(prev=>prev.id===l.id));
        accept(next, ["load","discard","new","dashboard","light-bar-dashboard","weather-dashboard","temperature-wash","battery-status"].includes(edit.kind));
        if (newGroup) selectGroup(newGroup.id);
        if (created) select(created.id);
        if(edit.kind==="weather-dashboard")select(next.layers.find(l=>l.visualization?.signal==="temperature")?.id??"");
        if (edit.kind !== "simulate" && edit.kind!=="simulate-batch" && edit.kind!=="simulate-field" && edit.kind !== "all-live" && edit.kind !== "edit-pulse")
          setDocumentRevision(next.generation);
        // Also clear uncommitted values, such as an invalid range with no Rust edit.
        if (["load", "discard", "undo", "new", "dashboard","light-bar-dashboard","weather-dashboard","temperature-wash","battery-status"].includes(edit.kind)) resetForms(n => n + 1);
        return next;
      } catch (error) {
        setError(String(error));
      } finally {
        setLoading(false);
        if (["save", "resume", "pause", "start", "load"].includes(edit.kind)) refresh();
      }
    });
    return chain.current;
  }

  useEffect(() => {
    invoke<{ draft: Draft; keys: Key[] }>("open_editor").then(start => {
      setKeys(start.keys);
      accept(start.draft, true);
    }).catch(error => setError(String(error)));
  }, []);

  useEffect(() => {
    if (started.current || !active || !draft) return;
    started.current = true;
    // An offline or restored draft must survive engine discovery and reconnects.
    if (draft.generation === "0") void edit({ kind: "load" });
  }, [active, draft]);

  return { draft, documentRevision, keys, selected, select, selectedGroup, selectGroup, edit, loading, error, setError, formEpoch, stackEpoch };
}

type Frame = {
  probe?: boolean;
  generation: string; sequence: string; rgb: RGB[]; light_bar_leds?: RGB[];
  visualizations: Record<string, VisualizationReading>;
  meters: Record<string, { lit: number; normalized: number | null; value_milli:number|null;unit:string|null; active: boolean }>;
};
type Values = { health: Record<string,Health>; steady_pulses:boolean; fields:string[]; cpu: number | null; memory: number | null; level: number | null; charging: number | null };
type Request = { identity:string; preview:string; generation: string; values: Values; brightness: number; source: string; animated: boolean };

function receiveFrame({ generation, brightness, values }: Request) {
  return new Promise<Frame>((resolve, reject) => {
    const channel = new Channel<Frame>(resolve);
    invoke("preview_frame", { generation, brightness, values, channel }).catch(reject);
  });
}

// Pull the next frame only after delivery. Changes during a render replace
// the pending input, never queue up obsolete frames or request engine samples.
export function useFrame(visible: boolean, generation: string | undefined, animated: boolean,
  samples: Samples, brightness: number, identity: string, preview:string, fields:string[], steadyPulses:boolean) {
  const cpu = samples["cpu.usage"]?.value_bp ?? null;
  const memory = samples["memory.usage"]?.value_bp ?? null;
  const level = samples["battery.level"]?.value_bp ?? null;
  const charging = samples["battery.charging"]?.value_bp ?? null;
  const health = Object.fromEntries(Object.entries(samples).map(([metric,s]) =>
    [metric, s?.health === "disconnected" ? "unavailable" : s?.health ?? "unavailable"])) as Record<string,Health>;
  const source = identity + preview + JSON.stringify([fields, steadyPulses, health]) + [cpu, memory, level, charging].map(v => v !== null).join(",");
  const latest = useRef<Request | null>(null);
  const running = useRef(false);
  const nextFrame = useRef(0);
  const sequence = useRef(-1n);
  const timer = useRef<number | undefined>(undefined);
  const [last, setLast] = useState<{ frame: Frame; source: string; identity:string; preview:string }>();
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    if (!visible || !generation) return;
    const request = { identity, preview, generation, animated, values: {health, steady_pulses:steadyPulses, cpu, memory, level, charging, fields}, brightness, source };

    async function render() {
      const input = latest.current;
      if (running.current || !input) return;
      const delay = nextFrame.current - performance.now();
      if (delay > 0) {
        timer.current = window.setTimeout(render, Math.ceil(delay));
        return;
      }
      running.current = true;
      nextFrame.current = performance.now() + 1000 / 30;
      let moving = input.animated;
      try {
        const frame = await receiveFrame(input);
        moving ||= !input.values.steady_pulses && Object.values(frame.visualizations)
          .some(v=>v.kind==="signal-pulse" && v.active);
        if (input === latest.current && frame.generation === input.generation && BigInt(frame.sequence) > sequence.current) {
          sequence.current = BigInt(frame.sequence);
          setLast({ frame, source: input.source, identity:input.identity, preview:input.preview });
          setFailed(false);
        }
      } catch {
        if (input === latest.current) setFailed(true);
      } finally {
        running.current = false;
        if (latest.current && (input !== latest.current || moving)) void render();
      }
    }
    function update() {
      window.clearTimeout(timer.current);
      latest.current = document.hidden ? null : request;
      if (latest.current) void render();
    }
    update();
    document.addEventListener("visibilitychange", update);
    return () => {
      latest.current = null;
      window.clearTimeout(timer.current);
      document.removeEventListener("visibilitychange", update);
    };
  }, [visible, generation, animated, cpu, memory, level, charging, brightness, source, steadyPulses]);

  // Suppress outdated evidence immediately. While a new simulation renders,
  // keep the previous complete keyboard image from this same document only.
  const frame = last?.source===source && last.frame.generation===generation ? last.frame : undefined;
  const keyboardFrame = frame ?? (visible && !failed && last?.identity===identity &&
    (last.preview!==preview || last.source===source) ? last.frame : undefined);
  useEffect(() => {
    if (!frame?.probe) return;
    let id = requestAnimationFrame(() => {
      id = requestAnimationFrame(() => {
        const caps = document.querySelectorAll<HTMLElement>(".cap.lit[data-key]");
        void invoke("smoke_presented", {
          keys: Array.from(caps, cap => cap.dataset.key),
          colors: Array.from(caps, cap => cap.style.getPropertyValue("--rgb").replace(/\s/g, "")),
          charging: frame.meters.indicator?.normalized,
          level: frame.meters["battery-arrows"]?.normalized,
        });
      });
    });
    return () => cancelAnimationFrame(id);
  }, [frame]);
  return { frame:keyboardFrame, evidence:frame, failed };
}
