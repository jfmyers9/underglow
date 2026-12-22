// Simulator only. Exercise compact Studio with a private, paused fixture engine.
(async () => {
  let stage="start";
  const finish=result=>window.__TAURI_INTERNALS__.invoke("smoke_presented",{keys:[result]});
  const find=selector=>document.querySelector(selector);
  async function wait(label,check,attempts=150){
    stage=label;
    for(let i=0;i<attempts;i++){
      const result=check();
      if(result)return result;
      await new Promise(resolve=>setTimeout(resolve,50));
    }
    throw Error(label);
  }
  async function click(label){
    const button=await wait(label,()=>Array.from(document.querySelectorAll("button"))
      .find(b=>b.offsetWidth&&!b.disabled&&b.textContent.trim()===label));
    button.scrollIntoView({block:"nearest"});
    for(const part of document.querySelectorAll(".command-work,.command-work .api-content,.command-work .api-footer")){
      if(part.scrollWidth>part.clientWidth+1){stage="overflow at "+label;throw Error(stage);}
    }
    button.click();
  }
  function type(element,value){
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,"value").set.call(element,value);
    element.dispatchEvent(new Event("input",{bubbles:true}));
  }
  try {
    await wait("connection",()=>find(".connection.connected"));
    await wait("active draft",()=>find(".toolbar .lighting"));
    await click("New setup");
    const blank=await wait("blank setup",()=>Array.from(document.querySelectorAll(".starter b")).find(b=>b.textContent==="Blank setup"));
    blank.closest("button").click();
    await wait("blank",()=>find(".empty"));
    await click("Sources");
    await click("+ Add command");
    await click("Try example data");
    await wait("disk example",()=>find(".command-work .api-tree")?.textContent.includes("44%"));
    await click("Run once");
    const available=await wait("available",()=>find(".command-work .api-row:nth-child(2) input"));
    available.click();
    await click("Save source");
    await click("Allow live runs");
    await click("Use field");
    await click("Add meter");
    await wait("passive draft",()=>find(".field-monitor")?.textContent.includes("Start live preview"));
    await click("Start live preview");
    const mask=()=>Array.from(document.querySelectorAll(".cap.lit[data-key]"),el=>el.dataset.key).join();
    await wait("disk paint checks",()=>window.diskMasksPassed,500);
    await wait("five disk keys",()=>mask()==="f1,f2,f3,f4,f5" && find(".field-monitor")?.textContent.includes("44%"));
    await click("Simulate");
    await click("50%");
    await wait("six simulated keys",()=>mask()==="f1,f2,f3,f4,f5,f6");
    await click("Live");
    await wait("back to disk",()=>mask()==="f1,f2,f3,f4,f5");
    await click("Stop live preview");
    await click("Save setup");
    await wait("command review",()=>find(".binding-review")?.textContent.includes("Approved this session"));
    await click("Save and select");
    await wait("saved",()=>find(".toolbar .badge")?.textContent==="Saved");
    await click("Sources");
    const saved=await wait("saved disk",()=>find(".source-list button span") && Array.from(document.querySelectorAll(".source-list button span"))
      .find(s=>s.textContent.startsWith("Disk utilization")));
    saved.closest("button").click();
    await click("Show readings");
    await wait("both readings",()=>find(".command-work .api-card")?.textContent.includes("507.355 GiB")&&find(".command-work .api-card")?.textContent.includes("44%"));
    await click("Stop live runs");
    await wait("stopped",()=>find(".command-work .api-status")?.textContent==="Runs off");
    await wait("revocation clears preview",()=>mask()==="" && find(".field-monitor")?.textContent.includes("Stopped"));
    await click("+ Add command");
    await click("Custom program");
    const path=await wait("program",()=>find('.command-work #command-program'));
    type(find(".command-work input[maxlength]"),"Example sensors");
    type(path,"/usr/bin/example");
    // Preserve the same cross-source admission throttle as production.
    await new Promise(resolve=>setTimeout(resolve,2100));
    const select=find(".command-work select");
    select.value="json";
    select.dispatchEvent(new Event("change",{bubbles:true}));
    await click("Run once");
    const load=await wait("json",()=>find('input[aria-label="load"]'));
    load.click();
    await click("Save source");
    await wait("json saved",()=>find(".command-work h2")?.textContent==="Example sensors");
    await click("Use field");
    await click("Add meter");
    await wait("command meter",()=>!find(".sources") && find(".field-monitor"));
    await click("Convert to color scale");
    await wait("command scale",()=>document.querySelectorAll(".stop-row").length===3);
    await click("Entire keyboard");
    (await wait("simulate endpoint",()=>find('[aria-label="Simulate Stop 3"]'))).click();
    await wait("command scale preview",()=>document.querySelectorAll(".cap.lit").length===84);
    // Reuse the saved disk signal above the scale without restarting the command.
    const escape=()=>find('.cap[data-key="escape"]').style.getPropertyValue("--rgb").replace(/\s/g,"");
    const underlying=escape();
    const disk=await wait("reuse disk",()=>Array.from(document.querySelectorAll(".signal-row"))
      .find(b=>b.textContent.includes("Space used")));
    disk.click();
    await click("Threshold indicator");
    await click("Add indicator");
    for(const [index,value,rgb] of [[1,"80%","255,170,0"],[2,"90%","255,35,35"]]){
      const button=await wait("simulate threshold "+index,()=>find('[aria-label="Simulate Threshold '+index+'"]'));
      button.click();
      await wait("Escape at "+value,()=>escape()===rgb && find(".field-monitor output")?.textContent===value);
    }
    await click("Simulate idle");
    await wait("Escape shows lower layer",()=>escape()===underlying && find(".scale-reading")?.textContent.includes("Transparent"));
    await click("＋ Add threshold");
    await wait("three bounds",()=>document.querySelectorAll(".threshold-row").length===3);
    await click("↶ Undo");
    await wait("restored bounds",()=>document.querySelectorAll(".threshold-row").length===2);
    await click("Return all to Live");
    await click("Save setup");
    await wait("review indicator",()=>find(".binding-review")?.textContent.includes("Threshold indicator"));
    await click("Save and select");
    await wait("saved alert",()=>find(".toolbar .badge")?.textContent==="Saved");
    await click("＋ Add layer");
    (await wait("battery source",()=>Array.from(document.querySelectorAll(".source-list button"))
      .find(b=>b.textContent.startsWith("Battery level")))).click();
    await wait("battery selected",()=>find('.source-detail [aria-label="Signal name"]')?.value==="Battery level");
    await click("Signal pulse");
    await wait("arrows preset",()=>find('.visualization-picker [aria-pressed="true"]')?.textContent.trim()==="Signal pulse"
      && find(".meter-target select")?.value==="Arrows");
    await click("Add pulse");
    await wait("pulse controls",()=>find(".pulse-editor"));
    await click("Simulate");
    await click("0%");
    const period=s=>find(".stage .count")?.textContent===s+" s per breath";
    await wait("empty battery",()=>period(1.5));
    const steady=()=>find(".scale-reading button")?.getAttribute("aria-pressed")==="true";
    if(steady()) await click("Steady preview");
    const arrows=()=>["arrowup","arrowleft","arrowdown","arrowright"].map(key=>
      find('.cap[data-key="'+key+'"]').style.getPropertyValue("--rgb").replace(/\s/g,""));
    const synchronized=()=>{
      const rgb=arrows();
      return rgb[0] && new Set(rgb).size===1 && rgb[0];
    };
    const first=await wait("synchronized arrows",synchronized);
    await wait("arrows breathing",()=>synchronized() && synchronized()!==first);
    await click("100%");
    await wait("full battery",()=>period(6));
    await click("Steady preview");
    await wait("steady peak",()=>steady() && synchronized()==="52,211,153");
    type(find("#period_at_max_ms"),"8000");
    await wait("custom period",()=>period(8));
    await click("↶ Undo");
    await wait("restored period",()=>period(6));
    await click("Return all to Live");
    await click("Save setup");
    await wait("review pulse",()=>find(".binding-review")?.textContent.includes("Signal pulse"));
    await click("Save and select");
    await wait("saved pulse",()=>find(".toolbar .badge")?.textContent==="Saved");
    await finish("passed");
  }catch{
    await finish(stage+" "+(find(".command-work .invalid, .source-detail .invalid, .editor [role=alert]")?.textContent??""));
  }
})();
