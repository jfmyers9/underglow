import { useEffect, useRef, useState } from "react";
import { hex, ramp, type Layer, type useDraft, type VisualizationReading } from "./draft";
import { barSummary } from "./lightBar";
import { enabledState, type Block } from "./groups";

type Props = Pick<ReturnType<typeof useDraft>,"edit"|"selected"|"select"|"selectedGroup"|"selectGroup"> & {
  stack:Block[]; readings?:Record<string,VisualizationReading>;
};

function Order({index, count, label, move}:{
  index:number; count:number; label:string; move:(up:boolean)=>void;
}) {
  return <div className="order">
    {[true,false].map(up => <button key={String(up)} aria-label={"Move "+label+(up ? " up" : " down")}
      disabled={up ? index === 0 : index === count - 1}
      onClick={() => move(up)}>{up ? "↑" : "↓"}</button>)}
  </div>;
}

export function LayerStack({stack,selected,select,selectedGroup,selectGroup,edit,readings}:Props) {
  const [collapsed, setCollapsed] = useState<string[]>([]);
  const list = useRef<HTMLDivElement>(null);
  const parent = stack.find(block=>block.layers.some(l=>l.id===selected))?.group;
  useEffect(()=>{
    const remaining = collapsed.filter(id=>id!==parent?.id && stack.some(b=>b.group?.id===id));
    if (remaining.length!==collapsed.length) setCollapsed(remaining);
  },[parent,stack,collapsed]);
  useEffect(()=>{
    list.current?.querySelector('[data-selected="true"]')?.scrollIntoView({block:"nearest",inline:"nearest"});
  },[selected,selectedGroup,collapsed]);

  function row(item:Layer, index:number, count:number, locked=false) {
    const bar = item.target?.kind==="selection" && barSummary(item.target.keys);
    return <div key={"layer:"+item.id} className="layer" data-selected={selected === item.id}>
      <button onClick={() => select(item.id)} aria-pressed={item.id === selected}>
        <i style={{ background: item.solid ? hex(item.solid) : item.visualization?.kind === "gradient-meter" ? ramp(item.visualization.colors)
          : item.visualization?.kind === "signal-pulse" ? hex(item.visualization.pulse.color)
          : item.visualization?.kind === "threshold-indicator" ? hex(item.visualization.threshold.bands[0].color)
          : item.visualization?.kind === "color-scale" ? "linear-gradient(90deg," + item.visualization.stops.map(s=>hex(s.color)).join(",") + ")" : "#666478" }}/>
        <span>{item.name}<small>{!item.enabled ? "Disabled" : bar || (item.visualization?.kind==="signal-pulse"
          ? "Pulse · "+(item.target?.kind==="whole"?"Entire keyboard":item.target?.keys.length===1?"1 key":item.target?.keys.length+" keys")
          : item.visualization?.kind==="threshold-indicator"
          ? "Threshold · "+(item.target?.kind==="whole"?"Entire keyboard":item.target?.keys.join(", "))
          : item.visualization?.kind === "color-scale"
          ? item.target?.kind === "whole" ? "Color scale · Entire keyboard" : "Color scale"
          : item.target?.kind === "selection" ? item.target.keys.length + (item.target.keys.length === 1 ? " key" : " keys") : "Read-only")}</small></span>
      </button>
      {(item.visualization || item.solid) && !locked && item.id === selected && count>1 &&
        <Order label="layer" index={index} count={count}
          move={up=>edit({kind:"layer",id:item.id,change:{kind:"move",up}})}/>}
    </div>;
  }

  return <div className="layers" ref={list}>
    {stack.map(({group,layers},index)=>{
      if (!group) return row(layers[0],index,stack.length);
      const open = !collapsed.includes(group.id);
      const active = layers.filter(l=>readings?.[l.id]?.active).length;
      const chosen = selectedGroup===group.id;
      function toggle(id:string, expand:boolean) {
        setCollapsed(ids=>expand ? ids.filter(s=>s!==id) : [...ids,id]);
        if (!expand && parent?.id===id) selectGroup(id);
      }
      return <div className="layer-group" key={"group:"+group.id} onKeyDown={e=>{
        if (e.key!=="ArrowLeft" && e.key!=="ArrowRight") return;
        e.preventDefault();
        toggle(group.id,e.key==="ArrowRight");
        e.currentTarget.querySelector<HTMLButtonElement>(".group-title")?.focus();
      }}>
        <div className="group-header" data-selected={chosen}>
          <button className="fold" aria-label={(open?"Collapse ":"Expand ")+group.name}
            aria-expanded={open} onClick={e=>{
              toggle(group.id,!open);
              e.currentTarget.parentElement?.querySelector<HTMLButtonElement>(".group-title")?.focus();
            }}>{open?"▾":"▸"}</button>
          <button className="group-title" aria-pressed={chosen} onClick={()=>selectGroup(group.id)}>
            <span>{group.name}<small>{layers.length} layers · {enabledState(layers)}
              {readings && " · "+active+" active"}</small></span>
          </button>
          {chosen && stack.length>1 && <Order label="group" index={index} count={stack.length}
            move={up=>edit({kind:"group",id:group.id,change:{kind:"move",up}})}/>}
        </div>
        {open && <div className="group-children">
          {layers.map((l,i)=>row(l,i,layers.length,group.kind==="battery-status"))}
        </div>}
      </div>;
    })}
    {!stack.length && <p>Add a layer to start lighting keys.</p>}
  </div>;
}
