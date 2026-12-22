import { activationText, conditionChange, conditionInputs, visibility } from "../src/conditions.ts";
import test from "node:test";
import assert from "node:assert/strict";
import { conditionSummary, fieldDemand, idleBatteryLayers, layerInputs, layerSignal,
  needsReading, reviewCommands, simulationBounds } from "../src/signals.ts";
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

test("comparisons keep native units and precision independent of display ranges",()=>{
  const [level,charging,weather,command] = conditionInputs(draft);
  assert.equal(conditionChange(level,"gte","22.01").condition.value_milli,22010);
  for(const invalid of ["","abc","22.001","22.000","100.01","-1","1e1"]) {
    assert.equal(conditionChange(level,"gt",invalid),undefined);
  }
  assert.equal(conditionChange(level,"is-on",""),undefined);
  assert.equal(conditionChange(charging,"lt","50"),undefined);
  assert.deepEqual(conditionChange(charging,"is-off","50").condition,{signal_id:"charger",op:"is-off"});
  assert.equal(conditionChange(weather,"lte","−25.125").condition.value_milli,-25125);
  assert.equal(conditionChange(command,"eq","123.456").condition.value_milli,123456);
  assert.equal(conditionChange(command,"ne","1.1234"),undefined);
  assert.deepEqual(conditionChange(undefined,"lt",""),{kind:"clear-condition"});
  assert.deepEqual(simulationBounds(draft,{...weather,min_milli:0,max_milli:5000}),{min:-1500,max:10000});
});

test("quick add reuses existing readings and avoids collisions across providers",()=>{
  const setup={...draft,signals:draft.signals.slice(0,1),
    api_signals:[{id:"system-battery-charging",name:"Charging",unit:"W"}]};
  const choices=conditionInputs(setup);
  assert.equal(choices.filter(s=>s.metric==="battery.level").length,1);
  const quick=choices.find(s=>s.metric==="battery.charging");
  assert.deepEqual(conditionChange(quick,"is-on",""),{
    kind:"set-condition",condition:{signal_id:"system-battery-charging-2",op:"is-on"},
    create:{metric:"battery.charging",name:"Charging 2"},
  });
  assert.equal(conditionInputs({...setup,signals:Array(14).fill(setup.signals[0])}).length,16);
});

test("Show when uses Rust eligibility and distinguishes activation, missing and idle inputs",()=>{
  const layer=draft.layers[0];
  const ready={health:"ready",active:true,show_when:{result:"pass"}};
  assert.equal(visibility({...layer,enabled:false},ready),"Layer off");
  assert.equal(visibility(layer,{...ready,show_when:{result:"unknown"}}),"Waiting for a reading");
  assert.equal(visibility(layer,{...ready,show_when:{result:"fail"}}),"Condition false");
  const rule={kind:"while-state",source:"app",state:"active"};
  assert.equal(activationText(rule),"app · active");
  assert.equal(visibility({...layer,external_activation:rule},{...ready,active:false,activation_active:false}),
    "Waiting for external activation");
  assert.equal(visibility(layer,{...ready,active:false}),"Renderer idle");
  assert.equal(visibility(layer,ready),"Active");
});
