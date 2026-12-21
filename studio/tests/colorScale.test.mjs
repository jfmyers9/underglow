import test from "node:test";
import assert from "node:assert/strict";
import { simulationBounds, apiReading, fieldDemand, needsReading, reviewCommands, idleBatteryLayers } from "../src/signals.ts";
import { reviewBindings } from "../src/apiSources.ts";

test("scales participate in demand and source review alongside meters", () => {
  const key = {connection_id: "source", field_id: "value"};
  const draft = {
    signals: [{id: "battery", metric: "battery.level"}],
    command_signals: [{id: "disk", key}],
    api_signals: [{id: "weather", key}],
    overrides: {},
    layers: [
      {enabled: false, visualization: {kind:"gradient-meter",signal: "disk"}},
      ...["weather", "disk", "battery"].map(signal => ({enabled: true, name: signal, visualization: {kind:"color-scale",signal}})),
    ],
  };
  assert.equal(needsReading(draft, "battery.level", undefined, false), true);
  assert.equal(idleBatteryLayers(draft, {"battery.level": {health: "stale"}})[0].name, "battery");
  assert.deepEqual(fieldDemand(draft), [key, {...key, provider:"command"}]);
  assert.deepEqual(reviewBindings(draft, {sources: []})[0].blocked, ["weather"]);
  assert.equal(reviewCommands(draft, {sources: []})[0].blocked[0].id, "disk");
  draft.layers.push({enabled: true, visualization: {kind:"gradient-meter",signal: "weather"}});
  assert.equal(fieldDemand(draft).length, 2);
  draft.overrides = {weather: 4800, disk: 0, battery: 5000};
  assert.deepEqual(fieldDemand(draft), []);
  assert.equal(needsReading(draft, "battery.level", undefined, false), false);
});

test("simulation spans all linked stops without changing a shared meter range", () => {
  const signal = {id:"temperature", min_milli:-10000, max_milli:30000};
  const scale = (signal, ...values) => ({visualization:{
    kind:"color-scale", signal, stops:values.map(value_milli => ({value_milli})),
  }});
  const draft = {layers:[scale("temperature", 0, 35000), scale("temperature", -12000, 9000),
    scale("humidity", 0, 100000), {visualization:{kind:"gradient-meter",signal:"temperature"}}]};
  assert.deepEqual(simulationBounds(draft, signal), {min:-12000,max:35000});
  assert.equal(signal.max_milli, 30000);
});

test("a scheduled retry uses the engine delay without inventing a reading", () => {
  const key = {connection_id:"weather",field_id:"temperature"};
  const wait = {key,health:"unavailable",reason:"cooldown",next_run_ms:61001,value_milli:null};
  const show = field => apiReading({key}, [field], "connected", true, false);
  assert.match(show(wait).status, /62 s/);
  assert.equal(show(wait).value, null);
  assert.doesNotMatch(show({...wait,next_run_ms:undefined}).status, /Next attempt/);
  assert.equal(show({...wait,health:"ready",reason:"retrying",value_milli:4800}).value,4800);
});
