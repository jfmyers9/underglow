import test from "node:test";
import assert from "node:assert/strict";
import { batteryCandidate, batteryOutput, boundaryStates, statusTarget } from "../src/batteryGroup.ts";
import { covers, overlaps } from "../src/scale.ts";
import { selectionAfter } from "../src/groups.ts";

const group={id:"travel",name:"Travel",kind:"battery-status",members:{low:"a",critical:"b",charging:"c"}};
const arrows={kind:"selection",keys:["ArrowLeft","ArrowRight","ArrowUp","ArrowDown"]};
const light={kind:"selection",keys:["LightBar"]};
const layer=(id,name,target=arrows)=>({id,name,target,enabled:true,opaque:true,visualization:{kind:"color-scale"}});
const members=[layer("c","Pulse"),layer("b","Red"),layer("a","Amber")];
const wash=layer("base","Weather",{kind:"whole"});
const cpu=layer("cpu","CPU",{kind:"selection",keys:["F1"]});
const draft={layers:[...members,cpu,wash],layer_groups:[group],battery_candidates:[{ids:["a","b","c"],problem:null}]};
const ready={health:"ready",active:true};
const idle={...ready,active:false};
const readings={a:idle,b:idle,c:idle,cpu:ready,base:ready};

test("each applied boundary and the basis point below it are available",()=>{
  assert.deepEqual(boundaryStates(20000,35000).map(([name])=>name),
    ["20% · Charging","19.99% · Off","20% · Off","34.99% · Off","35% · Off",
      "Missing level","Missing charging","Missing both"]);
  assert.deepEqual(boundaryStates(10,100000).slice(0,5).map(([,bp,on])=>[bp,on]),
    [[1,10000],[0,0],[1,0],[9999,0],[10000,0]]);
  assert.deepEqual(boundaryStates(99990,100000).filter(([,bp,on])=>bp!==null && on===0)
    .map(([,bp])=>bp),[9998,9999,10000]);
});

test("selection and recognition refer to exact roles regardless of names or checklist order",()=>{
  assert.equal(batteryCandidate(draft,["b","c","a"]),draft.battery_candidates[0]);
  assert.equal(batteryCandidate(draft,["a","b","base"]),undefined);
  assert.equal(batteryCandidate(draft,["b","c"]),undefined);
  assert.deepEqual(selectionAfter(undefined,draft,{kind:"layer",id:""}),{kind:"group",id:"travel"});
  assert.equal(statusTarget(members[0]),"Arrow keys");
});

test("diagnostics use the Rust winner and only identify full, active coverage",()=>{
  assert.equal(batteryOutput(draft,group,readings),"Showing Weather.");
  assert.equal(batteryOutput(draft,group,{...readings,c:{...ready,kind:"signal-pulse",period_ms:2400}}),
    "Pulse active · 2.4 s per breath");
  assert.match(batteryOutput(draft,group,{...readings,a:{...idle,health:"stale"}}),/Waiting.*Weather/);
  assert.equal(batteryOutput({...draft,layers:[wash,...members]},group,{...readings,b:ready}),"Red covered by Weather.");
  assert.equal(batteryOutput({...draft,layers:members.map(l=>({...l,enabled:false}))},group,readings),"All battery layers are off.");
  const bar=members.map(l=>({...l,target:light}));
  assert.equal(statusTarget(bar[0]),"Light bar");
  assert.equal(overlaps(light,wash),false);
  assert.equal(overlaps(wash.target,bar[0]),false);
  assert.equal(covers(wash,bar[0]),false);
  assert.equal(batteryOutput({...draft,layers:[...bar,wash]},group,readings),"Battery layers are transparent.");
});

test("battery status distinguishes individual LEDs from whole-bar solid coverage",()=>{
  const selected=members.map(l=>({...l,target:{kind:"selection",keys:["LightBar9","LightBar10"]}}));
  const solid={id:"solid",name:"Blue",solid:[0,0,255],opaque:true,enabled:true,target:light};
  assert.equal(statusTarget(selected[0]),"LEDs 9–10");
  assert.equal(batteryOutput({...draft,layers:[solid,...selected]},group,{...readings,b:ready}),"Red covered by Blue.");
  const other={...solid,target:{kind:"selection",keys:["LightBar1"]}};
  assert.equal(batteryOutput({...draft,layers:[other,...selected]},group,{...readings,b:ready}),"Red active");
});
