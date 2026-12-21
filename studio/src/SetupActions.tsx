import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";
import { Dialog } from "./Dialog";
import { sameOrigin, type Draft, type Edit, type Origin } from "./draft";

export type Output = {
  apiSources: boolean; apiReadings:boolean; apiFixtures: boolean;
  state: string; error: boolean; brightness: number;
  liveMetrics: string[]; batch: boolean; setupVersions: number[]; canSave: boolean; canResume: boolean; name?: string;
};
type Props = {
  draft: Draft; edit: (edit: Edit) => void; engine: string; output: Output | null;
  active: Origin | null; changed: boolean; batteryWarning: string;
};
type Entry = { id: string; name: string; layers: number };
type Confirmation = { action: "save" | "library" | "resume"; expected: Origin; pause: boolean; brightness: number };

function Library({ expected, dirty, open }: { expected: Origin; dirty: boolean; open: (id: string) => void }) {
  const [entries, setEntries] = useState<Entry[]>();
  const [error, setError] = useState("");
  const [selection, select] = useState<Entry>();
  useEffect(() => {
    invoke<Entry[]>("list_setups", { expected }).then(setEntries).catch(e => setError(String(e)));
  }, [expected]);
  if (error) return <p role="alert">{error}</p>;
  if (!entries) return <p>Reading saved setups…</p>;
  if (selection) return <>
    <p>Discard unsaved edits and open <b>{selection.name}</b>? This clears undo history.</p>
    <div className="actions"><button onClick={() => select(undefined)}>Back</button>
      <button className="primary" onClick={() => open(selection.id)}>Discard and open</button></div>
  </>;
  return <>
    <p>Open a setup for editing. Keyboard lighting stays unchanged.</p>
    {!entries.length && <p>No saved setups yet.</p>}
    {entries.map(entry => <div className="line reuse" key={entry.id}>
      <div>{entry.name}<p>{entry.layers} {entry.layers === 1 ? "layer" : "layers"} · {entry.id === expected.id ? "Selected by engine" : entry.id}</p></div>
      <button onClick={() => dirty ? select(entry) : open(entry.id)}>Open</button>
    </div>)}
  </>;
}

export function SetupActions({ draft, edit, engine, output, active, changed, batteryWarning }: Props) {
  const live = Object.keys(draft.overrides).length === 0;
  const [confirm, setConfirm] = useState<Confirmation>();
  const [copy, setCopy] = useState(false);
  const [name, setName] = useState("");
  const close = () => setConfirm(undefined);
  const running = !!output && (output.state !== "paused" || output.error);
  const supported = output?.canSave && active;
  const compatible = !draft.api_signals.length && output?.setupVersions.includes(draft.schema_version)
    && draft.signals.every(s => output.liveMetrics.includes(s.metric));
  const saved = draft.selected && !draft.dirty && !changed;
  const show = (action: Confirmation["action"]) => {
    if (!active || !output) return;
    setName((draft.name + " copy").slice(0,128));
    setCopy(changed);
    setConfirm({ action, expected: active, pause: running, brightness: output.brightness });
  };
  function perform(action: Edit) {
    close();
    edit(action);
  }
  const expired = confirm && (!active || !sameOrigin(confirm.expected, active)
    || (confirm.action !== "library" && running !== confirm.pause)
    || (confirm.action === "resume" && output?.brightness !== confirm.brightness));
  const reason = !output ? "Connect to an engine to save." : !output.canSave ? "Update the engine to save."
    : !active ? "Adopt a setup in the companion app first." : !output.canResume ? "Hardware disabled" : "";
  const status = output?.error && output.state === "paused" ? "Pause incomplete" :
    output?.state === "retrying" ? "Retrying keyboard" : output?.state === "active" ? "Lighting active" :
    output?.state === "error" ? "Lighting error" : "Lighting paused";
  return <>
    {engine === "offline" ? <button className="primary" onClick={() => edit({kind:"start"})}>Start engine</button> :
      !supported ? <span className="action-hint">{reason}</span> : <>
        <button onClick={() => show("library")}>Library</button>
        {!compatible && <span className="action-hint">{draft.api_signals.length?"API meters · Preview only":"Update the engine to save these signals"}</span>}
        <button className="primary" disabled={!compatible} onClick={() => show("save")}>
          {changed ? "Save a copy" : saved ? "Save as…" : !draft.dirty && draft.stored ? "Select setup" : "Save setup"}
        </button>
        <span className={"lighting " + output.state} role="status" title={output.name}>
          {output.canResume ? status : reason}
        </span>
        {running ? <button onClick={() => edit({kind:"pause",expected:active})}>Pause lighting</button>
          : output.canResume && (saved && !live ? <span className="action-hint">Return all to Live to resume</span> :
            <button className="resume" disabled={!saved} title={saved ? "Run the saved setup" : "Save and select the setup first"}
              onClick={() => show("resume")}>Resume lighting</button>)}
      </>}
    {confirm && <Dialog title={confirm.action === "library" ? "Saved setups" :
      confirm.action === "resume" ? "Resume lighting?" : "Save setup"} close={close}>
      {expired ? <p role="alert">The engine changed. Close this dialog and check the current setup before continuing.</p>
        : confirm.action === "library" ? <Library expected={confirm.expected} dirty={draft.dirty}
          open={id => perform({kind:"load",selected:[confirm.expected,id]})}/>
        : confirm.action === "resume" ? <>
          <p>Run <b>{draft.name}</b> on your physical keyboard with live inputs and engine brightness {confirm.brightness} / 255?</p>
          {batteryWarning && <p className="shared">{batteryWarning}</p>}
          <p>Underglow takes control of RGB lighting and keeps running after Studio closes. Pause to release the keyboard.</p>
          <div className="actions"><button onClick={close}>Cancel</button>
            <button className="primary" disabled={!saved || !live} onClick={() => perform({kind:"resume",expected:confirm.expected})}>Resume lighting</button></div>
        </> : <SaveDialog draft={draft} copy={copy || saved} setCopy={changed || saved ? undefined : setCopy}
          pause={confirm.pause} name={name} setName={setName} close={close}
          save={copyName => perform({kind:"save",expected:confirm.expected,pause:confirm.pause,copy:copyName})}/>}
    </Dialog>}
  </>;
}

function SaveDialog({ draft, copy, setCopy, pause, name, setName, save, close }: {
  draft: Draft; copy: boolean; setCopy?: (value:boolean) => void; pause:boolean;
  name: string; setName: (value:string) => void; save: (name:string|null) => void; close: () => void;
}) {
  const invalid = !!document.querySelector('.inspector [aria-invalid="true"]');
  return <>
    <p>{pause ? "Pause the current lighting and save " : "Save "}<b>{draft.name}</b> to the engine library and select it for output. Lighting stays paused until you resume.</p>
    {draft.schema_version === 3 && <p>This setup requires v3. Older engines cannot open a library containing it. The engine backs up your state before the first upgrade.</p>}
    {setCopy && <label className="copy"><input type="checkbox" checked={copy} onChange={e => setCopy(e.target.checked)}/> Save as a new copy</label>}
    {copy && <label className="copy-name">Copy name<input value={name} maxLength={128} onChange={e=>setName(e.target.value)}/></label>}
    <p>Only the setup is saved. Simulated values and preview brightness stay private.</p>
    {invalid && <p className="invalid" role="alert">Fix or reset the invalid range before saving.</p>}
    <div className="actions"><button onClick={close}>Cancel</button>
      <button className="primary" disabled={invalid || (copy && !name.trim())}
        onClick={() => save(copy ? name : null)}>{pause ? "Pause and save" : copy ? "Save copy" : "Save and select"}</button></div>
  </>;
}
