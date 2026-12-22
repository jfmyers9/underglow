import { useRef, useState, type PointerEvent } from "react";
import type { RGB } from "./draft";
import { barSummary, expandBar, leds, pickLeds } from "./lightBar";

type Props = {
  colors?: RGB[];
  target: string[];
  creating?: boolean;
  commit: (names: string[]) => void;
  close: () => void;
};

export function LightBarEditor({ colors, target, creating, commit, close }: Props) {
  const drag = useRef<{ first: number; extend: boolean; pointer: number } | null>(null);
  const [pending, setPending] = useState<string[]>();
  const [inspect, setInspect] = useState<number>();
  const selection = pending ?? target;
  const summary = barSummary(selection);
  const chosen = new Set(expandBar(selection).map(name => name.toLowerCase()));
  const rgb = (i: number) => colors?.[i] ?? [0, 0, 0];

  function update(event: PointerEvent<HTMLDivElement>) {
    if (!drag.current || drag.current.pointer !== event.pointerId) return;
    const { first, extend } = drag.current;
    const rect = event.currentTarget.getBoundingClientRect();
    const gap = parseFloat(getComputedStyle(event.currentTarget).columnGap) || 0;
    const index = Math.floor((event.clientX - rect.left + gap / 2) * leds.length / (rect.width + gap));
    const last = Math.max(0, Math.min(leds.length - 1, index));
    const next = pickLeds(target, first, last, extend);
    setPending(next);
    setInspect(last);
    return next;
  }
  function cancel() {
    drag.current = null;
    setPending(undefined);
    setInspect(undefined);
  }

  return <div className="bar-editor">
    <div className="line">
      <b>Light bar</b>
      <span aria-live="polite">{summary === "Light bar" ? "All 10 selected" : summary ?? "No LEDs selected"}</span>
      <button className="link" onClick={close}>Collapse</button>
    </div>
    <div className="bar-pads" role="group" aria-label="Light bar LEDs"
      onPointerDown={event => {
        const button = (event.target as HTMLElement).closest<HTMLButtonElement>("[data-led]");
        if (!button || event.button !== 0 || !event.isPrimary) return;
        event.currentTarget.setPointerCapture(event.pointerId);
        drag.current = { first: Number(button.dataset.led), extend: event.shiftKey || event.metaKey || event.ctrlKey, pointer: event.pointerId };
        update(event);
      }}
      onPointerMove={event => {update(event);}}
      onPointerCancel={cancel} onLostPointerCapture={cancel}
      onPointerUp={event => {
        const next = update(event);
        if (next) { cancel(); commit(next); }
      }}>
      {leds.map((name, i) => <button key={name} data-led={i}
        aria-label={"Light bar LED " + (i+1)} aria-pressed={chosen.has(name.toLowerCase())}
        aria-description={"RGB " + rgb(i).join(", ")}
        onFocus={()=>setInspect(i)} onBlur={()=>setInspect(undefined)}
        onPointerEnter={()=>setInspect(i)} onPointerLeave={()=>setInspect(undefined)}
        onClick={event => {
          if (!event.detail) commit(pickLeds(target, i, i, event.shiftKey || event.metaKey || event.ctrlKey));
        }}>
        <i style={{background: "rgb(" + rgb(i).join(",") + ")"}}/>{i+1}
      </button>)}
    </div>
    <div className="line">
      <button className="link" onClick={()=>commit(["LightBar"])}>Select all 10</button>
      {inspect !== undefined && <output>LED {inspect+1} · RGB {rgb(inspect).join(", ")}</output>}
    </div>
    <p>{creating ? "Click or drag to create a solid color layer." :
      "Click or drag to replace the target. Shift-click or Shift-drag to add or remove LEDs."}</p>
  </div>;
}
