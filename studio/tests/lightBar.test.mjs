import test from "node:test";
import assert from "node:assert/strict";
import { barSummary, expandBar, isBar, leds, pickLeds } from "../src/lightBar.ts";
import { coverage, covers, overlaps } from "../src/scale.ts";

test("numbered targets, range direction and mixed target edits", () => {
  assert.equal(leds.length,10);
  assert.deepEqual(expandBar(["LIGHTBAR"]),leds);
  assert.deepEqual(pickLeds(["F1"],9,7,false),["LightBar8","LightBar9","LightBar10"]);
  assert.deepEqual(pickLeds(["F1","lightbar2"],1,3,true),["F1"]);
  assert.deepEqual(pickLeds(["F1","LightBar"],8,0,true),["F1","LightBar10"]);
  assert.deepEqual(pickLeds(["F1","LightBar1"],8,9,true),["F1","LightBar1","LightBar9","LightBar10"]);
  for (const bad of ["LightBar0","LightBar01","LightBar11","LightBar+1"]) assert.equal(isBar(bad),false);
  assert.equal(barSummary(["LightBar10","LightBar9","LightBar8"]),"LEDs 8–10");
  assert.equal(barSummary(["Escape","LightBar1","LightBar10"]),"1 key + LEDs 1, 10");
});

test("whole keyboard and whole bar have separate coverage", () => {
  const target = (...keys)=>({kind:"selection",keys});
  const layer = target=>({enabled:true,opaque:true,visualization:{kind:"color-scale"},target});
  const keyboard = layer({kind:"whole"});
  const bar = layer(target("LightBar"));
  const one = layer(target("lightbar10"));
  const mixed = layer(target("LightBar1","F1"));
  assert.equal(coverage(bar.target),"Light bar");
  assert.equal(coverage(one.target),"LED 10");
  assert.equal(overlaps(keyboard.target,bar),false);
  assert.equal(overlaps(one.target,keyboard),false);
  assert.equal(overlaps(mixed.target,keyboard),true);
  assert.equal(overlaps(mixed.target,one),false);
  assert.equal(covers(keyboard,mixed),false);
  assert.equal(covers(bar,mixed),false);
  assert.equal(covers(bar,one),true);
  assert.equal(covers(one,bar),false);
  assert.equal(covers(layer(target(...leds)),bar),true);
});
