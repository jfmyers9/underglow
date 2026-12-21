import test from "node:test";
import assert from "node:assert/strict";
import { display, idleBatteryLayers, needsReading, override, presets, range, reading } from "../src/signals.ts";

const ram = "memory.usage";
const cpu = "cpu.usage";
const draft = {
  signals: [{ id:"a",metric:ram }, { id:"b",metric:ram }, { id:"c",metric:cpu }],
  layers: ["a","b","c"].map(signal => ({enabled:true, visualization:{kind:"gradient-meter",signal}})),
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

test("unavailable battery fields affect only linked, enabled, live meters", () => {
  const level = "battery.level", charging = "battery.charging";
  const battery = {
    ...draft, overrides:{},
    signals:[{id:"a",metric:level},{id:"b",metric:charging},{id:"c",metric:cpu}],
    layers:draft.layers.map((l,i) => ({...l, name:["Arrows","Space","CPU"][i]})),
  };
  const unavailable = {health:"unavailable", reason:"no_battery", value_bp:null};
  const samples = {[level]:{health:"ready",value_bp:0,age_ms:0},[charging]:unavailable};
  const show = metric => reading(metric, "connected", [level, charging], samples);
  assert.equal(show(level).value, 0);
  assert.match(show(charging).status,/No system battery/);
  assert.deepEqual(idleBatteryLayers(battery,samples), [{name:"Space",metric:charging}]);
  assert.deepEqual(idleBatteryLayers({...battery,overrides:{b:0}},samples), []);
  samples[charging]={...unavailable, reason:"missing_field"};
  assert.match(show(charging).status,/Charging state unknown/);
  battery.layers[1].enabled=false;
  assert.deepEqual(idleBatteryLayers(battery,samples), []);
  samples[level]={...unavailable, reason:"incompatible_units"};
  assert.match(show(level).status,/combine/);
  assert.match(reading(level,"connected",[cpu],samples).status,/Update/);
});

test("a live battery monitor shows charging and capacity from the same batch", () => {
  const level = "battery.level", charging = "battery.charging";
  const doc = { signals:[{id:"level", metric:level}], layers:[], overrides:{} };
  assert.equal(needsReading(doc,charging,"level",false), true);
  assert.equal(needsReading(doc,charging,undefined,false), false);
  assert.equal(needsReading({...doc,overrides:{level:5000}},charging,"level",false), false);
  const samples = {
    [level]:{health:"ready",value_bp:10000,age_ms:50},
    [charging]:{health:"ready",value_bp:0,age_ms:50},
  };
  assert.deepEqual(reading(level, "connected", [level,charging], samples).battery,{level:10000,charging:0});
});
