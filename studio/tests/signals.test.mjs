import test from "node:test";
import assert from "node:assert/strict";
import { display, needsReading, override, presets, range, reading } from "../src/signals.ts";

const ram = "memory.usage";
const cpu = "cpu.usage";
const draft = {
  signals: [{ id:"a",metric:ram }, { id:"b",metric:ram }, { id:"c",metric:cpu }],
  layers: ["a","b","c"].map(signal => ({enabled:true, meter:{signal}})),
  overrides: { a:0 },
};

test("demand follows each live consumer of a reading and the visible picker", () => {
  assert.equal(override(draft, "a"), 0);
  assert.equal(override(draft, "constructor"), undefined);
  assert.ok(needsReading(draft, ram, "a", false));
  const both = {...draft, overrides:{a:0,b:10000}};
  assert.ok(!needsReading(both, ram, "b", false));
  assert.ok(needsReading(both, cpu, "b", false));
  assert.ok(needsReading(both, ram, "b", true));
  const unused = {...draft, layers:[]};
  assert.ok(!needsReading(unused, ram, "c", false));
  assert.ok(needsReading(unused, ram, "b", false));
});

test("range is exact to two decimals and never coerces invalid input to zero", () => {
  assert.deepEqual(range(["80.01","100"]), {min_bp:8001,max_bp:10000});
  for (const fields of [["","100"],["-1","20"],["0","12.345"],["5","5"],["0","101"]])
    assert.equal(range(fields), undefined);
});

test("source health distinguishes a zero, unavailable reading and unsupported engine", () => {
  const read = (health, value_bp) => reading(ram, "connected", [ram], {[ram]:{health, value_bp,age_ms:500}});
  assert.equal(display(ram, read("ready",0).value), "0.00%");
  assert.match(read("ready",0).status, /0.5 s/);
  assert.match(read("unavailable",null).status, /Unavailable/);
  assert.match(read("disconnected",null).status, /Connection lost/);
  assert.match(reading(ram, "connected", [cpu], {}).status, /Update/);
  assert.match(reading(cpu, "offline", [], {}).status, /offline/);
  assert.equal(display("battery.charging", null), "—");
  assert.equal(display("battery.charging", 0), "Off");
  assert.equal(display("battery.charging", 10000), "On");
  assert.deepEqual(presets["Number row"], [..."1234567890"]);
});
