export const leds = Array.from({length: 10}, (_, i) => "LightBar" + (i + 1));
export const isBar = (name: string) => /^lightbar(?:[1-9]|10)?$/i.test(name);

export function expandBar(names: string[]) {
  return names.flatMap(name => name.toLowerCase() === "lightbar" ? leds : [name]);
}

// A plain gesture replaces the target. Shift toggles a run without dropping keys.
export function pickLeds(current: string[], first: number, last: number, extend: boolean) {
  const range = leds.slice(Math.min(first, last), Math.max(first, last) + 1);
  if (!extend) return range;
  const names = new Map(expandBar(current).map(name => [name.toLowerCase(), name]));
  const remove = names.has(leds[first].toLowerCase());
  for (const name of range) {
    if (remove) names.delete(name.toLowerCase());
    else names.set(name.toLowerCase(), name);
  }
  return [...names.values()];
}

export function barSummary(names: string[]) {
  if (!names.some(isBar)) return;
  const expanded = expandBar(names);
  const selected = leds.flatMap((name,i) =>
    expanded.some(key=>key.toLowerCase()===name.toLowerCase()) ? [i+1] : []);
  const keys = names.filter(name=>!isBar(name)).length;
  const prefix = keys ? keys + (keys === 1 ? " key + " : " keys + ") : "";
  if (selected.length === leds.length) return prefix + "Light bar";
  if (selected.length === 1) return prefix + "LED " + selected[0];
  const last = selected[selected.length-1];
  return prefix + "LEDs " + (last-selected[0]+1 === selected.length ?
    selected[0] + "–" + last : selected.join(", "));
}
