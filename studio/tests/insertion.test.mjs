import test from "node:test";
import assert from "node:assert/strict";
import { insertion } from "../src/insertion.ts";

const system={id:"level",input:{kind:"system",metric:"battery.level"}};
const field={id:"gate",input:{kind:"field",provider:"command"}};
const target={kind:"selection",keys:["ArrowLeft"]};
const bar={kind:"selection",keys:["LightBar"]};
const whole={kind:"whole"};
const layer={id:"new",enabled:true,target,visualization:{kind:"signal-pulse",signal:"level"},
  show_when:{conditions:[{signal_id:"gate",op:"lt",value_milli:1000}]}};
const item={slots:[system,field],layers:[layer],candidates:{level:[],gate:["disk"]}};
const draft={signals:[],api_signals:[],command_signals:[{id:"disk"}],
  layers:[{id:"wash",enabled:true,target:whole},{id:"bar",enabled:true,target:bar}]};

test("an external condition needs an explicit choice even for one match or a disabled layer",()=>{
  const result=insertion(draft,item,{});
  assert.equal(result.blocked,true);
  assert.equal(result.missing,false);
  assert.deepEqual(result.inputs[1].members,[layer]);
  assert.equal(result.inputs[0].create,true);
  assert.equal(result.signalCount,2);
  assert.equal(result.layerCount,3);
  assert.equal(insertion(draft,item,{gate:"disk"}).blocked,false);
  assert.equal(insertion(draft,item,{gate:"unknown"}).blocked,true);
  const off=insertion(draft,{...item,layers:[{...layer,enabled:false}]},{});
  assert.equal(off.blocked,true);
  assert.deepEqual(off.shared,[]);
  assert.equal(insertion({...draft,command_signals:[]},item,{}).missing,true);
});

test("only one exact system match can be reused without choosing",()=>{
  const existing={...draft,signals:[{id:"a"},{id:"b"}]};
  const copy={...item,candidates:{...item.candidates,level:["a","b"]}};
  assert.equal(insertion(existing,copy,{gate:"disk"}).blocked,true);
  const picked=insertion(existing,copy,{gate:"disk",level:"b"});
  assert.equal(picked.blocked,false);
  assert.equal(picked.inputs[0].selected.id,"b");
  assert.equal(picked.signalCount,3);
  copy.candidates.level=["a"];
  assert.equal(insertion(existing,copy,{gate:"disk"}).inputs[0].selected.id,"a");
});

test("saved and replacement targets preview overlaps and limits before inserting",()=>{
  const choices={gate:"disk"};
  assert.deepEqual(insertion(draft,item,choices).shared,[draft.layers[0]]);
  assert.deepEqual(insertion(draft,item,choices,bar).shared,[draft.layers[1]]);
  assert.equal(insertion(draft,item,choices,{kind:"selection",keys:[]}).blocked,true);
  const meter={...item,layers:[{...layer,visualization:{kind:"gradient-meter",signal:"level"}}]};
  assert.equal(insertion(draft,meter,choices,whole).blocked,true);
  assert.equal(insertion({...draft,layers:Array(64).fill(layer)},item,choices).blocked,true);
  assert.equal(insertion({...draft,signals:Array(15).fill({id:"other"})},item,choices).blocked,true);
});
