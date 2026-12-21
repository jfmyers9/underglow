import { Channel, invoke } from "@tauri-apps/api/core";
import { useEffect, useRef, useState } from "react";

export type RGB = [number, number, number];
export type Stops = [RGB, RGB, RGB];
export type Key = [name: string, row: number, column: number];
export type Signal = {
  metric: "cpu.usage" | "memory.usage" | "battery.level" | "battery.charging";
  id: string; name: string; min_bp: number; max_bp: number;
};
export type Meter = { signal: string; colors: Stops; keys: string[] };
export type Layer = { id: string; name: string; enabled: boolean; brightness: number; meter: Meter | null };
export type Origin = { generation: string; id: string; revision: string; library_revision: string };
export type Draft = {
  schema_version: number;
  generation: string; name: string; dirty: boolean; undo: boolean; selected: boolean; stored: boolean;
  origin: Origin | null; signals: Signal[]; layers: Layer[]; animated: boolean;
};
export type Change =
  | { kind: "name"; name: string }
  | { kind: "target"; keys: string[] }
  | { kind: "colors"; colors: Stops }
  | { kind: "brightness"; brightness: number }
  | { kind: "enable"; enabled: boolean }
  | { kind: "move"; up: boolean }
  | { kind: "bind"; signal: string }
  | { kind: "remove" };
export type Edit =
  | { kind: "new" | "undo" | "discard" }
  | { kind: "load"; selected?: [Origin, string] }
  | { kind: "save"; expected: Origin; pause: boolean; copy: string | null }
  | { kind: "resume" | "pause"; expected: Origin }
  | { kind: "start" }
  | { kind: "rename"; name: string }
  | { kind: "add"; signal: string | null; metric?: "cpu.usage" | "memory.usage" }
  | ({ kind: "signal" } & Omit<Signal, "metric">)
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
  const [formEpoch, resetForms] = useState(0);
  const [selected, select] = useState("");
  const current = useRef<Draft | undefined>(undefined);
  const chain = useRef(Promise.resolve());
  const started = useRef(false);

  function accept(next: Draft, first: boolean) {
    current.current = next;
    setDraft(next);
    select(id => !first && next.layers.some(l => l.id === id && l.meter)
      ? id : next.layers.find(l => l.meter)?.id ?? "");
  }

  // Serialize edits so even consecutive keystrokes use the accepted generation.
  function edit(edit: Edit, group?: string) {
    // Once a user starts a draft, a late first connection must never replace it.
    if (edit.kind !== "start") started.current = true;
    chain.current = chain.current.then(async () => {
      const generation = current.current?.generation;
      if (generation === undefined) return;
      try {
        setError("");
        let next: Draft;
        switch (edit.kind) {
          case "start":
            setLoading(true);
            await invoke("start_engine");
            return;
          case "pause": case "resume":
            setLoading(true);
            await invoke(edit.kind + "_lighting", { generation, expected: edit.expected });
            return;
          case "load":
            setLoading(true);
            next = await invoke<Draft>("load_active", { generation, selected: edit.selected ?? null });
            break;
          case "save":
            setLoading(true);
            next = await invoke<Draft>("save_setup", { generation, expected: edit.expected, pause: edit.pause, copy: edit.copy });
            break;
          default:
            next = await invoke<Draft>("edit_draft", { generation, edit, group: group ?? null });
        }
        accept(next, ["load", "add", "discard", "new"].includes(edit.kind));
        // Also clear uncommitted values, such as an invalid range with no Rust edit.
        if (["load", "discard", "undo", "new"].includes(edit.kind)) resetForms(n => n + 1);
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

  return { draft, keys, selected, select, edit, loading, error, setError, formEpoch };
}

type Frame = {
  generation: string; sequence: string; rgb: RGB[];
  meters: Record<string, { lit: number; normalized: number | null; active: boolean }>;
};
type Request = { generation: string; valueBp: number | null; memoryBp: number | null; brightness: number; source: string; animated: boolean };

function receiveFrame({ generation, brightness, valueBp, memoryBp }: Request) {
  return new Promise<Frame>((resolve, reject) => {
    const channel = new Channel<Frame>(resolve);
    invoke("preview_frame", { generation, brightness, values: { cpu: valueBp, memory: memoryBp }, channel }).catch(reject);
  });
}

// Pull the next frame only after delivery. Changes during a render replace
// the pending input, never queue up obsolete frames or request engine samples.
export function useFrame(visible: boolean, generation: string | undefined, animated: boolean,
  valueBp: number | null, memoryBp: number | null, brightness: number, source: string) {
  const latest = useRef<Request | null>(null);
  const running = useRef(false);
  const sequence = useRef(-1n);
  const timer = useRef<number | undefined>(undefined);
  const [last, setLast] = useState<{ frame: Frame; source: string; cpu: boolean; memory: boolean }>();
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    if (!visible || !generation) return;
    const request = { generation, animated, valueBp, memoryBp, brightness, source };

    async function render() {
      const input = latest.current;
      if (running.current || !input) return;
      running.current = true;
      const started = performance.now();
      try {
        const frame = await receiveFrame(input);
        if (input === latest.current && frame.generation === input.generation && BigInt(frame.sequence) > sequence.current) {
          sequence.current = BigInt(frame.sequence);
          setLast({ frame, source: input.source, cpu: input.valueBp !== null, memory: input.memoryBp !== null });
          setFailed(false);
        }
      } catch {
        if (input === latest.current) setFailed(true);
      } finally {
        running.current = false;
        if (latest.current && input !== latest.current) void render();
        else if (latest.current?.animated) timer.current = window.setTimeout(render, Math.max(0, 1000 / 30 - (performance.now() - started)));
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
  }, [visible, generation, animated, valueBp, memoryBp, brightness, source]);

  const frame = last && last.source === source && last.cpu === (valueBp !== null) && last.memory === (memoryBp !== null)
    && last.frame.generation === generation ? last.frame : undefined;
  return { frame, failed };
}
