import test from "node:test";
import assert from "node:assert/strict";
import {advanceField,fieldTokens,sameField} from "../src/liveSamples.ts";
import {apiReading,commandReading,fieldDemand,reviewCommands} from "../src/signals.ts";

const key={connection_id:"same",field_id:"same"};
const disk={id:"used",name:"Disk",key};
const weather={id:"weather",name:"Wind",key};
const draft={api_signals:[weather],command_signals:[disk,{...disk,id:"other"}],overrides:{},
  layers:["used","weather","other"].map(signal=>({name:signal,enabled:true,visualization:{kind:"gradient-meter",signal}}))};
const ready={provider:"command",key,health:"ready",value_milli:44000,sequence:"1",revision:"2",age_ms:100,max_age_ms:20000};

test("mixed field demand keeps provider identity and deduplicates shared command meters",()=>{
  const fields=fieldDemand(draft);
  assert.deepEqual(fields,[key,{...key,provider:"command"}]);
  assert.equal(sameField(...fields),false);
  assert.deepEqual(fieldDemand({...draft,overrides:{used:0}}),fields);
  assert.deepEqual(fieldDemand({...draft,overrides:{used:0,other:50000}}),[key]);
  assert.deepEqual(fieldDemand(draft,undefined,true,false),[key]);
  const api={...ready,provider:"api",value_milli:-1200};
  assert.deepEqual(fieldTokens("gen",[api,ready]),["api:gen:same:same:2:1","command:gen:same:same:2:1"]);
  assert.equal(apiReading(weather,[ready,api],"connected",true,false).value,-1200);
  assert.equal(commandReading(disk,[api,ready],"connected",true,false,true).value,44000);
  assert.equal(commandReading(disk,[api],"connected",true,false,true).value,null);
});

test("cached, hardware, simulated engine and revoked readings are distinct",()=>{
  const show=f=>commandReading(disk,[f],"connected",true,false,false);
  assert.match(show(ready).status,/Cached/);
  assert.match(show({...ready,hardware:true}).status,/Live/);
  assert.match(commandReading(disk,[ready],"connected",true,true,true).status,/Example/);
  for(const next of [advanceField(ready,20000,20000),advanceField(ready,1,1,
      {...ready,health:"unavailable",value_milli:null,reason:"stopped"})]){
    assert.equal(show(next).value,null);
    assert.deepEqual(fieldTokens("gen",[next]),[]);
  }
});

test("activation requires approval and exact fields for enabled layers only",()=>{
  const source={connection_id:"same",approved:true,fields:[{field_id:"same"}]};
  const review=s=>reviewCommands(draft,{sources:s?[s]:[]})[0];
  assert.deepEqual(review(source).blocked,[]);
  assert.equal(review({...source,approved:false}).blocked.length,2);
  assert.equal(review({...source,fields:[]}).blocked.length,2);
  assert.equal(review().blocked.length,2);
  const idle=reviewCommands({...draft,layers:draft.layers.map(l=>({...l,enabled:false}))},{sources:[]})[0];
  assert.equal(idle.missing.length,2);
  assert.deepEqual(idle.blocked,[]);
});
