import {test} from "node:test";
import assert from "node:assert/strict";
import {reviewBindings,destination,numeric,pathName,preset,splitQuery,validation,visibleRows} from "../src/apiSources.ts";

test("review the public host and split pasted queries without losing literal characters",()=>{
  const split=splitQuery("https://example.org/data?city=S%C3%A3o+Paulo&name=a%26b",[["keep","x"]]);
  assert.deepEqual(split.query,[["keep","x"],["city","São Paulo"],["name","a&b"]]);
  assert.equal(destination(split.endpoint),"example.org");
  for (const url of ["https://user@example.org", "http://example.org","https://127.0.0.1","https://example.org#abc","https://example.org:8080"]){
    assert.equal(destination(url),"");
  }
  const form=preset("sensor");
  assert.equal(validation(form),"");
  for(const key of ["api_key","access-token","password","Authorization","session_id","access-key","jwt"])
    assert.match(validation({...form,query:[[key,"secret"]]}),/credentials/);
  assert.match(validation({...form,query:[["a","x"],["a","y"]]}),/unique/);
  assert.match(validation({...form,query:[["a","雪".repeat(300)]]}),/Shorten/);
  assert.match(validation({...form,endpoint:"https://sensor.local"}),/public/);
});

test("weather uses explicit coordinates and enforces bounds",()=>{
  const w=preset("weather");
  assert.equal(validation(w),"");
  assert.equal(w.interval_seconds,900);
  w.query[0][1]="-90.01";
  assert.match(validation(w),/latitude/);
  w.query[0][1]="0";
  w.query[1][1]="";
  assert.match(validation(w),/longitude/);
});

test("filtering a collapsed array retains ancestors, positions and original selection indices",()=>{
  const group={key:"sensors"}, index={index:0};
  const nodes=[[],[group],[group,index],[group,index,{key:"a.b/°"}],[{key:"0"}]].map(path=>({path}));
  assert.deepEqual(visibleRows(nodes,"",new Set([1])),[0,1,4]);
  assert.deepEqual(visibleRows(nodes,"a.b/",new Set([1])),[0,1,2,3]);
  assert.equal(pathName(nodes[3].path),"sensors › [0] › a.b/°");
  assert.equal(pathName(nodes[4].path),"0");
  assert.equal(numeric({milli:-3501,rounded:true,unit:"°C"}),"≈ -3.501 °C");
  assert.equal(numeric({milli:0,unit:"mm"}),"0 mm");
});

test("activation reviews shared sources once and blocks only affected enabled meters",()=>{
  const field=(id,connection_id)=>({id,name:id,key:{field_id:id,connection_id}});
  const layer=(signal,enabled=true)=>({name:signal+" meter",visualization:{kind:"gradient-meter",signal},enabled});
  const draft={api_signals:[field("temp","weather"),field("humidity","weather"),field("wind","lost")],
    layers:[layer("temp"),layer("humidity",false),layer("wind",false)]};
  const source={id:"weather",enabled:true,field_ids:["temp"]};
  const list={sources:[source]};
  const [weather,lost]=reviewBindings(draft,list);
  assert.equal(weather.layers.length,1);
  assert.deepEqual(weather.missing,["humidity"]);
  assert.deepEqual(weather.blocked,[]);
  assert.deepEqual(lost.missing,["wind"]);
  assert.deepEqual(lost.blocked,[]);
  source.enabled=false;
  draft.layers[2].enabled=true;
  assert.deepEqual(reviewBindings(draft,list).map(b=>b.blocked),[["temp meter"],["wind meter"]]);
});
