import test from "node:test";
import assert from "node:assert/strict";
import { simulationBounds, apiReading, fieldDemand, needsReading, reviewCommands, idleBatteryLayers } from "../src/signals.ts";
import { reviewBindings, temperatureField } from "../src/apiSources.ts";

test("scales participate in demand and source review alongside meters", () => {
  const key = {connection_id: "source", field_id: "value"};
  const draft = {
    signals: [{id: "battery", metric: "battery.level"}],
    command_signals: [{id: "disk", key}],
    api_signals: [{id: "weather", key}],
    overrides: {},
    layers: [
      {enabled: false, visualization: {kind:"gradient-meter",signal: "disk"}},
      ...["weather", "disk", "battery"].map(signal => ({enabled: true, name: signal, visualization: {kind:"color-scale",signal}})),
    ],
  };
  assert.equal(needsReading(draft, "battery.level", undefined, false), true);
  assert.equal(idleBatteryLayers(draft, {"battery.level": {health: "stale"}})[0].name, "battery");
  assert.deepEqual(fieldDemand(draft), [key, {...key, provider:"command"}]);
  assert.deepEqual(reviewBindings(draft, {sources: []})[0].blocked, ["weather"]);
  assert.equal(reviewCommands(draft, {sources: []})[0].blocked[0].id, "disk");
  draft.layers.push({enabled: true, visualization: {kind:"gradient-meter",signal: "weather"}});
  assert.equal(fieldDemand(draft).length, 2);
  draft.overrides = {weather: 4800, disk: 0, battery: 5000};
  assert.deepEqual(fieldDemand(draft), []);
  assert.equal(needsReading(draft, "battery.level", undefined, false), false);
});

test("simulation spans all linked stops without changing a shared meter range", () => {
  const signal = {id:"temperature", min_milli:-10000, max_milli:30000};
  const scale = (signal, ...values) => ({visualization:{
    kind:"color-scale", signal, stops:values.map(value_milli => ({value_milli})),
  }});
  const draft = {layers:[scale("temperature", 0, 35000), scale("temperature", -12000, 9000),
    scale("humidity", 0, 100000), {visualization:{kind:"gradient-meter",signal:"temperature"}}]};
  assert.deepEqual(simulationBounds(draft, signal), {min:-12000,max:35000});
  assert.equal(signal.max_milli, 30000);
});

test("a scheduled retry uses the engine delay without inventing a reading", () => {
  const key = {connection_id:"weather",field_id:"temperature"};
  const wait = {key,health:"unavailable",reason:"cooldown",next_run_ms:61001,value_milli:null};
  const show = field => apiReading({key}, [field], "connected", true, false);
  assert.match(show(wait).status, /62 s/);
  assert.equal(show(wait).value, null);
  assert.doesNotMatch(show({...wait,next_run_ms:undefined}).status, /Next attempt/);
  assert.equal(show({...wait,health:"ready",reason:"retrying",value_milli:4800}).value,4800);
});

import { covers, insertion, limits, overlaps, parseHex, position, reverseColors, simulationValue } from "../src/scale.ts";

test("stop controls preserve precision, reject malformed colors and split the widest gap", () => {
  const rows = [-10000,0,1,35000].map((value_milli,i)=>({value_milli,color:[i,10,20]}));
  assert.equal(insertion(rows),2);
  assert.equal(insertion(rows.slice(1,3)),-1);
  assert.equal(insertion(Array.from({length:8},(_,i)=>({value_milli:i*1000}))),-1);
  assert.deepEqual(limits(rows,1),{min:-9999,max:0});
  assert.equal(limits(rows,0).min,-1e12);
  assert.equal(limits(rows,3).max,1e12);
  assert.equal(position(rows,12500),50);
  assert.equal(position(rows,45000),100);
  assert.equal(position(rows,-15000),0);
  assert.deepEqual(reverseColors(rows).map(s=>[s.value_milli,s.color[0]]),[[-10000,3],[0,2],[1,1],[35000,0]]);
  assert.deepEqual(reverseColors(reverseColors(rows)),rows);
  assert.deepEqual(parseHex("#10aBfF"),[16,171,255]);
  assert.deepEqual(parseHex("000000"),[0,0,0]);
  for(const invalid of ["#FFF","#FDFDFD00","red","0x1234","#12345x"]) assert.equal(parseHex(invalid),undefined);
});

test("stop simulation respects the source's native precision and charging states",()=>{
  assert.equal(simulationValue(-1),-1);
  assert.equal(simulationValue(50120,"memory.usage"),5012);
  for(const invalid of [-10,1,100010]) assert.equal(simulationValue(invalid,"cpu.usage"),undefined);
  assert.equal(simulationValue(0,"battery.charging"),0);
  assert.equal(simulationValue(100000,"battery.charging"),10000);
  assert.equal(simulationValue(50000,"battery.charging"),undefined);
});

test("the overlap warning distinguishes a partial overlay from a covering opaque scale",()=>{
  const pick=(...keys)=>({kind:"selection",keys});
  const meter={enabled:true,opaque:true,visualization:{kind:"gradient-meter"},target:pick("F1","F2")};
  const wash={...meter,visualization:{kind:"color-scale"},target:{kind:"whole"}};
  assert.equal(covers(wash,meter),true);
  assert.equal(covers(meter,wash),false);
  assert.equal(covers({...wash,opaque:false},meter),false);
  assert.equal(covers({...wash,enabled:false},meter),false);
  assert.equal(covers({...wash,target:pick("f2","f1")},meter),true);
  assert.equal(covers({...wash,target:pick("f1")},meter),false);
  assert.equal(overlaps(pick("f1"),meter),true);
  assert.equal(overlaps(pick("f3"),meter),false);
  assert.equal(overlaps(pick("f3"),wash),true);
});


test("the temperature palette requires a verified weather path and matching unit",()=>{
  const source={weather:true};
  const field={unit:"°C",path:[{key:"current"},{key:"temperature_2m"}]};
  assert.equal(temperatureField(source,field,"°C"),true);
  assert.equal(temperatureField(source,{...field,unit:"°F"},"°F"),true);
  assert.equal(temperatureField(source,field,"°F"),false);
  assert.equal(temperatureField({weather:false},field,"°C"),false);
  assert.equal(temperatureField(source,{...field,path:[{key:"temperature_2m"}]},"°C"),false);
  assert.equal(temperatureField(source,undefined,"°C"),false);
});

import { weatherChoice, preferredWeather } from "../src/apiSources.ts";

test("temperature starter matches one typed field, supports renamed sources and asks on ambiguity",()=>{
  const source={id:"berlin",name:"Renamed",weather:true,revision:"3",field_ids:["outdoor"]};
  const field={id:"outdoor",unit:"°F",path:[{key:"current"},{key:"temperature_2m"}]};
  const details={revision:"3",form:{weather:true,query:[["longitude","13.41"],["latitude","52.52"]]},fields:[field]};
  const first=weatherChoice(source,details);
  assert.equal(first.location,"52.52, 13.41");
  assert.equal(first.field,field);
  assert.equal(preferredWeather([first]),"berlin");
  const second=weatherChoice({...source,id:"other"},details);
  assert.equal(preferredWeather([first,second]),undefined);
  second.source.used_by_active=true;
  assert.equal(preferredWeather([first,second]),"other");
  first.source.used_by_active=true;
  assert.equal(preferredWeather([first,second]),undefined);
  for (const change of [{revision:"4"},{weather:false},{field_ids:[]}])
    assert.equal(weatherChoice({...source,...change},details),undefined);
  assert.equal(weatherChoice(source,{...details,fields:[{...field,unit:"K"}]}),undefined);
});

test("weather cooldown is distinct from missing data and never requests an offline sample",()=>{
  const key={connection_id:"saved",field_id:"temp"};
  const field={weather:true,key,health:"unavailable",reason:"cooldown",next_run_ms:61001};
  const read=changes=>apiReading({key},[{...field,...changes}],"connected",true,false);
  assert.equal(read({}).status,"Waiting for weather · Next attempt in 1:02");
  assert.equal(read({}).value,null);
  assert.equal(read({next_run_ms:null}).status,"Waiting for weather…");
  assert.match(read({health:"stale"}).status,/expired/);
  assert.match(read({reason:"disabled"}).status,/Updates off/);
  assert.equal(read({health:"ready",value_milli:0,reason:"retrying"}).value,0);
  assert.deepEqual(fieldDemand({api_signals:[{id:"demo",offline:true,key}],layers:[],overrides:{}},"demo"),[]);
});
