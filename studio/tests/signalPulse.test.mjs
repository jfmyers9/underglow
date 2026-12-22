import test from "node:test";
import assert from "node:assert/strict";
import { fieldDemand, needsReading, presets, simulationBounds } from "../src/signals.ts";
import { covers, usesAbsoluteValues } from "../src/scale.ts";

test("battery pulse shares one reading, respects simulation and covers just the arrows",()=>{
  const signal={id:"charge",metric:"battery.level",min_bp:0,max_bp:10000};
  const pulse={enabled:true,opaque:true,target:{kind:"selection",keys:presets.Arrows},
    visualization:{kind:"signal-pulse",signal:signal.id}};
  const draft={signals:[signal],layers:[pulse],overrides:{}};
  assert.equal(needsReading(draft,signal.metric,undefined,false),true);
  assert.equal(usesAbsoluteValues(pulse.visualization),false);
  assert.equal(covers(pulse,{enabled:true,target:{kind:"selection",keys:["ArrowLeft"]}}),true);
  assert.equal(covers(pulse,{enabled:true,target:{kind:"selection",keys:["Escape"]}}),false);
  draft.overrides.charge=0;
  assert.equal(needsReading(draft,signal.metric,undefined,false),false);
});

test("pulse periods are independent of units and do not expand field simulation bounds",()=>{
  const field={id:"temp",key:{connection_id:"weather",field_id:"current"},min_milli:-5000,max_milli:40000};
  const draft={api_signals:[field],overrides:{},layers:["signal-pulse","gradient-meter"].map(kind=>
    ({enabled:true,visualization:{kind,signal:"temp"}}))};
  assert.deepEqual(simulationBounds(draft,field),{min:-5000,max:40000});
  assert.equal(fieldDemand(draft).length,1);
});
