import test from "node:test";
import assert from "node:assert/strict";
import { fieldDemand, simulationBounds, reviewCommands } from "../src/signals.ts";
import { addBand } from "../src/threshold.ts";
import { simulationValue } from "../src/scale.ts";

test("one disk field feeds a meter and alert, including exact boundary simulations",()=>{
  const disk={id:"disk",key:{connection_id:"drive",field_id:"used"},min_milli:0,max_milli:80000};
  const threshold={bands:[{value_milli:80000},{value_milli:90000}]};
  const draft={command_signals:[disk],overrides:{},layers:[
    {enabled:true,name:"Warning",visualization:{kind:"threshold-indicator",signal:"disk",threshold}},
    {enabled:true,name:"Meter",visualization:{kind:"gradient-meter",signal:"disk"}}
  ]};
  assert.deepEqual(fieldDemand(draft),[{...disk.key,provider:"command"}]);
  assert.deepEqual(reviewCommands(draft,{sources:[]})[0].layers.map(l=>l.name),["Warning","Meter"]);
  assert.deepEqual(simulationBounds(draft,disk),{min:0,max:90000});
  assert.equal(simulationValue(79999),79999);
  assert.equal(simulationValue(80000),80000);
  assert.equal(simulationValue(90000),90000);
  draft.overrides.disk=90000;
  assert.deepEqual(fieldDemand(draft),[]);
});

test("adding bands respects sorted bounds, precision and the eight-band limit",()=>{
  const bands=(...values)=>values.map(value_milli=>({value_milli}));
  assert.equal(addBand(bands(80000,90000))[1].value_milli,85000);
  assert.equal(addBand(bands(0,100000),"battery.charging"),undefined);
  assert.equal(addBand(bands(0,1,2,3,4,5,6,7)),undefined);
  assert.equal(addBand(bands(100000),"cpu.usage")[0].value_milli,99000);
  assert.equal(addBand(bands(-1,1))[1].value_milli,0);
});
