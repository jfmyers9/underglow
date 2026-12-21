import type { ColorStop } from "./draft";
import type { Metric } from "./signals";

// Prefer a midpoint. A single band or adjacent bounds can grow at either end.
export function addBand(bands:ColorStop[], metric?:Metric):ColorStop[]|undefined {
  if (bands.length>=8) return;
  const step=metric==="battery.charging"?100000:metric?10:1;
  const min=metric?0:-1_000_000_000_000;
  const max=metric?100000:1_000_000_000_000;
  let width=0, value:number|undefined;
  for (let i=1;i<bands.length;i++) {
    const a=bands[i-1].value_milli, b=bands[i].value_milli;
    const mid=Math.round((a+b)/(2*step))*step;
    if (b-a>width && mid>a && mid<b && mid>=min && mid<=max) {
      width=b-a;
      value=mid;
    }
  }
  if (value===undefined) {
    const first=bands[0].value_milli, last=bands[bands.length-1].value_milli;
    const gap=Math.max(1000,step);
    const above=Math.min(max,Math.ceil((last+gap)/step)*step);
    const below=Math.max(min,Math.floor((first-gap)/step)*step);
    if (above>last && above>=min) value=above;
    else if (below<first && below<=max) value=below;
    else return;
  }
  const band:ColorStop={value_milli:value,color:[255,110,40]};
  return [...bands,band].sort((a,b)=>a.value_milli-b.value_milli);
}
