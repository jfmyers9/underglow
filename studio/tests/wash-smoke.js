// Runs only in the explicitly selected simulator smoke test. Exercise the real
// React controls and Tauri commands, with no live request or hardware access.
(async function () {
  let stage = "start";
  const finish = result => window.__TAURI_INTERNALS__.invoke("smoke_presented", {keys:[result]});
  async function wait(label, find) {
    stage = label;
    const end=performance.now()+7000;
    while (performance.now()<end) {
      const value = find();
      if (value) return value;
      await new Promise(resolve => setTimeout(resolve, 40));
    }
    throw Error();
  }
  const click = async text => {
    const button = await wait(text, () => Array.from(document.querySelectorAll("button"))
      .find(b => b.offsetWidth && !b.disabled && b.textContent.trim() === text));
    button.scrollIntoView({block:"nearest"});
    button.click();
  };
  const see = selector => wait(selector, () => document.querySelector(selector));
  const open=async()=>{
    await click("New setup");
    (await see(".starter:has(.wash-strip)")).click();
    await see(".wash-options");
  };
  const wash=async(label)=>{
    await wait("five temperature stops",()=>document.querySelectorAll(".stop-row").length===5);
    await wait("teal wash "+label,()=>{
      const caps=Array.from(document.querySelectorAll(".cap[data-key]"));
      return caps.length===84 && caps.every(cap=>cap.style.getPropertyValue("--rgb").replace(/\s/g,"")==="47,215,203");
    });
  };
  try {
    await see(".connection.connected");
    await see(".toolbar .lighting");
    await open();
    await click("Try example");
    await wash("offline");
    await wait("offline save disabled",()=>Array.from(document.querySelectorAll(".toolbar button"))
      .some(b=>b.disabled && b.textContent==="Save setup"));
    await open();
    await click("Cancel");
    await wash("cancel");
    await open();
    await click("Set up weather");
    await click("Test with example data");
    await click("Review 1 field →");
    await click("Save source");
    await see(".api-status[data-on=false]");
    await wait("temperature alone",()=>document.querySelectorAll(".api-value").length===1);
    await click("Create temperature wash");
    await wait("source example",()=>!document.querySelector("dialog") &&
      document.querySelector(".preview-banner")?.textContent.includes("Preview only"));
    await wash("test reading");
    await click("↶ Undo");
    await wait("undo recovers offline draft",()=>document.querySelector(".preview-banner")?.textContent.includes("Berlin example"));
    await wash("undo");
    await click("Link weather to save");
    await see(".source-detail .api-note");
    const choose=async(label,text)=>{
      const select=await wait(label,()=>Array.from(document.querySelectorAll(".api-note select"))
        .find(s=>s.parentElement.textContent.startsWith(label) && Array.from(s.options).some(o=>o.textContent.includes(text))));
      select.value=Array.from(select.options).find(o=>o.textContent.includes(text)).value;
      select.dispatchEvent(new Event("change",{bubbles:true}));
    };
    await choose("Replacement source","Berlin weather");
    await choose("Replacement field","temperature_2m");
    await click("Confirm relink");
    await wait("unlinked example cleared",()=>!document.querySelector(".preview-banner"));
    await click("← Berlin weather");
    await click("Enable live updates");
    await click("Allow live updates");
    await see(".api-status[data-on=true]");
    (await see('dialog button[aria-label="Close"]')).click();
    await wash("relinked");
    await open();
    await wait("saved weather coordinates and unit",()=>document.querySelector('.wash-source[aria-pressed=true]')?.textContent.includes("52.52, 13.41 · °C"));
    await click("Create draft");
    await wash("new starter");
    await click("Save setup");
    await wait("review source and coverage",()=>document.querySelector("dialog")?.textContent.includes("Entire keyboard")
      && document.querySelector("dialog")?.textContent.includes("api.open-meteo.com"));
    await click("Save and select");
    await wait("wash saved",()=>document.querySelector(".toolbar .badge")?.textContent==="Saved");
    await open();
    await wait("active connection",()=>document.querySelector('.wash-source[aria-pressed=true]')?.textContent.includes("Current setup"));
    await click("Cancel");
    await finish("passed");
  } catch { await finish(stage+" · "+(document.querySelector("dialog .api-note, .banner[role=alert], .source-detail h2, .field-monitor")?.textContent.slice(0,180)??"")); }
})();
