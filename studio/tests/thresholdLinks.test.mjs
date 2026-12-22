import assert from "node:assert/strict";
import test from "node:test";
import { affectedControls, batteryBounds, choices, commonValue, memberEdit, numericValue } from "../src/thresholdLinks.ts";

const off={signal_id:"plug",op:"is-off"};
const atLeast={signal_id:"charge",op:"gte",value_milli:15000};
const below={signal_id:"charge",op:"lt",value_milli:15000};
const warning={...below,value_milli:30000};
const low={id:"low",show_when:{match:"all",conditions:[off,atLeast,warning]}};
const critical={id:"red",show_when:{match:"all",conditions:[off,below]}};
const control={id:"cutoff",name:"Critical",signal_id:"charge",comparisons:[
  {layer_id:"low",op:"gte"},{layer_id:"red",op:"lt"},
]};
const group={kind:"custom",id:"warnings",members:["low","red"],parameters:[control]};
const battery={kind:"battery-status",id:"battery",members:{low:"low",critical:"red",charging:"pulse"}};

test("link choices exclude boolean rows and distinguish repeated operators from other signal IDs",()=>{
  const [a,b,c]=choices(group,[critical,low]);
  assert.equal(a.owner,control);
  assert.equal(b.owner,control);
  assert.equal(c.owner,undefined);
  assert.equal(commonValue([a,b]),15000);
  assert.equal(commonValue([a,c]),undefined);
  const repeated={...low,show_when:{conditions:[atLeast,{...atLeast},{...atLeast,signal_id:"other"}]}};
  const items=choices(group,[repeated]);
  assert.deepEqual(items.map(item=>item.ambiguous),[true,true,false]);
  assert.equal(items[2].owner,undefined);
});

test("only changes affecting a linked operand require unlink review",()=>{
  const reorder={match:"any",conditions:[{...warning,value_milli:35000},atLeast,off]};
  assert.deepEqual(affectedControls(group,low,reorder),[]);
  assert.equal(memberEdit(group,low,{kind:"set-conditions",group:reorder}).kind,"layer");
  for (const conditions of [[off],[off,atLeast,{...atLeast}],[{...atLeast,value_milli:15100}],
    [{...atLeast,signal_id:"second"}]]) {
    const request=memberEdit(group,low,{kind:"set-conditions",group:{match:"all",conditions}});
    assert.equal(request.kind,"resolve-layer");
    assert.deepEqual(request.unlink,["cutoff"]);
    assert.equal(request.convert_battery,false);
  }
  assert.deepEqual(memberEdit(group,critical,{kind:"remove"}).unlink,["cutoff"]);
  assert.equal(memberEdit(battery,low,{kind:"clear-condition"}).convert_battery,true);
  assert.deepEqual(batteryBounds(battery,{layers:[critical,low]}),{critical:15000,warning:30000,signal:"charge"});
});

test("shared input uses exact native units and percentage precision",()=>{
  const percent={metric:"battery.level",id:"charge"};
  assert.equal(numericValue(percent,"19.99"),19990);
  for(const text of ["","15.001","-1","100.01"]) assert.equal(numericValue(percent,text),undefined);
  assert.equal(numericValue({id:"weather",unit:"°C"},"-12.345"),-12345);
  assert.equal(numericValue({id:"disk",unit:"%"}, "22.001"),22001);
  assert.equal(numericValue({id:"plug",metric:"battery.charging"},"1"),undefined);
});
