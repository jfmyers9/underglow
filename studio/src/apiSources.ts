// Public configuration only. The engine owns authorization and numeric parsing.
export type Pair = [string, string];
export type Form = {
  name: string; endpoint: string; query: Pair[]; interval_seconds: number; weather: boolean;
};
export type Part = {key: string} | {index: number};
export type Field = { path: Part[]; unit: string | null };
export type Node = Field & {
  kind: string; milli: number | null; rounded: boolean; selectable: boolean;
};
export type Source = {
  id: string; name: string; host: string; revision: string; interval_seconds: number;
  used_by_active?:boolean; enabled: boolean; field_count: number; field_ids:string[]; weather: boolean; references: string[];
};
export type List = {
  store_revision: string; library_revision: string; sources: Source[]; saved: string | null;
};
export type Details = {form: Form; fields: (Field & {id:string})[]; revision: string};
export type Page = {kind: "pending"} | {
  kind: "page"; nodes: Node[]; more: boolean; truncated: boolean; elapsed_ms: number;
};

export function preset(mode: "weather" | "custom" | "sensor"): Form {
  if (mode === "weather") return {
    name:"Berlin weather", endpoint:"https://api.open-meteo.com/v1/forecast",
    interval_seconds:900, weather:true, query:[
      ["latitude","52.52"], ["longitude","13.41"],
      ["current","temperature_2m,relative_humidity_2m,precipitation"], ["timezone","UTC"],
      ["temperature_unit","celsius"], ["precipitation_unit","mm"],
    ],
  };
  const sample = mode === "sensor";
  return {name:sample ? "Wind sensor" : "", endpoint:sample ? "https://example.org/readings" : "",
    interval_seconds:sample ? 60 : 900, weather:false, query:[]};
}

export function destination(endpoint: string) {
  try {
    const url = new URL(endpoint);
    if (!endpoint.startsWith("https://") || /[?#@\\\s]/.test(endpoint) || url.port ||
        !url.hostname.includes(".") || /^[\d.]+$/.test(url.hostname) ||
        /\.(localhost|local|internal|lan|home|arpa|onion|invalid|test|example|corp)$/i.test(url.hostname) ||
        url.hostname.split(".").some(label=>!label || label.length>63 || /^-|-$|[^a-z0-9-]/.test(label))) return "";
    return url.hostname;
  } catch {return "";}
}

// A pasted query becomes editable rows. Never lose existing rows silently.
export function splitQuery(text: string, previous: Pair[]): Pick<Form,"endpoint"|"query"> {
  if (text.length<=2048 && text.includes("?") && !text.includes("#")) {
    const [endpoint, ...query] = text.split("?");
    const rows: Pair[] = [];
    new URLSearchParams(query.join("?")).forEach((value,key) => rows.push([key,value]));
    return {endpoint, query:[...previous.filter(([k,v]) => k || v), ...rows]};
  }
  return {endpoint:text, query:previous};
}

export function validation(form: Form): string {
  if (!form.name.trim() || new TextEncoder().encode(form.name.trim()).length > 128) return "Enter a short source name.";
  if (form.endpoint.length>2048) return "Shorten the URL to 2,048 characters or fewer.";
  if (!destination(form.endpoint)) return "Enter a public HTTPS URL without a port, fragment or credentials.";
  if (form.weather) {
    for (const [key,max] of [["latitude",90],["longitude",180]] as const) {
      const raw = form.query.find(pair => pair[0] === key)?.[1]?.trim();
      if (!raw || !/^[+-]?(?:\d+(?:\.\d*)?|\.\d+)$/.test(raw) || Math.abs(Number(raw)) > max)
        return "Enter a " + key + " between −" + max + " and " + max + ".";
    }
  }
  if (!Number.isInteger(form.interval_seconds) || form.interval_seconds<60 || form.interval_seconds>86400)
    return "Choose an interval between 1 minute and 24 hours.";
  if (form.query.length>64) return "Use up to 64 query parameters.";
  if (form.query.some(([k])=> !k.trim()) || new Set(form.query.map(([k])=>k)).size!==form.query.length)
    return "Each query parameter needs a unique name.";
  if (form.query.some(([k,v])=>/token|secret|password|passwd|apikey|authorization|credential|signature|cookie|privatekey|sessionid|accesskey|authkey|^(key|auth|sig|pwd|bearer|jwt|session)$/i.test(k.replace(/[^a-z0-9]/gi,"")) || /^bearer /i.test(v)))
    return "Remove credentials. Only public APIs are supported.";
  if (form.query.some(([k,v])=>k.includes("%") || /[\u0000-\u001f\u007f]/.test(k+v)))
    return "Remove control characters and percent signs in parameter names.";
  const url=new URL(form.endpoint);
  for (const [key,value] of form.query) url.searchParams.append(key,value);
  if (url.href.length>2048) return "Shorten the URL and query to 2,048 characters or fewer.";
  return "";
}

export const cadence = (seconds:number) => seconds%3600===0 ? seconds/3600+" hr" :
  seconds%60===0 ? seconds/60+" min" : seconds+" sec";
export const count = (n:number) => n+" field"+(n===1?"":"s");
export const partName = (p: Part) => "index" in p ? "["+p.index+"]" : p.key === "" ? '""' : p.key;
export const pathName = (path: Part[]) => path.map(partName).join(" › ") || "Response";
export const numeric = (node:Node) => node.milli === null ? "" :
  (node.rounded ? "≈ " : "") + node.milli/1000 + (node.unit ? " "+node.unit : "");
const names: Record<string,string> = {
  temperature_2m:"Temperature", relative_humidity_2m:"Humidity", precipitation:"Precipitation",
};
export function temperatureField(source:Pick<Source,"weather">|undefined, field:Field|undefined, unit:string) {
  return !!source?.weather && (unit==="°C" || unit==="°F") && field?.unit===unit &&
    field.path.length===2 && field.path.every((p,i)=>"key" in p && p.key===["current","temperature_2m"][i]);
}

export type WeatherChoice = {source:Source; field:Details["fields"][number]; location:string};

export function weatherChoice(source:Source, details:Details):WeatherChoice|undefined {
  if (source.revision!==details.revision || !details.form.weather) return;
  const field=details.fields.find(f=>temperatureField(source,f,f.unit??""));
  if (!field || !source.field_ids.includes(field.id)) return;
  const query=new Map(details.form.query);
  const coords=[query.get("latitude"),query.get("longitude")];
  const location=coords.every(Boolean)?coords.join(", "):source.host;
  return {source,field,location};
}

export function preferredWeather(choices:WeatherChoice[]) {
  const active=choices.filter(c=>c.source.used_by_active);
  return (active.length===1 ? active[0] : choices.length===1 ? choices[0] : undefined)?.source.id;
}

export function friendly(n: Field) {
  const last=n.path.at(-1);
  return last && "key" in last && Object.hasOwn(names,last.key) ? names[last.key] : undefined;
}

// Match literal segments, including object keys that look like array indexes.
// Retain original row indices so filtering never changes the save selection.
export function visibleRows(nodes:Node[], search:string, collapsed:Set<number>) {
  const term=search.trim().toLowerCase();
  const parents:number[]=[];
  const visible=new Set<number>();
  nodes.forEach((n,i)=>{
    const depth=n.path.length;
    parents.length=depth;
    if (term) {
      if ((pathName(n.path)+" "+(friendly(n)??"")).toLowerCase().includes(term)) {
        for(const parent of parents) visible.add(parent);
        visible.add(i);
      }
    } else if(!parents.some(p=>collapsed.has(p))) visible.add(i);
    parents[depth]=i;
  });
  return [...visible].sort((a,b)=>a-b);
}

import type { Draft } from "./draft";
import { layerInputs } from "./signals.ts";

// Include inactive and unlinked signals in the save review. Only enabled
// layers need live permissions to resume.
export function reviewBindings(draft: Draft, list: List) {
  const ids=[...new Set(draft.api_signals.map(s=>s.key.connection_id))];
  return ids.map(id=>{
    const source=list.sources.find(s=>s.id===id);
    const signals=draft.api_signals.filter(s=>s.key.connection_id===id);
    const layers=draft.layers.filter(l=>l.enabled && signals.some(s=>layerInputs(l).includes(s.id)));
    const missing=signals.filter(s=>!source?.field_ids?.includes(s.key.field_id)).map(s=>s.name);
    const blocked=layers.filter(l=>!source?.enabled || signals.some(s=>
      layerInputs(l).includes(s.id) && !source.field_ids?.includes(s.key.field_id))).map(l=>l.name);
    return {id,source,signals,layers,missing,blocked};
  });
}
