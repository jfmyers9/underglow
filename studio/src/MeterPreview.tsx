import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";

type MeterFrame = {
  value_bp: number;
  brightness: number;
  lit_count: number;
  rgb: [number, number, number][];
};

function FunctionRow({ frame }: { frame: MeterFrame }) {
  return <svg className="function-row" viewBox="0 0 804 102" role="img"
    aria-label={`${frame.lit_count} of 12 function keys filled at brightness ${frame.brightness} of 255`}>
    <defs>
      <linearGradient id="cap" x2="0" y2="1">
        <stop stopColor="#2c2d37"/><stop offset="1" stopColor="#21212b"/>
      </linearGradient>
      <filter id="bloom" x="-50%" y="-50%" width="200%" height="200%">
        <feGaussianBlur stdDeviation="7"/>
      </filter>
    </defs>
    {frame.rgb.map((rgb, i) => {
      const color = `rgb(${rgb.join(",")})`;
      const lit = rgb.some(channel => channel !== 0);
      return <g key={i} transform={`translate(${13 + i * 63 + Math.floor(i / 4) * 15},18)`}>
        <title>{`F${i+1} · ${color}`}</title>
        <rect width="55" height="65" rx="9" y="3" fill="#09090e"/>
        {lit && <rect width="55" height="58" rx="9" y="6" filter="url(#bloom)" fill={color} opacity=".56"/>}
        <rect width="55" height="62" rx="9" fill="#18181f" stroke={lit ? color : "#393944"}/>
        <rect x="3" y="2" width="49" height="52" rx="7" fill="url(#cap)"/>
        <rect x="3" y="2" width="49" height="52" rx="7" fill={color} opacity={lit ? ".14" : "0"}/>
        <text x="27.5" y="34" textAnchor="middle" fontWeight="600" fontSize="16"
          fill={lit ? color : "#9696a8"}>{`F${i+1}`}</text>
        <rect x="12" y="57" width="31" height="3" rx="1.5" fill={color}/>
      </g>;
    })}
  </svg>;
}

export function MeterPreview() {
  const [valueBp, setValueBp] = useState(5000);
  const [brightness, setBrightness] = useState(255);
  const [frame, setFrame] = useState<MeterFrame | null>(null);
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    // Coalesce pointer events and discard replies for superseded inputs.
    let current = true;
    const id = requestAnimationFrame(() => {
      invoke<MeterFrame>("preview_meter", { valueBp, brightness }).then(result => {
        if (current) {
          setFrame(result);
          setFailed(false);
        }
      }).catch(() => {
        if (current) {
          setFrame(null);
          setFailed(true);
        }
      });
    });
    return () => { current = false; cancelAnimationFrame(id); };
  }, [valueBp, brightness]);

  return <div className="meter">
    <div className="title">
      <h1>CPU gradient meter</h1>
      <span className="simulation">Simulation</span>
    </div>
    <section className="stage">
      <div className="stage-heading">
        <h3>Wooting 80HE ANSI <span>· F1–F12</span></h3>
        {frame && <span role="status">{frame.lit_count} / 12 keys filled</span>}
      </div>
      {frame ? <FunctionRow frame={frame}/> :
        <p role="status">{failed ? "Preview unavailable. Move a slider to retry." : "Rendering preview…"}</p>}
      <p>Higher usage fills more keys from left to right.</p>
    </section>
    <section className="inputs">
      <div className="usage">
        <label htmlFor="cpu">Simulated CPU usage</label>
        <output htmlFor="cpu">{valueBp / 100}%</output>
      </div>
      <input id="cpu" type="range" min="0" max="10000" value={valueBp}
        aria-valuetext={`${valueBp / 100}%`} onChange={e => setValueBp(e.currentTarget.valueAsNumber)}/>
      <div className="presets">
        {[0, 2500, 5000, 7500, 9999, 10000].map(bp =>
          <button key={bp} aria-pressed={bp === valueBp} onClick={() => setValueBp(bp)}>{bp / 100}%</button>)}
      </div>
      <div className="intensity">
        <label htmlFor="brightness">Preview brightness</label>
        <input id="brightness" type="range" min="0" max="255" value={brightness}
          onChange={e => setBrightness(e.currentTarget.valueAsNumber)}/>
        <output htmlFor="brightness">{brightness} / 255</output>
      </div>
    </section>
    <footer>Private preview · Uses simulated data and leaves your keyboard and saved setup unchanged.</footer>
  </div>;
}
