// Run the real compact Studio WebView with a paused fixture engine.
(async function () {
  let stage = "start";
  const finish = result => window.__TAURI_INTERNALS__.invoke("smoke_presented", {keys:[result]});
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
      find(".condition-summary")?.textContent.includes("Charging is on"));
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
    await click("Replace and add layers");
    await wait("replace pulse",()=>selected("Charging pulse") && count(".layer")===3 && amber());
    await click("↶ Undo");
    await wait("replacement undo",()=>count(".layer")===1 && count(".cap.lit")===0);
    await click("New setup");
    (await starter(".starters")).click();
    await click("Create setup");
    await wait("starter in new setup",()=>selected("Charging pulse") && count(".layer")===3 && amber());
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
    await wait("saved Any group",()=>find(".condition-summary p")?.textContent.includes(" or "));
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
    await wait("updated row",()=>find(".condition-summary p")?.textContent.includes("50%"));
    await click("↶ Undo");
    await wait("undo row",()=>find(".condition-summary p")?.textContent.includes("< 30%"));
    await click("↶ Undo");
    await wait("undo mode",()=>find(".condition-summary p")?.textContent.includes(" and ") && amber());
    await click("↶ Undo");
    await wait("undo new starter",()=>count(".layer")===1 && count(".cap.lit")===0);
    await click("New setup");
    (await starter(".starters")).click();
    await click("Create setup");
    await wait("starter before save",amber);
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
    await finish("passed");
  } catch { await finish(stage); }
})();
