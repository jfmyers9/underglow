import { useRef, useState, type CSSProperties, type PointerEvent } from "react";
import { presets } from "./signals";
import type { Key, RGB } from "./draft";

const legends: Record<string,string> = {
  Escape: "Esc", PrintScreen: "Prt", Pause: "Pau", Grave: "~", Minus: "−", Equal: "=",
  Backspace: "Back", BracketLeft: "[", BracketRight: "]", Backslash: "∖", CapsLock: "Caps",
  Semicolon: ";", Quote: "'", ShiftLeft: "Shift", ShiftRight: "Shift", Comma: ",", Period: ".", Slash: "/",
  ControlLeft: "Ctrl", MetaLeft: "Meta", AltLeft: "Alt", AltRight: "Alt", ControlRight: "Ctrl",
  Insert: "Ins", Delete: "Del", PageUp: "Pg↑", PageDown: "Pg↓",
  ArrowLeft: "←", ArrowUp: "↑", ArrowDown: "↓", ArrowRight: "→",
};
const widths: Record<string, number> = {
  Backspace: 2, Tab: 1.5, Backslash: 1.5, CapsLock: 1.75, Enter: 2.25, ShiftLeft: 2.25, ShiftRight: 2.75,
  ControlLeft: 1.25, MetaLeft: 1.25, AltLeft: 1.25, Space: 6.25, AltRight: 1.25, ControlRight: 1.25,
};
const normalize = (names: string[]) => new Set(names.map(s => s.toLowerCase()));

type Props = { keys: Key[]; rgb?: RGB[]; target?: string[]; scale: boolean; whole: boolean; setTarget: (keys: string[]) => void };

export function Keyboard({ keys, rgb, target, scale, whole, setTarget }: Props) {
  const stroke = useRef<{ x: number; y: number; remove: boolean; keys: Set<string> } | null>(null);
  const [preview, setPreview] = useState<Set<string> | null>(null);
  const [replace, setReplace] = useState(false);
  const [focus, setFocus] = useState(0);
  const [hover, setHover] = useState("");
  const current = normalize(whole ? keys.map(([name]) => name) : target ?? []);
  const chosen = preview ?? current;

  function submit(selection: Set<string>) {
    setReplace(false);
    setTarget(keys.map(k => k[0]).filter(name => selection.has(name.toLowerCase())));
  }

  function hit(x: number, y: number) {
    return document.elementFromPoint(x, y)?.closest<HTMLElement>("[data-key]")?.dataset.key;
  }

  function extend(event: PointerEvent) {
    const line = stroke.current;
    if (!line) return;
    // A fast drag can cross several keys between two pointer events.
    const dx = event.clientX - line.x;
    const dy = event.clientY - line.y;
    const steps = Math.max(1, Math.ceil(Math.hypot(dx, dy) / 6));
    for (let i = 1; i <= steps; i++) {
      const key = hit(line.x + dx * i / steps, line.y + dy * i / steps);
      if (key) {
        if (line.remove) line.keys.delete(key);
        else line.keys.add(key);
      }
    }
    line.x = event.clientX;
    line.y = event.clientY;
    setPreview(new Set(line.keys));
  }

  function cancel() {
    stroke.current = null;
    setPreview(null);
  }
  const all = keys.map(k => k[0]);
  const order = all.filter(key => chosen.has(key.toLowerCase()));
  function keyLabel(name: string) {
    const i = order.indexOf(name);
    if (scale) return name;
    return i < 0 ? name : name + " · " + (i + 1) + " of " + order.length;
  }
  const [focused, setFocused] = useState("");
  const detail = hover || focused;
  const color = rgb?.[keys.findIndex(([name]) => name === detail)];
  const x = [0,0,0,0,0,0];
  return <>
    <div className="board" role="group" aria-label="Wooting 80HE ANSI keyboard"
      onPointerDown={event => {
        const name = hit(event.clientX, event.clientY);
        if (!target || !name || event.button !== 0 || !event.isPrimary) return;
        event.currentTarget.setPointerCapture(event.pointerId);
        stroke.current = { x:event.clientX, y:event.clientY, remove:!replace && current.has(name),
          keys:replace ? new Set() : new Set(current) };
        extend(event);
      }}
      onPointerMove={event => { if (event.isPrimary) extend(event); }}
      onPointerCancel={cancel}
      onLostPointerCapture={cancel}
      onPointerUp={event => {
        if (!stroke.current || !event.isPrimary) return;
        extend(event);
        submit(stroke.current.keys);
        cancel();
      }}>
      {keys.map(([name,row,col], index) => {
        // Only keycap placement is visual. Pixel indices and canonical names come from Rust together.
        const width = widths[name] ?? 1;
        if (row === 0 && ["F1", "F5", "F9"].includes(name)) x[row] += .62;
        if (col >= 14) x[row] = 15.35 + col - 14;
        const left = x[row];
        x[row] += width;
        const color = rgb?.[index] ?? [0,0,0];
        const lit = color.some(n => n > 0);
        const selected = chosen.has(name.toLowerCase());
        const style = {
          left: (left + .045) / 18.35 * 100 + "%", top: (row + (row ? .28 : 0) + .05) / 6.28 * 100 + "%",
          width: (width - .09) / 18.35 * 100 + "%", height: .89 / 6.28 * 100 + "%",
          "--rgb": color.join(","),
        } as CSSProperties;
        return <button key={name} data-key={name.toLowerCase()} aria-label={name}
          tabIndex={focus === index ? 0 : -1} onFocus={() => {setFocus(index);setFocused(name);}} onBlur={() => setFocused("")}
          onKeyDown={event => {
            const direction = event.key;
            if (!["ArrowLeft","ArrowRight","ArrowUp","ArrowDown"].includes(direction)) return;
            event.preventDefault();
            let next = index + (direction === "ArrowLeft" ? -1 : 1);
            if (direction === "ArrowUp" || direction === "ArrowDown") {
              const to = row + (direction === "ArrowUp" ? -1 : 1);
              next = keys.reduce((best, [,r,c], i) =>
                r === to && (best < 0 || Math.abs(c-col) < Math.abs(keys[best][2]-col)) ? i : best, -1);
            }
            const buttons = event.currentTarget.parentElement?.querySelectorAll("button");
            buttons?.[next]?.focus();
          }}
          aria-description={"RGB " + color.join(", ")} aria-pressed={target ? selected : undefined} disabled={!target && !whole} style={style}
          className={"cap" + (lit ? " lit" : "")} title={keyLabel(name) + " · RGB " + color.join(", ")}
          onPointerEnter={() => setHover(name)} onPointerLeave={() => setHover("")}
          onClick={event => {
            // Pointer gestures commit once on release. Enter, Space and assistive clicks use click.
            if (!target || event.detail !== 0) return;
            if (replace) { submit(new Set([name.toLowerCase()])); return; }
            if (selected) chosen.delete(name.toLowerCase());
            else chosen.add(name.toLowerCase());
            submit(chosen);
          }}>{legends[name] ?? name}</button>;
      })}
    </div>
    {(target || whole) && <div className="target-tools">
      <div className="line"><b>{whole ? "Entire keyboard" : "Target keys"}</b>
        <span>{detail ? keyLabel(detail) + (color ? " · RGB " + color.join(", ") : "") :
          whole ? "Hover or focus a key to inspect its color" : chosen.size + " selected"}</span></div>
      {target && <>
      <div className="shortcuts">
        {Object.entries({ ...presets, "All keys": all }).map(([label, names]) =>
          <button key={label} aria-pressed={chosen.size === names.length && names.every(n => chosen.has(n.toLowerCase()))}
            onClick={() => submit(normalize(names))}>{label}</button>)}
        <button aria-pressed={replace} onClick={() => setReplace(!replace)}>{replace ? "Cancel pick" : "Pick new keys"}</button>
      </div>
      <p>{replace ? "Click or drag to replace this selection." :
        scale ? "Click or drag to toggle keys." : "Click or drag to toggle keys. Fill runs left to right, then down."}</p></>}
    </div>}
  </>;
}
