import { test } from "node:test";
import assert from "node:assert/strict";
import { advance } from "../src/liveSamples.ts";

const reading = { sequence: "9007199254740992", health: "ready", age_ms: 2500, value_bp: 0 };

test("a delayed batch expires CPU and RAM on their own deadlines", () => {
  const cpu = advance("cpu.usage", reading, 500, 500);
  const ram = advance("memory.usage", reading, 500, 500);
  assert.equal(cpu.health, "stale");
  assert.equal(cpu.value_bp, null);
  assert.equal(ram.value_bp, 0);
  assert.equal(advance("memory.usage", ram, 3000, 3000).health, "stale");
});

test("repeated and out-of-order sequences cannot reset age or replace values", () => {
  const repeated = advance("memory.usage", reading, 100, 100, { ...reading, age_ms: 12 });
  assert.equal(repeated.age_ms, 2600);
  const older = advance("memory.usage", repeated, 500, 500, { ...reading, sequence: "99", value_bp: 3000 });
  assert.equal(older.value_bp, 0);
  assert.equal(older.age_ms, 3100);
  const newer = { ...reading, sequence: "9007199254740993", age_ms: 0, value_bp: 4000 };
  assert.deepEqual(advance("memory.usage", older, 100, 100, newer), newer);
});

test("sleep and read failures clear values until a fresh observation arrives", () => {
  const stale = advance("cpu.usage", reading, 100, 10100);
  assert.equal(stale.health, "stale");
  assert.equal(advance("cpu.usage", stale, 20, 20, reading).value_bp, null);
  const failure = { ...reading, health: "unavailable", value_bp: null, age_ms: null };
  assert.deepEqual(advance("memory.usage", reading, 0, 0, failure), failure);
});

test("battery readings expire after fifteen seconds and recover on a fresh publication", () => {
  for (const metric of ["battery.level", "battery.charging"]) {
    const last = { ...reading, age_ms: 14950 };
    assert.equal(advance(metric, last, 49, 49).value_bp, 0);
    const stale = advance(metric, last, 50, 50);
    assert.equal(stale.health, "stale");
    assert.equal(stale.value_bp, null);
    const missing = { sequence:"9007199254740993", health:"unavailable", reason:"no_battery", value_bp:null, age_ms:0 };
    assert.deepEqual(advance(metric, stale, 100, 100, missing), missing);
    const active = { ...last, sequence:"9007199254740994", age_ms:10 };
    assert.deepEqual(advance(metric, missing, 100, 100, active), active);
  }
});
