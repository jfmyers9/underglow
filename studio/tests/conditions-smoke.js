// Run the real compact Studio WebView with a paused fixture engine.
(async function () {
  let stage = "start";
  const timings = [];
  const finish = result => window.__TAURI_INTERNALS__.invoke("smoke_presented", {keys:[result],timings});
  const find = selector => document.querySelector(selector);
  async function wait(label, read) {
    stage = label;
    for (let n = 0; n < 100; n++) {
      const value = read();
      if (value) return value;
      await new Promise(resolve => setTimeout(resolve,40));
    }
    throw Error(label);
  }
  const see = selector => wait(selector,()=>find(selector));
  async function click(text, scope = "") {
    const button = await wait(text,()=>Array.from(document.querySelectorAll(scope+" button"))
      .find(b=>b.offsetWidth && !b.disabled && b.textContent.trim()===text));
    button.scrollIntoView({block:"nearest"});
    button.click();
  }
  async function input(selector,value) {
    const field = await see(selector);
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,"value").set.call(field,value);
    field.dispatchEvent(new Event("input",{bubbles:true}));
  }
  async function blank() {
    await click("New setup");
    (await see(".starters .starter:last-child")).click();
    await see(".empty");
  }
  async function rule(signal) {
    (await see('[aria-label="Edit Show when"]')).click();
    if (signal==="Always") return click("Always","dialog");
    const select = await see('[aria-label="Condition signal"]');
    const option = Array.from(select.options).find(o=>o.textContent.includes(signal));
    stage = signal+" option";
    select.value = option.value;
    select.dispatchEvent(new Event("change",{bubbles:true}));
    await wait("compact condition dialog",()=>{
      const form=find(".condition-form"), dialog=form?.closest("dialog");
      return dialog && dialog.scrollWidth<=dialog.clientWidth+1 &&
        form.querySelector(".primary").getBoundingClientRect().bottom<=innerHeight;
    });
  }
  const arrows = (on,status) => wait(status,()=>{
    const lit = Array.from(document.querySelectorAll(".cap.lit"));
    return find(".condition-state")?.textContent===status &&
      lit.length===(on?4:0) && lit.every(key=>key.dataset.key.startsWith("arrow"));
  });
  try {
    await see(".connection.connected");
    await blank();
    await click("＋ Add layer");
    (await wait("Battery level",()=>Array.from(document.querySelectorAll(".source-list button"))
      .find(b=>b.textContent.startsWith("Battery level")))).click();
    await wait("battery selected",()=>find('.source-detail [aria-label="Signal name"]')?.value==="Battery level");
    await click("Signal pulse");
    await click("Add pulse");
    await rule("Charging");
    await wait("Boolean operators only",()=>find('[aria-label="Comparison"]')?.options.length===2 &&
      !find('[aria-label="Condition value"]'));
    await click("Apply","dialog");
    await arrows(false,"Condition false");
    await click("↶ Undo");
    await wait("Undo restores the pulse",()=>!find(".condition-state") && document.querySelectorAll(".cap.lit").length===4);
    await rule("Charging");
    await wait("Undo removed the new signal",()=>find('[aria-label="Condition signal"]').selectedOptions[0].textContent.includes("＋"));
    await click("Apply","dialog");
    await arrows(false,"Condition false");
    await click("Test signal in Sources");
    await click("Simulate","dialog");
    (await see('[aria-label="Simulated charging"]')).click();
    (await see('dialog [aria-label="Close"]')).click();
    await arrows(true,"Active");
    await rule("Battery level");
    await input('[aria-label="Condition value"]',"22.001");
    await see('.condition-form [aria-invalid="true"]');
    await wait("reject invalid percentage",()=>find(".condition-form .primary").disabled);
    await click("Cancel","dialog");
    await arrows(true,"Active");
    await rule("Battery level");
    await input('[aria-label="Condition value"]',"22.01");
    await click("Apply","dialog");
    await arrows(false,"Condition false");
    await rule("Always");
    await click("Apply","dialog");
    await wait("clear restores the pulse",()=>!find(".condition-state") && document.querySelectorAll(".cap.lit").length===4);
    await click("↶ Undo");
    await arrows(false,"Condition false");
    await click("↶ Undo");
    await arrows(true,"Active");
    await click("Save setup");
    await wait("condition review",()=>find(".binding-review")?.textContent.includes("Charging is on"));
    (await see('dialog input[type="checkbox"]')).click();
    await input(".copy-name input","Charging arrows");
    await click("Save copy");
    await wait("saved",()=>find(".toolbar .badge")?.textContent==="Saved");
    await blank();
    await click("Library");
    const entry=await wait("saved copy",()=>Array.from(document.querySelectorAll(".reuse"))
      .find(row=>row.querySelector("b")?.textContent==="Charging arrows"));
    entry.querySelector("button").click();
    await click("Discard and open");
    await arrows(false,"Condition false");
    await wait("only the rule persisted",()=>!find(".preview-banner") &&
      find(".rule-evidence")?.textContent.includes("Charging is on"));
    const count = selector => document.querySelectorAll(selector).length;
    const starter = scope => wait("Battery status in "+scope,()=>Array.from(document.querySelectorAll(scope+" button"))
      .find(b=>b.textContent.startsWith("Battery status")));
    const amber = () => count(".cap.lit")===4 && Array.from(document.querySelectorAll(".cap.lit"))
      .every(key=>key.dataset.key.startsWith("arrow") && key.style.getPropertyValue("--rgb").replace(/\s/g,"")==="255,170,0");
    const selected = name=>find(".layer[data-selected=true] button")?.textContent.startsWith(name);
    await click("＋ Add layer");
    (await starter(".source-list")).click();
    const replace = await see('.battery-status input[type="checkbox"]');
    await wait("replacement requires consent",()=>!replace.checked && count(".battery-legend i")===3);
    replace.click();
    await click("Replace and add group");
    const grouped=()=>find(".group-title[aria-pressed=true]") && find(".battery-limits") && count(".layer")===3 && amber();
    const flatten=async()=>{
      await click("Ungroup");
      await click("Ungroup","dialog");
      await wait("flat v9 compatibility",()=>!find(".group-title") && selected("Charging pulse") && amber());
    };
    await wait("replace pulse",grouped);
    await click("↶ Undo");
    await wait("replacement undo",()=>count(".layer")===1 && count(".cap.lit")===0);
    await click("New setup");
    (await starter(".starters")).click();
    await click("Create setup");
    await wait("starter in new setup",grouped);
    await flatten();
    find(".layer:last-child button").click();
    await wait("low battery",()=>selected("Low battery") && find(".condition-state")?.textContent==="Active");
    (await see('[aria-label="Edit Show when"]')).click();
    await wait("three All rows",()=>count(".rule-row")===3 && !find(".rule-overlap") &&
      find(".rule-mode [aria-pressed=true]")?.textContent==="All");
    await input(".rule-row:nth-child(2) input","30");
    await wait("contradiction",()=>find(".condition-form .invalid")?.textContent.includes("never match"));
    await click("Any","dialog");
    await wait("overlapping rules",()=>find(".rule-overlap") && !find(".condition-form .invalid"));
    await click("Apply","dialog");
    await wait("saved Any group",()=>find(".condition-summary b")?.textContent==="Any");
    (await see('[aria-label="Edit Show when"]')).click();
    (await see('[aria-label="Remove condition 3"]')).click();
    await wait("removed one row",()=>count(".rule-row")===2);
    await click("＋ Add condition","dialog");
    await wait("incomplete group",()=>count(".rule-row")===3 && find(".condition-form .primary").disabled);
    const signal=find(".rule-row:last-child select");
    signal.value=Array.from(signal.options).find(o=>o.textContent==="Battery level").value;
    signal.dispatchEvent(new Event("change",{bubbles:true}));
    await input(".rule-row:last-child input","50");
    await click("Apply","dialog");
    await wait("updated row",()=>find(".rule-evidence")?.textContent.includes("50%"));
    await click("↶ Undo");
    await wait("undo row",()=>find(".rule-evidence")?.textContent.includes("< 30%"));
    await click("↶ Undo");
    await wait("undo mode",()=>find(".condition-summary b")?.textContent==="All" && amber());
    await click("↶ Undo");
    await wait("undo ungroup",()=>!!find(".group-title"));
    await click("↶ Undo");
    await wait("undo new starter",()=>count(".layer")===1 && count(".cap.lit")===0);
    await click("New setup");
    (await starter(".starters")).click();
    await click("Create setup");
    await wait("starter before save",grouped);
    await flatten();
    await click("Save setup");
    await wait("review all rules",()=>count(".binding-review section")===3 &&
      find(".binding-review")?.textContent.includes("Battery level ≥ 15% and Battery level < 30%"));
    await click("Save and select");
    await wait("saved starter",()=>find(".toolbar .badge")?.textContent==="Saved");
    await blank();
    await click("Library");
    const dashboard=await wait("saved starter entry",()=>Array.from(document.querySelectorAll(".reuse"))
      .find(row=>row.querySelector("b")?.textContent==="Battery status"));
    dashboard.querySelector("button").click();
    await click("Discard and open");
    await wait("reopened starter",()=>count(".layer")===3 && amber());
    const preset = name=>click(name,".battery-presets");
    const colors = ()=>Array.from(document.querySelectorAll(".cap.lit"),
      key=>key.style.getPropertyValue("--rgb").replace(/\s/g,""));
    const uniform=rgb=>colors().length===4 && colors().every(c=>c===rgb);
    const summary=()=>find(".preset-pair").textContent;
    const evidence=()=>Array.from(document.querySelectorAll(".rule-evidence li"),li=>li.dataset.verdict).join();
    const steady=find(".scale-reading button");
    const restore=steady.getAttribute("aria-pressed")!=="true";
    if(restore) await click("Steady preview");
    await wait("compact preset panel",()=>count(".preset-layers button")===3 &&
      find(".battery-presets").scrollWidth<=find(".battery-presets").clientWidth+1);
    await preset("10% · Off");
    await wait("critical at 10",()=>uniform("255,35,35") && summary().includes("10.00%") &&
      summary().includes("Simulated · Off") && evidence()==="fail");
    // A different intermediate color or a blank board would be visible to the user.
    const observed=[];
    const observer=new MutationObserver(()=>observed.push(colors().join("|")));
    observer.observe(find(".board"),{attributes:true,subtree:true,attributeFilter:["style","class"]});
    await preset("10% · Charging");
    await wait("charging at 10",()=>uniform("0,255,0") && evidence()==="pass" && summary().includes("Simulated · On"));
    observer.disconnect();
    stage="atomic battery switch";
    if(!observed.length || observed.some(s=>!["255,35,35","0,255,0"].some(c=>s===Array(4).fill(c).join("|")))) throw Error();
    await click("Missing",".canvas .monitor");
    await wait("missing renderer despite pass",()=>evidence()==="pass" && !colors().length &&
      find(".preview-reason")?.textContent.includes("Waiting for Battery level"));
    await preset("15% · Off");
    await wait("low threshold",amber);
    find(".preset-layers button:last-child").click();
    await wait("live row diagnostics",()=>selected("Low battery") && evidence()==="pass,pass,pass" &&
      find(".rule-evidence")?.textContent.includes("Simulated · 15.00%"));
    await preset("30% · Off");
    await wait("30 reveals background",()=>!colors().length && evidence()==="pass,pass,fail" &&
      find(".preview-reason")?.textContent.includes("Battery level < 30%"));
    await preset("Missing both");
    await wait("missing is not zero",()=>evidence()==="unknown,unknown,unknown" &&
      count(".rule-evidence [data-verdict=unknown]")===3 && summary().split("Missing").length===3 &&
      find(".monitor output")?.textContent==="Missing");
    await preset("Return battery to Live");
    await wait("pair back to Live",()=>!find(".preview-banner") && amber() && evidence()==="pass,pass,pass");
    await preset("10% · Off");
    await wait("preset before reset",()=>uniform("255,35,35") && evidence()==="pass,fail,pass");
    await click("Return all to Live",".preview-banner");
    await wait("live after missing",()=>!find(".preview-banner") && amber() && evidence()==="pass,pass,pass" &&
      summary().includes("Live · 22.00%") && find(".toolbar .badge")?.textContent==="Saved");
    // The indicator has its own RGB output, but shares the layer's verdict.
    // Undo remounts the keyboard, so read the current element on each check.
    const barColor=()=>find(".indicator-bar")?.style.getPropertyValue("--rgb").replace(/\s/g,"");
    (await see(".indicator-bar")).click();
    const led = await see(".bar-pads button");
    led.dispatchEvent(new MouseEvent("click",{bubbles:true, shiftKey:true}));
    await wait("first LED selected",()=>led.getAttribute("aria-pressed")==="true" &&
      count('.bar-pads [aria-pressed="true"]')===1);
    await wait("low battery on arrows and light bar",()=>amber() && barColor()==="255,170,0");
    await preset("30% · Off");
    await wait("hidden arrows and light bar",()=>!colors().length && barColor()==="0,0,0" &&
      evidence()==="pass,pass,fail");
    await preset("Return battery to Live");
    await wait("live arrows and light bar",()=>amber() && barColor()==="255,170,0");
    await click("↶ Undo");
    await wait("original arrow target",()=>amber() && barColor()==="0,0,0" &&
      find(".toolbar .badge")?.textContent==="Saved");
    // Measure from preset click through the next paint opportunity with all
    // four arrow colors and ordered low-battery verdicts from the same edit.
    const cases=[
      ["10% · Charging","0,255,0","fail,fail,pass"],
      ["10% · Off","255,35,35","pass,fail,pass"],
      ["15% · Off","255,170,0","pass,pass,pass"],
      ["30% · Off",null,"pass,pass,fail"],
      ["Missing both",null,"unknown,unknown,unknown"],
    ];
    const paint=()=>new Promise(resolve=>requestAnimationFrame(resolve));
    for(let cycle=0;cycle<5;cycle++) for(const [name,rgb,verdicts] of cases) {
      const button=Array.from(document.querySelectorAll(".battery-presets button"))
        .find(b=>b.textContent===name);
      stage="paint "+name;
      const matches=()=>evidence()===verdicts && (rgb ? uniform(rgb) &&
        Array.from(document.querySelectorAll(".cap.lit")).every(key=>key.dataset.key.startsWith("arrow"))
        : !colors().length);
      const start=performance.now();
      button.click();
      do {
        await paint();
        if(performance.now()-start>4000) throw Error(stage);
      } while(!matches());
      await paint();
      if(!matches()) throw Error(stage);
      timings.push(Math.round((performance.now()-start)*1000));
    }
    await preset("Return battery to Live");
    await wait("recovered after presets",()=>amber() && evidence()==="pass,pass,pass");
    if(restore) await click("Steady preview");
    await finish("passed");
  } catch { await finish(stage); }
})();
