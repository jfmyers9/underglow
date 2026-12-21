export type LiveMetric = "cpu.usage" | "memory.usage" | "battery.level" | "battery.charging";
export type Reading = {
  sequence: string;
  reason?: "no_battery" | "missing_field" | "incompatible_units" | "read_failed";
  health: "warming" | "ready" | "stale" | "unavailable" | "disconnected";
  age_ms: number | null;
  value_bp: number | null;
};
export type Samples = Partial<Record<LiveMetric, Reading>>;
export type Batch = { generation: string; samples: Samples };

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
