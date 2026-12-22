import test from "node:test";
import assert from "node:assert/strict";
import { conditionSummary, fieldDemand, idleBatteryLayers, layerInputs, layerSignal,
  needsReading, reviewCommands } from "../src/signals.ts";
import { fieldTokens } from "../src/liveSamples.ts";
import { reviewBindings } from "../src/apiSources.ts";
import { needsUnitReview } from "../src/scale.ts";

const key = { connection_id:"same", field_id:"reading" };
const draft = {
  signals:[{id:"charge",name:"Battery",metric:"battery.level"},
    {id:"charger",name:"Charging",metric:"battery.charging"}],
  api_signals:[{id:"temp",name:"Temperature",unit:"°C",key}],
  command_signals:[{id:"disk",name:"Disk",unit:"%",key}],
  layers:[{name:"Arrows",enabled:true,visualization:{kind:"signal-pulse",signal:"charge"},
    show_when:{match:"all",conditions:[
      {signal_id:"charger",op:"is-off"},
      {signal_id:"temp",op:"gte",value_milli:-1500},
      {signal_id:"disk",op:"lt",value_milli:75000},
      {signal_id:"temp",op:"lt",value_milli:10000},
    ]}}],
  overrides:{},
};

test("visibility inputs stay distinct from the renderer and retain raw units",()=>{
  const layer=draft.layers[0];
  assert.equal(layerSignal(layer),"charge");
  assert.deepEqual(layerInputs(layer),["charge","charger","temp","disk"]);
  assert.equal(conditionSummary(draft,layer),
    "Show when Charging is off and Temperature ≥ -1.5 °C and Disk < 75% and Temperature < 10 °C");
  assert.ok(needsUnitReview(layer,"temp"));
  assert.ok(!needsUnitReview(layer,"charge"));
  assert.ok(needsReading(draft,"battery.charging",undefined,false));
  assert.deepEqual(idleBatteryLayers(draft,{"battery.charging":{health:"stale"}}),
    [{name:"Arrows",metric:"battery.charging"}]);
  assert.deepEqual(fieldDemand(draft),[key,{...key,provider:"command"}]);
});

test("simulation affects preview demand only, disabled layers retain links without requesting access",()=>{
  const simulated={...draft,overrides:{disk:0,temp:0,charger:0}};
  assert.deepEqual(fieldDemand(simulated),[]);
  assert.ok(!needsReading(simulated,"battery.charging",undefined,false));
  for(const doc of [draft,simulated]) {
    assert.deepEqual(reviewBindings(doc,{sources:[]})[0].blocked,["Arrows"]);
    assert.deepEqual(reviewCommands(doc,{sources:[]})[0].blocked.map(s=>s.id),["disk"]);
  }
  const disabled={...draft,layers:[{...draft.layers[0],enabled:false}]};
  assert.ok(layerInputs(disabled.layers[0]).includes("charger"));
  assert.deepEqual(fieldDemand(disabled),[]);
  assert.deepEqual(reviewBindings(disabled,{sources:[]})[0].blocked,[]);
  assert.deepEqual(reviewCommands(disabled,{sources:[]})[0].blocked,[]);
});

test("private preview passes through stale and warming state without raw field values",()=>{
  const field={key,revision:"5",sequence:"3",value_milli:null};
  const fields=[{...field,health:"warming"},{...field,provider:"command",health:"stale"}];
  assert.deepEqual(fieldTokens("g",fields,true),
    ["api:g:same:reading:5:3","stale:command:g:same:reading:5:3"]);
  assert.deepEqual(fieldTokens("g",fields),[]);
});
