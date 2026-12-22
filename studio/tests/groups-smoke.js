// Compact WebView, simulated battery at 22%, separate paused library.
(async function () {
  let stage = "start";
  const finish = result => window.__TAURI_INTERNALS__.invoke("smoke_presented",{keys:[result]});
  const find = selector => document.querySelector(selector);
  const all = selector => Array.from(document.querySelectorAll(selector));
  async function wait(label, read) {
    stage=label;
    for (let n=0;n<100;n++) {
      const result=read();
      if (result) return result;
      await new Promise(resolve=>setTimeout(resolve,40));
    }
    stage+=" "+(find("dialog [role=alert]")?.textContent??"");
    throw Error(stage);
  }
  async function click(label,scope="") {
    (await wait(label,()=>all(scope+" button")
      .find(b=>b.offsetWidth && !b.disabled && b.textContent.trim()===label))).click();
  }
  const press = async selector=>(await wait(selector,()=>find(selector))).click();
  async function input(label,value,scope="dialog") {
    const field=await wait(label,()=>find(scope+' [aria-label="'+label+'"]'));
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,"value").set.call(field,value);
    field.dispatchEvent(new Event("input",{bubbles:true}));
  }
  const arrows = ()=>all(".cap.lit").length===4 && all(".cap.lit").every(k=>k.dataset.key.startsWith("arrow"));
  const bar = ()=>!all(".cap.lit").length &&
    find(".indicator-bar")?.style.getPropertyValue("--rgb").replace(/\s/g,"")==="255,170,0";
  const apply = async()=>{
    await click("Edit shared target");
    await click("Light bar","dialog");
    await click("Apply target","dialog");
    await wait("light bar only",()=>!find("dialog") && bar());
  };
  try {
    await wait("engine",()=>find(".connection.connected"));
    await click("New setup");
    await press(".starters .starter:first-child");
    await wait("dashboard",()=>all(".layer").length===3);
    await click("Group");
    await wait("choose meter group",()=>all(".group-list input").length===3);
    const boxes=all(".group-list input");
    for (const box of boxes) if (box.checked) box.click();
    boxes[0].click();
    boxes[2].click();
    await wait("gap cannot be grouped",()=>find("dialog .primary").disabled &&
      find("dialog [role=status]").textContent.includes("in between"));
    boxes[1].click();
    await click("Create group");
    await wait("mixed targets",()=>find(".count")?.textContent.includes("Mixed"));
    await click("Edit shared target");
    await wait("ordered keys only",()=>all("dialog button").some(b=>b.textContent==="Entire keyboard" && b.disabled));
    await press('dialog [data-key="f3"]');
    await press('dialog [data-key="f1"]');
    await wait("preserve selection order",()=>find(".group-picker")?.textContent.includes("F3, F1"));
    await click("Apply target","dialog");
    await wait("all three meters",()=>!find("dialog") && all(".member-detail").length===3 &&
      all(".member-detail").every(row=>row.textContent.includes("F3, F1")));
    await click("↶ Undo");
    await wait("restore mixed",()=>find(".count")?.textContent.includes("Mixed"));
    await click("New setup");
    (await wait("Battery status",()=>all(".starters button").find(b=>b.textContent.startsWith("Battery status")))).click();
    await click("Create setup");
    const pair=(c,w)=>find('.battery-limits [aria-label="Critical below"]')?.value===c &&
      find('.battery-limits [aria-label="Warning below"]')?.value===w;
    const preset=name=>click(name,".battery-presets");
    const barIs=rgb=>!find(".cap.lit") && find(".indicator-bar")?.style.getPropertyValue("--rgb").replace(/\s/g,"")===rgb;
    const ungroup=async()=>{
      await click("Ungroup");
      await click("Ungroup","dialog");
      await wait("flat battery",()=>!find(".layer-group") && all(".layer").length===3);
    };
    await wait("auto-grouped starter",()=>arrows() && find(".group-title[aria-pressed=true]") && pair("15","30"));
    await input("Critical below","30",".battery-limits");
    await wait("invalid pair",()=>find(".battery-limits [role=alert]") && find(".battery-limits .primary").disabled);
    await input("Critical below","20",".battery-limits");
    await input("Warning below","35",".battery-limits");
    await wait("preview band",()=>find(".battery-intervals").textContent.includes("20% to below 35%") &&
      find(".battery-presets").textContent.includes("14.99%"));
    await click("Apply cutoffs");
    await wait("updated examples",()=>find(".battery-presets").textContent.includes("34.99%") &&
      find(".battery-presets").textContent.includes("19.99%"));
    await click("↶ Undo");
    await wait("undo both limits",()=>pair("15","30"));
    await input("Critical below","20",".battery-limits");
    await input("Warning below","35",".battery-limits");
    await click("Apply cutoffs");
    await wait("edited limits",()=>!find(".battery-limits .primary") && pair("20","35"));
    await apply();
    await preset("19.99% · Off");
    await wait("below critical",()=>barIs("255,35,35"));
    await preset("20% · Off");
    await wait("at critical",bar);
    await preset("34.99% · Off");
    await wait("below warning",bar);
    await preset("35% · Off");
    await wait("at warning",()=>barIs("0,0,0"));
    await preset("20% · Charging");
    await wait("charging",()=>find(".battery-output")?.textContent.includes("2.4 s per breath") &&
      find(".indicator-bar.lit") && !find(".cap.lit"));
    await preset("Missing level");
    await wait("unknown level",()=>barIs("0,0,0") && find(".battery-output")?.textContent.includes("Waiting"));
    await preset("Missing charging");
    await wait("unknown charging",()=>barIs("0,0,0"));
    await preset("Return battery to Live");
    await wait("restore battery",bar);
    const lowHex=find('[aria-label="Low hex"]');
    lowHex.focus();
    await input("Low hex","#22AA44",".group-inspector");
    lowHex.blur();
    await wait("recolored both endpoints",()=>barIs("34,170,68"));
    await click("↶ Undo");
    await wait("restore amber",bar);
    await click("Save as visualization");
    await input("Visualization name","Travel battery");
    await click("Save visualization","dialog");
    await wait("private catalog saved",()=>find("dialog [role=status]")?.textContent.includes("Travel battery"));
    await click("Done","dialog");
    await wait("save preserves preview",()=>!find("dialog") && pair("20","35") && bar());
    await click("Save setup");
    await click("Save and select");
    await wait("saved battery",()=>find(".toolbar .badge")?.textContent==="Saved");
    await click("New setup");
    await press(".starters .starter:last-child");
    await wait("blank before reopening battery",()=>find(".empty"));
    await click("Library");
    (await wait("saved typed group",()=>all(".reuse").find(row=>row.querySelector("b")?.textContent==="Battery status")))
      .querySelector("button").click();
    await click("Discard and open");
    await wait("persisted paired controls",()=>pair("20","35") && bar());
    await ungroup();
    await click("Group");
    await wait("choose existing trio",()=>all(".group-list input").length===3);
    for (const box of all(".group-list input")) if (!box.checked) box.click();
    await wait("recognition preview",()=>find(".battery-recognition")?.textContent.includes("20% to below 35%") &&
      find(".battery-recognition").textContent.includes("Light bar"));
    await click("Group as Battery status","dialog");
    await wait("recognized without reset",()=>pair("20","35") && bar());
    await click("New setup");
    (await wait("second Battery status",()=>all(".starters button").find(b=>b.textContent.startsWith("Battery status")))).click();
    await click("Create setup");
    await wait("fresh typed starter",()=>arrows() && pair("15","30"));
    await ungroup();
    const setupName=find('.toolbar [aria-label="Setup name"]');
    setupName.focus();
    await input("Setup name","Custom battery",".toolbar");
    setupName.blur();
    await wait("renamed custom setup",()=>find('.toolbar [aria-label="Setup name"]').value==="Custom battery");
    await click("Group");
    await wait("adjacent checklist",()=>all(".group-list input").length===3);
    for (const box of all(".group-list input")) if (!box.checked) box.click();
    await click("Create group");
    await wait("group selected",()=>find(".group-title[aria-pressed=true]") && arrows());
    const name=find('.group-inspector [aria-label="Group name"]');
    name.focus();
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,"value").set.call(name,"Battery lights");
    name.dispatchEvent(new Event("input",{bubbles:true}));
    name.blur();
    await wait("renamed",()=>find(".group-title")?.textContent.startsWith("Battery lights"));
    await press(".group-children .layer button");
    await press('[aria-label="Move layer down"]');
    await wait("reorder member",()=>find('.group-children .layer:nth-child(2)[data-selected=true]') && arrows());
    await click("↶ Undo");
    await wait("restore member position",()=>find('.group-children .layer:first-child[data-selected=true]'));
    await press(".fold");
    await wait("collapsed",()=>find(".group-title[aria-pressed=true]") && !find(".layer") && arrows());
    await press(".fold");
    await wait("expanded",()=>all(".layer").length===3);
    await click("Disable all");
    await wait("all off",()=>!find(".cap.lit") && find(".group-inspector .badge")?.textContent==="Off");
    await click("↶ Undo");
    await wait("undo disable",arrows);
    // A fixed 22% battery crosses the cutoff when both linked comparisons move.
    const color = rgb=>arrows() && all(".cap.lit").every(k=>k.style.getPropertyValue("--rgb").replace(/\s/g,"")===rgb);
    const control=".shared-thresholds .member-detail";
    await click("Link thresholds");
    await input("Control name","Critical below");
    const choices=all(".threshold-choice input");
    await wait("numeric comparisons only",()=>choices.length===3);
    choices[0].click();
    choices[2].click();
    await wait("unequal values need replacement",()=>find(".threshold-form .primary").disabled &&
      find('.threshold-form [aria-label="Shared value"]').value==="" && find(".threshold-form .warning"));
    choices[2].click();
    choices[1].click();
    await wait("common 15% threshold",()=>find('.threshold-form [aria-label="Shared value"]').value==="15" &&
      find(".threshold-form .primary").getBoundingClientRect().bottom<=innerHeight &&
      find("dialog").scrollWidth<=find("dialog").clientWidth+1);
    await click("Link conditions","dialog");
    await wait("saved link",()=>find(control)?.textContent.includes("15%") && color("255,170,0"));
    await press(control);
    await input("Shared value","25.001");
    await wait("reject fractional basis point",()=>find(".threshold-form .primary").disabled);
    await input("Shared value","25");
    await wait("two changes in review",()=>all(".threshold-choice").every(c=>c.textContent.includes("→ 25%")));
    await click("Apply changes","dialog");
    await wait("critical preview",()=>find(control)?.textContent.includes("25%") && color("255,35,35"));
    await click("↶ Undo");
    await wait("undo shared change",()=>find(control)?.textContent.includes("15%") && color("255,170,0"));
    await press(".group-children .layer:last-child button");
    await press('[aria-label="Edit Show when"]');
    await wait("linked field read only",()=>find('.rule-row:nth-child(2) input')?.readOnly);
    await press('[aria-label="Remove condition 2"]');
    await wait("review unlink",()=>find(".link-review") && find(".condition-form .primary").disabled);
    await press(".link-review input");
    await click("Apply","dialog");
    await wait("single layer edit",()=>!find("dialog") && all(".rule-evidence li").length===2);
    await click("↶ Undo");
    await click("Edit Critical below",".show-when");
    await input("Shared value","20");
    await click("Apply changes","dialog");
    await wait("shared lower bound",()=>find(".rule-evidence")?.textContent.includes("≥ 20%"));
    await press(".group-children .layer:nth-child(2) button");
    await wait("shared upper bound",()=>find(".rule-evidence")?.textContent.includes("< 20%"));
    await press(".group-title");
    await click("Duplicate group");
    await click("Duplicate","dialog");
    await wait("two blocks",()=>all(".layer-group").length===2 && all(".layer").length===6);
    await press('[aria-label="Move group down"]');
    await wait("block move",()=>find(".layer-group:last-child .group-title[aria-pressed=true]") && arrows());
    await click("Delete group");
    await click("Delete group","dialog");
    await wait("delete copy",()=>all(".layer").length===3 && arrows());
    await press(".group-title");
    await click("Edit shared target");
    await click("Light bar","dialog");
    await wait("compact review",()=>find("dialog").scrollWidth<=find("dialog").clientWidth+1);
    await click("Cancel","dialog");
    await wait("cancel unchanged",()=>!find("dialog") && arrows());
    await apply();
    await click("↶ Undo");
    await wait("undo all targets",arrows);
    await apply();
    await click("Save setup");
    await click("Save and select");
    await wait("saved",()=>find(".toolbar .badge")?.textContent==="Saved");
    await click("New setup");
    await press(".starters .starter:last-child");
    await wait("blank",()=>find(".empty"));
    await click("Library");
    (await wait("saved group",()=>all(".reuse").find(row=>row.querySelector("b")?.textContent==="Custom battery")))
      .querySelector("button").click();
    await click("Discard and open");
    await wait("reopened",()=>all(".group-children .layer").length===3 &&
      find(".group-title")?.textContent.startsWith("Battery lights") && bar());
    await press(".group-title");
    await wait("reopened threshold",()=>find(control)?.textContent.includes("20%"));
    await press(control);
    await click("Unlink","dialog");
    await click("Confirm unlink","dialog");
    await wait("unlink keeps light bar",()=>!find("dialog") && !find(control) && bar());
    await click("↶ Undo");
    await wait("undo unlink",()=>find(control)?.textContent.includes("20%"));
    await click("Ungroup");
    await click("Ungroup","dialog");
    await wait("flat light bar",()=>!find(".layer-group") && all(".layer").length===3 && bar());
    await click("↶ Undo");
    await wait("restored group",()=>find(".layer-group") && bar());
    await press(".group-title");
    await click("Group as Battery status",".group-inspector");
    await wait("review linked control",()=>find("dialog")?.textContent.includes("Critical below"));
    await click("Group as Battery status","dialog");
    await wait("converted custom",()=>pair("20","30") && bar());
    await click("↶ Undo");
    await wait("restore custom link",()=>find(control)?.textContent.includes("20%"));
    await click("New setup");
    await press(".starters .starter:last-child");
    await wait("other setup",()=>find(".empty"));
    const browse=async()=>{
      await click("＋ Add layer");
      await click("My visualizations","dialog");
      await wait("catalog",()=>find("dialog .reuse b")?.textContent==="Travel battery");
    };
    const review=async()=>{
      await browse();
      await click("Review","dialog");
      await wait("applied boundaries",()=>find("dialog .battery-intervals")?.textContent.includes("20% to below 35%"));
      await wait("compact catalog",()=>find("dialog").scrollWidth<=find("dialog").clientWidth+1);
    };
    await review();
    await wait("create both signals",()=>find("dialog").textContent.includes("3 / 64 layers · 2 / 16 signals"));
    await click("Add group","dialog");
    await wait("first copy",()=>!find("dialog") && pair("20","35") && bar());
    await input("Critical below","24",".battery-limits");
    await click("Apply cutoffs");
    await wait("independent edit",()=>pair("24","35") && barIs("255,35,35"));
    await review();
    await wait("reuse both and warn of overlap",()=>find("dialog").textContent.includes("6 / 64 layers · 2 / 16 signals") &&
      find("dialog").textContent.includes("may cover"));
    const target=find('dialog [aria-label="Visualization target"]');
    target.value="selection";
    target.dispatchEvent(new Event("change",{bubbles:true}));
    await click("Arrows","dialog");
    await click("Add group","dialog");
    await wait("two copies",()=>!find("dialog") && all(".layer-group").length===2 && pair("20","35") && arrows() && find(".indicator-bar.lit"));
    await browse();
    await click("Rename","dialog");
    await input("Visualization name","Commuting");
    await click("Rename","dialog");
    await wait("rename preset only",()=>find("dialog .reuse b")?.textContent==="Commuting" &&
      all(".group-title").every(b=>b.textContent.startsWith("Travel battery")));
    await click("Delete","dialog");
    await click("Confirm delete","dialog");
    await wait("delete preset",()=>!find("dialog .reuse") && find("dialog [role=status]")?.textContent.includes("deleted"));
    await press('dialog [aria-label="Close"]');
    await wait("copies survive deletion",()=>!find("dialog") && all(".layer-group").length===2 && arrows());
    await click("↶ Undo");
    await wait("undo second insertion alone",()=>all(".layer-group").length===1 && barIs("255,35,35"));
    await finish("passed");
  } catch { await finish(stage); }
})();
