import { useRef, useState, type CSSProperties, type PointerEvent } from "react";
import { LightBarEditor } from "./LightBarEditor";
import { expandBar, isBar, leds } from "./lightBar";
import { presets } from "./signals";
import type { Key, RGB } from "./draft";

const legends: Record<string,string> = {
  Escape: "Esc", PrintScreen: "Prt Sc", Pause: "Pause", Grave: "~", Minus: "−", Equal: "=",
  Backspace: "Back", BracketLeft: "[", BracketRight: "]", Backslash: "∖", CapsLock: "Caps",
  Semicolon: ";", Quote: "'", ShiftLeft: "Shift", ShiftRight: "Shift", Comma: ",", Period: ".", Slash: "/",
  ControlLeft: "Ctrl", MetaLeft: "Meta", AltLeft: "Alt", AltRight: "Alt", ControlRight: "Ctrl",
  Insert: "Ins", Delete: "Del", PageUp: "Pg Up", PageDown: "Pg Down",
  ArrowLeft: "←", ArrowUp: "↑", ArrowDown: "↓", ArrowRight: "→",
};
const widths: Record<string, number> = {
  Backspace: 2, Tab: 1.5, Backslash: 1.5, CapsLock: 1.75, Enter: 2.25, ShiftLeft: 2.25, ShiftRight: 2.75,
  ControlLeft: 1.25, MetaLeft: 1.25, AltLeft: 1.25, Space: 6.25, AltRight: 1.25, ControlRight: 1.25, Fn: 1.25,
};
const rightClusterLeft = 15.25;
const lightBar: Key = ["LightBar", 3, 17];
const positions: Record<string, number> = {
  Mode: 14,
  PrintScreen: rightClusterLeft, Pause: rightClusterLeft + 1,
  Insert: rightClusterLeft, PageUp: rightClusterLeft + 1,
  Delete: rightClusterLeft, PageDown: rightClusterLeft + 1,
  ControlRight: 11.25, Fn: 12.5,
  ArrowLeft: rightClusterLeft - 1, ArrowUp: rightClusterLeft,
  ArrowDown: rightClusterLeft, ArrowRight: rightClusterLeft + 1,
};
const normalize = (names: string[]) => new Set(names.map(s => s.toLowerCase()));

function capStyle(row: number, left: number, width: number, height = .89): CSSProperties {
  const top = row + (row ? .28 : 0) + .05 + (.89 - height) / 2;
  return {
    left: (left + .045) / 17.25 * 100 + "%", top: top / 6.28 * 100 + "%",
    width: (width - .09) / 17.25 * 100 + "%", height: height / 6.28 * 100 + "%",
  };
}

type Props = { keys: Key[]; rgb?: RGB[]; lightBarLeds?: RGB[]; target?: string[]; scale: boolean; whole: boolean; editWholeBar?:boolean; createBar?:boolean; preserveOrder?:boolean; setTarget: (keys: string[]) => void };

export function Keyboard({ keys, rgb, lightBarLeds, target, scale, whole, editWholeBar, createBar, preserveOrder, setTarget }: Props) {
  const stroke = useRef<{ x: number; y: number; remove: boolean; keys: Set<string> } | null>(null);
  const [preview, setPreview] = useState<Set<string> | null>(null);
  const [expanded, setExpanded] = useState(() => !!target?.some(isBar));
  const [replace, setReplace] = useState(false);
  const [focus, setFocus] = useState(0);
  const [hover, setHover] = useState("");
  const rowEnds = [0, 0, 0, 0, 0, 0];
  const targets = [...keys, lightBar];
  const visibleKeys = targets.flatMap(([name, row], frameIndex) => {
    // Legacy targets can still occur in saved setups and in the engine's RGB frame.
    if (name === "Home" || name === "End") return [];
    if (name === "LightBar") return [{ name, row, left: rightClusterLeft, width: 2, frameIndex }];
    const width = widths[name] ?? 1;
    const gap = row === 0 && ["F1", "F5", "F9"].includes(name) ? .25 : 0;
    const left = positions[name] ?? rowEnds[row] + gap;
    rowEnds[row] = left + width;
    return [{ name, row, left, width, frameIndex }];
  }).sort((a, b) => a.row - b.row || a.left - b.left);
  const all = visibleKeys.filter(key => key.name !== "LightBar").map(key => key.name);
  const canEditBar = !!target || editWholeBar || createBar;
  const current = normalize(whole ? all : expandBar(target ?? []));
  const chosen = preview ?? current;

  function submit(selection: Set<string>) {
    setReplace(false);
    const names = [...keys.map(k => k[0]), ...leds];
    if (selection.has("lightbar")) {
      setExpanded(true);
      setTarget(["LightBar"]);
      return;
    }
    if (preserveOrder) {
      const canonical = new Map(names.map(name => [name.toLowerCase(), name]));
      setTarget([...selection].map(key => canonical.get(key) ?? key));
    } else setTarget(names.filter(name => selection.has(name.toLowerCase())));
  }

  function hit(x: number, y: number) {
    const name = document.elementFromPoint(x, y)?.closest<HTMLElement>("[data-key]")?.dataset.key;
    return name === "lightbar" ? undefined : name;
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
  // Meter fill always follows the physical matrix, regardless of saved key order.
  const orderedLeds: Key[] = leds.map((name, i) => [name, 3, 18 + i]);
  const order = [...keys, ...orderedLeds].sort(([,r,c], [,s,d]) => r-s || c-d)
    .map(([name]) => name).filter(name => chosen.has(name.toLowerCase()));
  function keyLabel(name: string) {
    const label = name === "LightBar" ? "Indicator light bar" : name;
    const i = order.indexOf(name);
    if (scale || i < 0) return label;
    return label + " · " + (i + 1) + " of " + order.length;
  }
  const [focused, setFocused] = useState("");
  const detail = hover || focused;
  const color = detail === "LightBar" ? undefined : rgb?.[keys.findIndex(([name]) => name === detail)];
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
      {visibleKeys.map(({ name, row, left, width, frameIndex }, index) => {
        const isBar = name === "LightBar";
        const color = (isBar ? lightBarLeds?.[0] : rgb?.[frameIndex]) ?? [0,0,0];
        const lit = isBar ? lightBarLeds?.some(rgb=>rgb.some(n=>n>0)) : color.some(n => n > 0);
        const selected = isBar ? leds.some(n=>chosen.has(n.toLowerCase())) : chosen.has(name.toLowerCase());
        const style = {
          ...capStyle(row, left, width, isBar ? .18 : .89),
          "--rgb": color.join(","),
        } as CSSProperties;
        return <button key={name} data-key={name.toLowerCase()} aria-label={isBar ? "Indicator light bar" : name}
          tabIndex={createBar ? (isBar ? 0 : -1) : focus === index ? 0 : -1} onFocus={() => {setFocus(index);setFocused(name);}} onBlur={() => setFocused("")}
          onKeyDown={event => {
            const direction = event.key;
            if (!["ArrowLeft","ArrowRight","ArrowUp","ArrowDown"].includes(direction)) return;
            event.preventDefault();
            let next = index + (direction === "ArrowLeft" ? -1 : 1);
            if (direction === "ArrowUp" || direction === "ArrowDown") {
              const to = row + (direction === "ArrowUp" ? -1 : 1);
              const from = left + width / 2;
              let distance = Infinity;
              next = -1;
              visibleKeys.forEach((key, i) => {
                const gap = Math.abs(key.left + key.width / 2 - from);
                if (key.row === to && gap < distance) {
                  next = i;
                  distance = gap;
                }
              });
            }
            const buttons = event.currentTarget.parentElement?.querySelectorAll<HTMLButtonElement>("button[data-key]");
            buttons?.[next]?.focus();
          }}
          aria-expanded={isBar && canEditBar ? expanded : undefined}
          aria-description={isBar ? "Edit individual LEDs" : "RGB " + color.join(", ")} aria-pressed={target ? selected : undefined}
          disabled={!target && !whole && !(isBar && createBar)} style={style}
          className={(isBar ? "indicator-bar" : "cap") + (lit ? " lit" : "")} title={isBar ? "Edit light bar LEDs" : keyLabel(name) + " · RGB " + color.join(", ")}
          onPointerEnter={() => setHover(name)} onPointerLeave={() => setHover("")}
          onClick={event => {
            // Pointer gestures commit once on release. Enter, Space and assistive clicks use click.
            if (isBar && canEditBar) { setExpanded(!expanded); setReplace(false); return; }
            if (!target || event.detail !== 0) return;
            if (replace) { submit(new Set([name.toLowerCase()])); return; }
            if (selected) chosen.delete(name.toLowerCase());
            else chosen.add(name.toLowerCase());
            submit(chosen);
          }}>{isBar ? leds.map((led,i) => {
            const value = lightBarLeds?.[i] ?? [0,0,0];
            return <i key={led} style={{background: "rgb("+value.join(",")+")"}}/>;
          }) : legends[name] ?? name}</button>;
      })}
    </div>
    {(target || whole || (createBar && expanded)) && <div className="target-tools">
      {!createBar && <div className="line"><b>{whole ? "Entire keyboard" : "Target keys"}</b>
        <span>{detail ? keyLabel(detail) + (color ? " · RGB " + color.join(", ") : "") :
          whole ? "Hover or focus a key to inspect its color" : chosen.size + " selected"}</span></div>}
      {target && <>
      <div className="shortcuts">
        {Object.entries({ ...presets, "Light bar": ["LightBar"], "All keys": all }).map(([label, names]) =>
          <button key={label} aria-pressed={chosen.size === expandBar(names).length && expandBar(names).every(n => chosen.has(n.toLowerCase()))}
            onClick={() => submit(normalize(names))}>{label}</button>)}
        <button aria-pressed={replace} onClick={() => setReplace(!replace)}>{replace ? "Cancel pick" : "Pick new keys"}</button>
      </div>
      {(!expanded || replace) && <p>{replace ? "Click or drag to replace this selection." :
        scale ? "Click or drag to toggle keys." : "Click or drag to toggle keys. Fill runs left to right, then down."}</p>}</>}
      {expanded && canEditBar && <LightBarEditor colors={lightBarLeds} target={target ?? []} creating={createBar} close={()=>setExpanded(false)}
        commit={names=>{setReplace(false);setTarget(names);}}/>}
    </div>}
  </>;
}
