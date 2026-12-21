import test from "node:test";
import assert from "node:assert/strict";
import {advanceField,fieldTokens} from "../src/liveSamples.ts";
import {apiReading,fieldDemand,firstKey,nativeRange,nativeValue,parseMilli} from "../src/signals.ts";

const key={connection_id:"source",field_id:"temperature"};
const temp={key,id:"a",unit:"°C",min_milli:-10000,max_milli:30000};
const ready={key,health:"ready",value_milli:-3501,sequence:"9007199254740993",revision:"4",age_ms:500,max_age_ms:2000};

test("native inputs preserve signed thousandths and reject invalid or empty bounds",()=>{
  assert.equal(parseMilli("-.001"),-1);
  assert.equal(parseMilli("−10.25"),-10250);
  assert.equal(parseMilli("+.5"),500);
  assert.equal(parseMilli("1000000000"),1000000000000);
  for(const invalid of ["-1000000000.001",".","+.","", "1e2","-3.5005","5,000","NaN"])
    assert.equal(parseMilli(invalid),undefined);
  assert.deepEqual(nativeRange(["-1.202","0"]),{min_milli:-1202,max_milli:0});
  assert.equal(nativeRange(["0","0"]),undefined);
  assert.equal(nativeRange(["-1","-2"]),undefined);
  assert.equal(nativeValue(-3501,"m/s"),"-3.501 m/s");
  assert.equal(nativeValue(0,"mm"),"0 mm");
  assert.equal(firstKey(temp,12),-6666);
  assert.equal(firstKey({min_milli:0,max_milli:2000},4),500);
});

test("demand deduplicates shared fields, excluding unused, disabled and simulated consumers",()=>{
  const other={...key,field_id:"humidity"};
  const draft={api_signals:[temp,{key,id:"b"},{key:other,id:"c"}],overrides:{},
    layers:["a","b","c"].map(signal=>({enabled:signal!=="c",visualization:{kind:"gradient-meter",signal}}))};
  assert.deepEqual(fieldDemand(draft),[key]);
  draft.overrides.a=0;
  assert.deepEqual(fieldDemand(draft),[key]);
  draft.overrides.b=-500;
  assert.deepEqual(fieldDemand(draft),[]);
  assert.deepEqual(fieldDemand(draft,"c"),[other]);
  assert.deepEqual(fieldDemand(draft,"a"),[]);
});

test("source revision outranks sequence and equal publications age without replay",()=>{
  const newer={...ready,sequence:"1",revision:"5",value_milli:0,age_ms:0};
  const disabled={...newer,health:"unavailable",reason:"disabled",value_milli:null,age_ms:null};
  assert.deepEqual(advanceField(ready,100,100,newer),newer);
  assert.deepEqual(advanceField(ready,100,100,disabled),disabled);
  assert.deepEqual(advanceField(disabled,100,100,ready),disabled);
  const repeated=advanceField(ready,100,100,{...ready,age_ms:1});
  assert.equal(repeated.age_ms,600);
  const delayed=advanceField(repeated,100,100,{...ready,sequence:"9007199254740992",value_milli:0});
  assert.equal(delayed.value_milli,-3501);
  for(const stale of [advanceField(delayed,1300,1300),advanceField(ready,1,1500)]){
    assert.equal(stale.health,"stale");
    assert.equal(stale.value_milli,null);
    assert.deepEqual(fieldTokens("g",[stale]),[]);
  }
  assert.deepEqual(fieldTokens("g",[newer,disabled]),["api:g:source:temperature:5:1"]);
  assert.equal(apiReading(temp,[newer],"connected",true,false).value,0);
  assert.match(apiReading(temp,[newer],"connected",true,true).status,/Example/);
  assert.equal(apiReading(temp,[disabled],"connected",true,false).value,null);
});
