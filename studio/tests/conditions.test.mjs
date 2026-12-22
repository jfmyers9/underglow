import { activationText, canMatch, comparison, groupChange, conditionInputs, conditionRows, layerReason, visibility } from "../src/conditions.ts";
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
  assert.equal(comparison(level,"gte","22.01").value_milli,22010);
  for(const invalid of ["","abc","22.001","22.000","100.01","-1","1e1"]) {
    assert.equal(comparison(level,"gt",invalid),undefined);
  }
  assert.equal(comparison(level,"is-on",""),undefined);
  assert.equal(comparison(charging,"lt","50"),undefined);
  assert.deepEqual(comparison(charging,"is-off","50"),{signal_id:"charger",op:"is-off"});
  assert.equal(comparison(weather,"lte","−25.125").value_milli,-25125);
  assert.equal(comparison(command,"eq","123.456").value_milli,123456);
  assert.equal(comparison(command,"ne","1.1234"),undefined);
  assert.deepEqual(groupChange([],"all",[]),{kind:"clear-condition"});
  assert.deepEqual(simulationBounds(draft,{...weather,min_milli:0,max_milli:5000}),{min:-1500,max:10000});
});

test("quick add reuses existing readings and avoids collisions across providers",()=>{
  const setup={...draft,signals:draft.signals.slice(0,1),
    api_signals:[{id:"system-battery-charging",name:"Charging",unit:"W"}]};
  const choices=conditionInputs(setup);
  assert.equal(choices.filter(s=>s.metric==="battery.level").length,1);
  const quick=choices.find(s=>s.metric==="battery.charging");
  const row={id:quick.id,op:"is-on",text:""};
  const change=groupChange(choices,"any",[row,row]);
  assert.equal(change.group.match,"any");
  assert.equal(change.group.conditions.length,2);
  assert.deepEqual(change.create,[{id:"system-battery-charging-2",metric:"battery.charging",name:"Charging 2"}]);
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

test("Apply preserves ordered rows, creates distinct missing signals once and enforces the row limit",()=>{
  const choices=conditionInputs({...draft,signals:[]});
  const charge=choices.find(s=>s.metric==="battery.level").id;
  const charging=choices.find(s=>s.metric==="battery.charging").id;
  const rows=[{id:charging,op:"is-off",text:""},{id:charge,op:"gte",text:"15"},{id:charge,op:"lt",text:"30"}];
  const change=groupChange(choices,"all",rows);
  assert.deepEqual(change.group.conditions,[
    {signal_id:charging,op:"is-off"},{signal_id:charge,op:"gte",value_milli:15000},
    {signal_id:charge,op:"lt",value_milli:30000}
  ]);
  assert.deepEqual(change.create.map(s=>s.id),[charge,charging]);
  assert.equal(groupChange(choices,"all",[...rows,{id:"",op:"gt",text:"5"}]),undefined);
  assert.equal(groupChange(choices,"all",Array(8).fill(rows[0])).group.conditions.length,8);
  assert.equal(groupChange(choices,"all",Array(9).fill(rows[0])),undefined);
});

test("overlap and impossible interval hints use discrete native units, repeated IDs and All/Any",()=>{
  const inputs=conditionInputs(draft);
  const all=(...conditions)=>({match:"all",conditions});
  const any=(...conditions)=>({match:"any",conditions});
  const off={signal_id:"charger",op:"is-off"};
  const on={signal_id:"charger",op:"is-on"};
  const test=(op,value_milli,signal_id="charge")=>({op,value_milli,signal_id});
  const low=all(off,test("gte",15000),test("lt",30000));
  assert.ok(canMatch(inputs,low));
  assert.ok(!canMatch(inputs,low,all(on)));
  assert.ok(!canMatch(inputs,low,all(off,test("lt",15000))));
  assert.ok(canMatch(inputs,low,any(on,test("lte",15000))));
  assert.ok(!canMatch(inputs,all(test("gt",15000),test("lt",15010))));
  assert.ok(!canMatch(inputs,all(test("eq",15000),test("ne",15000))));
  assert.ok(!canMatch(inputs,any(test("lt",0),test("gt",100000))));
  assert.ok(canMatch(inputs,all(test("gt",-10,"temp"),test("lt",0,"temp"))));
  assert.ok(canMatch(inputs,all(test("gt",75000),test("lt",60000,"disk"))));
});

test("diagnostics retain repeated row verdicts, signed units, stale readings and simulated zero",()=>{
  const layer=draft.layers[0];
  const doc={...draft,overrides:{charger:0,disk:null}};
  const rows=[
    {index:0,signal_id:"charger",result:"pass",health:"ready",value_milli:0},
    {index:1,signal_id:"temp",result:"fail",health:"ready",value_milli:-1523},
    {index:2,signal_id:"disk",result:"unknown",health:"unavailable",value_milli:null},
    {index:3,signal_id:"temp",result:"pass",health:"ready",value_milli:-1523},
  ];
  const reading={signal_id:"charge",health:"ready",active:false,show_when:{result:"fail",rows}};
  const labels=conditionRows(doc,layer,reading);
  assert.deepEqual(labels.map(row=>[row.actual,row.source,row.verdict]),[
    ["Off","Simulated","pass"],["-1.523 °C","Live","fail"],
    ["Missing","Simulated","unknown"],["-1.523 °C","Live","pass"]
  ]);
  assert.match(layerReason(doc,layer,reading),/Temperature ≥ -1.5 °C.*-1.523 °C/);
  assert.deepEqual(fieldDemand(doc),[key]);
  assert.deepEqual(reviewCommands(doc,{sources:[]})[0].blocked.map(s=>s.id),["disk"]);
  rows[2].health="stale";
  assert.equal(conditionRows(draft,layer,reading)[2].actual,"Stale");
  assert.ok(conditionRows(doc,{...layer,enabled:false},reading).every(row=>row.actual==="Not evaluated"));
});

test("hidden explanations distinguish unknown, renderer health, external activation, idle and active",()=>{
  const layer={...draft.layers[0],show_when:{...draft.layers[0].show_when,match:"any"}};
  const reading={signal_id:"charge",health:"unavailable",active:false,show_when:{result:"unknown",rows:[
    {index:0,signal_id:"charger",result:"unknown",health:"warming",value_milli:null}
  ]}};
  assert.match(layerReason(draft,layer,reading),/Charging · Warming up/);
  reading.show_when.result="fail";
  assert.match(layerReason(draft,layer,reading),/None/);
  reading.show_when.result="pass";
  assert.match(layerReason(draft,layer,reading),/Conditions match.*Battery · Unavailable/);
  const activated={...layer,external_activation:{kind:"while-state",source:"game",state:"ready"}};
  assert.match(layerReason(draft,activated,{...reading,activation_active:false}),/external activation.*game/);
  const ready={...reading,health:"ready",active:true};
  assert.equal(layerReason(draft,layer,ready),undefined);
  assert.match(layerReason(draft,layer,{...ready,kind:"threshold-indicator",active:false,band:null}),/No threshold/);
  assert.match(layerReason(draft,layer,{...ready,kind:"gradient-meter",lit_count:0}),/first key/);
});
