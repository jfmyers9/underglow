export type LiveMetric = "cpu.usage" | "memory.usage" | "battery.level" | "battery.charging";
export type Reading = {
  sequence: string;
  reason?: "no_battery" | "missing_field" | "incompatible_units" | "read_failed";
  health: "warming" | "ready" | "stale" | "unavailable" | "disconnected";
  age_ms: number | null;
  value_bp: number | null;
};
export type Samples = Partial<Record<LiveMetric, Reading>>;
export type Batch = { generation: string; samples: Samples; fields?:FieldReading[] };

const maxAge: Record<LiveMetric, number> = { "cpu.usage": 3000, "memory.usage": 6000, "battery.level": 15000, "battery.charging": 15000 };

// Ages in the incoming batch already include the host's IPC time. Equal
// sequences still age, and a late reading cannot roll back another provider.
export function advance(metric: LiveMetric, previous: Reading | undefined,
  elapsed: number, wallElapsed: number, incoming?: Reading): Reading | undefined {
  const gap = Math.abs(elapsed - wallElapsed) >= 1000;
  if (incoming && (!previous || BigInt(incoming.sequence) > BigInt(previous.sequence))) {
    return incoming;
  }
  if (!previous || previous.health !== "ready" || previous.age_ms === null) return previous;
  const repeated = incoming?.sequence === previous.sequence ? incoming : undefined;
  if (repeated && repeated.health !== "ready") return repeated;
  const age_ms = Math.max(repeated?.age_ms ?? 0, previous.age_ms + Math.max(elapsed, wallElapsed));
  return gap || age_ms >= maxAge[metric]
    ? { ...previous, health: "stale", age_ms, value_bp: null }
    : { ...previous, age_ms };
}

export type FieldKey = {connection_id:string; field_id:string; provider?:"command"|"api"};
export type FieldReading = {
  weather?:boolean; provider?:FieldKey["provider"]; next_run_ms?:number; hardware?:boolean; key:FieldKey; revision:string; sequence:string; health:Reading["health"];
  age_ms:number|null; max_age_ms:number; value_milli:number|null; reason:string|null;
};
export const sameField = (a:FieldKey,b:FieldKey) =>
  (a.provider??"api")===(b.provider??"api") && a.connection_id===b.connection_id && a.field_id===b.field_id;

export function advanceField(previous:FieldReading|undefined, elapsed:number, wall:number,
  next?:FieldReading):FieldReading|undefined {
  if (!previous) return next;
  if (next) {
    // A missing source has no revision. Never keep a prior value on removal.
    if (next.revision==="0" || BigInt(next.revision)>BigInt(previous.revision)) return next;
    if (next.revision!==previous.revision || BigInt(next.sequence)<BigInt(previous.sequence)) next=undefined;
    else if (next.sequence!==previous.sequence || next.health!=="ready") return next;
  }
  if (previous.health!=="ready" || previous.age_ms===null) return previous;
  const age_ms=Math.max(next?.age_ms??0, previous.age_ms+Math.max(elapsed,wall));
  if (Math.abs(elapsed-wall)>=1000 || age_ms>=previous.max_age_ms)
    return {...previous,health:"stale",value_milli:null,age_ms};
  return {...(next??previous),age_ms};
}

export function fieldTokens(generation:string|null, fields:FieldReading[], includeHealth=false) {
  return fields.filter(f=>f.health==="ready" || (includeHealth && (f.health==="warming" || f.health==="stale")))
    .map(f=>(f.health==="stale" ? "stale:" : "") + [
    f.provider??f.key.provider??"api",generation,f.key.connection_id,f.key.field_id,f.revision,f.sequence
  ].join(":"));
}
