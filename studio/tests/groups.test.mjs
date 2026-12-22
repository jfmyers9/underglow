import { test } from "node:test";
import assert from "node:assert/strict";
import { adjacent, blocks, enabledState, parentOf, selectionAfter, sharedTarget } from "../src/groups.ts";

const keys = (...keys)=>({kind:"selection", keys});
const layer = (id,target,enabled=true)=>({id,target,enabled});
const layers = [
  layer("charging",keys("ArrowUp","ArrowLeft")),
  layer("critical",keys("ArrowUp","ArrowLeft"),false),
  layer("low",keys("arrowup","arrowleft")),
  layer("battery",keys("F1")),
  layer("meter",keys("F2")),
  layer("wash",{kind:"whole"}),
];
const battery = {id:"battery",kind:"battery-status",members:{low:"low",critical:"critical",charging:"charging"}};
const meters = {id:"meters",kind:"custom",members:["meter","battery"]};
const draft = {layers,layer_groups:[meters,battery]};

test("group headers and their members follow the visible stack, even with colliding IDs",()=>{
  const [top,middle,bottom] = blocks(draft);
  assert.equal(top.group,battery);
  assert.deepEqual(top.layers,layers.slice(0,3));
  assert.deepEqual(middle.layers,layers.slice(3,5));
  assert.equal(parentOf(draft,"battery"),meters);
  assert.equal(bottom.group,undefined);
  assert.equal(enabledState(top.layers),"Mixed");
  assert.equal(enabledState(middle.layers),"On");
  assert.equal(enabledState([layers[1]]),"Off");
  assert.deepEqual(sharedTarget(top.layers),layers[0].target);
  assert.equal(sharedTarget(middle.layers),undefined);
});

test("mixed targets distinguish whole from named selections and preserve key order",()=>{
  const [first] = layers;
  assert.equal(sharedTarget([first,layer("b",keys("ArrowLeft","ArrowUp"))]),undefined);
  assert.equal(sharedTarget([first,layers[5]]),undefined);
  assert.deepEqual(sharedTarget([layers[5],layer("b",{kind:"whole"})]),{kind:"whole"});
  assert.equal(adjacent(layers,["low","charging"]),false);
  assert.equal(adjacent(layers,["low","critical","charging"]),true);
  assert.equal(adjacent(layers,["charging","charging"]),false);
  assert.equal(adjacent(layers,["low"]),false);
});

test("selection survives moves and falls back to a child, neighbor or empty stack",()=>{
  const group = {kind:"group",id:"battery"};
  const collision = {kind:"layer",id:"battery"};
  const flat = {layers,layer_groups:[]};
  assert.deepEqual(selectionAfter(draft,draft,group),group);
  assert.deepEqual(selectionAfter(draft,flat,group),{kind:"layer",id:"charging"});
  assert.deepEqual(selectionAfter(draft,flat,collision),collision);
  assert.deepEqual(selectionAfter(draft,{layers:layers.slice(3),layer_groups:[meters]},group),collision);
  assert.deepEqual(selectionAfter(draft,{layers:[],layer_groups:[]},group),{kind:"layer",id:""});
});
