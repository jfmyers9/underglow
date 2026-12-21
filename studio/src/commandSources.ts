import type {Node, Part} from "./apiSources";
import {pathName} from "./apiSources";

export type Format={kind:"disk"}|{kind:"lines";header:boolean}|{kind:"table";tabs:boolean;header:boolean;keyed:boolean}|{kind:"number";suffix:string}|{kind:"json"};
export type CommandForm={
  name:string; folder?:string|null;program:string; args:string[]; working_dir:string;
  interval_seconds:number;timeout_seconds:number;format:Format;
};
export type CommandField={field_id:string;selector:string;unit:string};
export type CommandSource={
  connection_id:string;name:string;revision:string;execution_revision:string;fields:CommandField[];
  format:Format["kind"];approved:boolean;hardware?:boolean;tested:boolean;running:boolean;reason:string|null;
  interval_seconds:number;timeout_seconds:number;references:string[];
};
export type Commands={revision:string;library_revision:string;sources:CommandSource[];fixture:boolean};
export type Receipt={mount?:string;state:"ready"|"example"|"failed"|"running";reason?:string;nodes:Node[];truncated:boolean;fixture?:boolean};
export const formats={number:"Number",lines:"Count lines",table:"Table",json:"JSON"};
export function output(kind:string):Format{
  if(kind==="number")return {kind,suffix:""};
  if(kind==="lines")return {kind,header:false};
  if(kind==="table")return {kind,tabs:false,header:true,keyed:false};
  if(kind==="json")return {kind};
  return {kind:"disk"};
}
export function preset(disk:boolean):CommandForm{
  return {name:disk?"Disk utilization":"",program:"",working_dir:"/",args:[],interval_seconds:60,timeout_seconds:3,format:output(disk?"disk":"number")};
}
export function fieldName(f:CommandField){
  if(f.selector==="used_percent")return "Space used";
  if(f.selector==="available_gib")return "Available";
  try{return pathName(JSON.parse(f.selector) as Part[])}catch{return "Missing field"}
}
export function problem(f:CommandForm){
  if(!f.name.trim())return "Name this source.";
  if(f.format.kind!=="disk" && (!f.program.startsWith("/")||!f.working_dir.startsWith("/")))return "Use absolute paths for the program and working directory.";
  if(!Number.isInteger(f.interval_seconds)||f.interval_seconds<10||f.interval_seconds>86400)return "Choose an interval from 10 to 86,400 seconds.";
  if(!Number.isInteger(f.timeout_seconds)||f.timeout_seconds<1||f.timeout_seconds>10||f.timeout_seconds>=f.interval_seconds)return "Use a timeout of 1–10 seconds, shorter than the interval.";
  return "";
}
