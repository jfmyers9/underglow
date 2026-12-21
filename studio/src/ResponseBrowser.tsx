import {useState} from "react";
import {count, friendly, numeric, partName, pathName, visibleRows, type Node} from "./apiSources";

function reason(node:Node) {
  if (node.kind==="out-of-range") return "Outside numeric range";
  if (node.kind==="number") return "Outside weather preset";
  return node.kind==="string" ? "Text hidden" : node.kind;
}

export function ResponseBrowser({nodes, selected, change, truncated, weather}:{
  nodes:Node[]; selected:number[]; change:(indices:number[])=>void; truncated:boolean; weather:boolean;
}) {
  const [search,setSearch]=useState("");
  const [collapsed,collapse]=useState(()=>new Set(nodes.flatMap((n,i)=>
    (weather && n.path.length===1 && pathName(n.path)==="current_units") || n.path.length>=3 ? [i]:[])));
  const visible=visibleRows(nodes,search,collapsed);
  const eligible=nodes.flatMap((n,i)=>n.selectable?[i]:[]);
  const matches=visible.filter(i=>nodes[i].selectable);
  const available=matches.filter(i=>!selected.includes(i));
  return <div className="api-browser">
    <input aria-label="Search response" placeholder="Search field names…" value={search} onChange={e=>setSearch(e.target.value)}/>
    <div className="line">
      <span>{count(selected.length)} selected · {eligible.length} available</span>
      {available.length>0 && available.length+selected.length<=32 &&
        <button className="link" onClick={()=>change([...selected,...available])}>{search?"Select matches":"Select visible"}</button>}
      {selected.length>0 && <button className="link" onClick={()=>change([])}>Clear</button>}
    </div>
    <div className="api-tree" aria-label="Response fields">
      {!visible.length && <p>No fields match your search.</p>}
      {visible.map(i=>{
        const n=nodes[i], last=n.path.at(-1);
        const title=pathName(n.path);
        const name=last?partName(last):"Response";
        const style={paddingLeft:10+Math.min(6,n.path.length)*15};
        if (["object","array"].includes(n.kind)) {
          const open=!!search.trim() || !collapsed.has(i);
          return <button key={i} className="api-row branch" style={style} title={title}
            aria-expanded={open} disabled={!!search.trim()} onClick={()=>{
              const next=new Set(collapsed);
              if(open) next.add(i); else next.delete(i);
              collapse(next);
            }}><span aria-hidden="true">{open?"▾":"▸"}</span><strong>{name}</strong><small>{n.kind}</small></button>;
        }
        const checked=selected.includes(i);
        const label=weather?friendly(n):undefined;
        return <label key={i} className="api-row" style={style} title={title} data-selected={checked} data-available={n.selectable}>
          <input type="checkbox" checked={checked} aria-label={title}
            disabled={!n.selectable || (!checked && selected.length>=32)}
            onChange={()=>change(checked?selected.filter(row=>row!==i):[...selected,i])}/>
          <span>{label??name}{label && <small>{name}</small>}</span>
          {n.milli!==null && <output>{numeric(n)}</output>}
          {!n.selectable && <small>{reason(n)}</small>}
        </label>;
      })}
    </div>
    {!eligible.length && <p className="invalid">No usable numbers found. Check the endpoint, units and response format.</p>}
    {selected.length>=32 && <p>Limit reached. Each source can save 32 fields.</p>}
    {truncated && <p className="shared">This preview reached its size limit. Narrow the request to see more fields.</p>}
    {nodes.some(n=>n.rounded) && <p>≈ Values are rounded to the nearest thousandth.</p>}
    {nodes.some(n=>n.kind==="array") && <p>Array indexes start at 0. If records reorder, the same position may point to a different item.</p>}
  </div>;
}
