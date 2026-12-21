import test from "node:test";
import assert from "node:assert/strict";
import { fieldDemand, needsReading, reviewCommands, idleBatteryLayers } from "../src/signals.ts";
import { reviewBindings } from "../src/apiSources.ts";

test("read-only scales participate in demand and source review alongside meters", () => {
  const key = {connection_id: "source", field_id: "value"};
  const draft = {
    signals: [{id: "battery", metric: "battery.level"}],
    command_signals: [{id: "disk", key}],
    api_signals: [{id: "weather", key}],
    overrides: {},
    layers: [
      {enabled: false, meter: {signal: "disk"}},
      ...["weather", "disk", "battery"].map(signal => ({enabled: true, name: signal, scale: {signal}})),
    ],
  };
  assert.equal(needsReading(draft, "battery.level", undefined, false), true);
  assert.equal(idleBatteryLayers(draft, {"battery.level": {health: "stale"}})[0].name, "battery");
  assert.deepEqual(fieldDemand(draft), [key, {...key, provider:"command"}]);
  assert.deepEqual(reviewBindings(draft, {sources: []})[0].blocked, ["weather"]);
  assert.equal(reviewCommands(draft, {sources: []})[0].blocked[0].id, "disk");
  draft.layers.push({enabled: true, meter: {signal: "weather"}});
  assert.equal(fieldDemand(draft).length, 2);
  draft.overrides = {weather: 4800, disk: 0, battery: 5000};
  assert.deepEqual(fieldDemand(draft), []);
  assert.equal(needsReading(draft, "battery.level", undefined, false), false);
});
