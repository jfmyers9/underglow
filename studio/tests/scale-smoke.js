// Runs only in the explicitly selected simulator smoke test. Exercise the real
// React controls and Tauri commands, with no live request or hardware access.
(async function () {
  let stage = "start";
  const finish = result => window.__TAURI_INTERNALS__.invoke("smoke_presented", {keys:[result]});
  async function wait(label, find) {
    stage = label;
    for (let attempt = 0; attempt < 100; attempt++) {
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
  const type = async (selector, value) => {
    const input = await see(selector);
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set.call(input, value);
    input.dispatchEvent(new Event("input", {bubbles:true}));
  };
  try {
    await see(".connection.connected");
    async function blank() {
      await click("New setup");
      (await see(".starters .starter:last-child")).click();
      await see(".empty");
    }
    // Start from an empty document. A single simulated CPU reading drives
    // both a custom background and a meter with its own fill palette.
    await blank();
    await click("＋ Add layer");
    await click("Color scale");
    await click("Add color scale");
    const rows = count => wait(count+" color stops",()=>document.querySelectorAll(".stop-row").length===count);
    const rgb = cap=>cap.style.getPropertyValue("--rgb").replace(/\s/g,"");
    const custom = (color,overlay=false)=>wait("custom scale "+color+" overlay "+overlay,()=>{
      const caps=Array.from(document.querySelectorAll(".cap[data-key]"));
      return caps.length===84 && caps.every(cap=>
        overlay && /^f[1-6]$/.test(cap.dataset.key) ? rgb(cap)!==color && cap.classList.contains("lit") : rgb(cap)===color);
    });
    await rows(2);
    await click("＋ Add stop");
    await rows(3);
    const mid='.stop-row input[aria-label="Stop 2 value"]';
    const middleColor='.stop-row input[aria-label="Stop 2 hex"]';
    const commit=async(selector,value)=>{
      const input=await see(selector);
      input.focus();
      await type(selector,value);
      input.dispatchEvent(new KeyboardEvent("keydown",{key:"Enter",bubbles:true}));
    };
    await commit(middleColor,"#123456");
    await wait("custom hex",()=>document.querySelector('[aria-label="Stop 2 color"]').value==="#123456");
    (await see('[aria-label="Simulate Stop 2"]')).click();
    await custom("18,52,86");
    await commit(mid,"100");
    await see('.stop-row input[aria-invalid="true"]');
    await custom("18,52,86");
    document.querySelector(mid).dispatchEvent(new KeyboardEvent("keydown",{key:"Escape",bubbles:true}));
    await wait("escape discards duplicate",()=>document.querySelector(mid).value==="50");
    await commit(mid,"49.125");
    await wait("exact stop",()=>document.querySelector('[aria-label="Stop 2 position"]').getAttribute("aria-valuenow")==="49.125");
    await click("↶ Undo");
    await custom("18,52,86");
    const handle=await see('[aria-label="Stop 2 position"]');
    handle.focus();
    handle.dispatchEvent(new KeyboardEvent("keydown",{key:"ArrowRight",bubbles:true}));
    await wait("keyboard move",()=>document.querySelector(mid).value==="51");
    await click("↶ Undo");
    await custom("18,52,86");
    await click("Convert to F1–F12 meter");
    await wait("converted meter",()=>document.querySelectorAll(".cap.lit").length===6);
    await click("↶ Undo");
    await rows(3);
    await custom("18,52,86");
    await click("Reverse");
    await wait("reverse",()=>document.querySelector('[aria-label="Stop 1 hex"]').value==="#F64F61");
    (await see('[aria-label="Remove Stop 2"]')).click();
    await rows(2);
    await click("↶ Undo");
    await rows(3);
    await custom("18,52,86");
    await wait("compact keyboard and inspector",()=>{
      const board=document.querySelector(".board").getBoundingClientRect();
      const panel=document.querySelector(".inspector");
      panel.scrollTop=panel.scrollHeight;
      return board.top>=0 && board.bottom<=innerHeight && panel.scrollWidth<=panel.clientWidth+1 &&
        panel.scrollTop>0 && panel.getBoundingClientRect().left>=board.right;
    });
    await click("＋ Add layer");
    const reuse=await wait("reuse CPU",()=>Array.from(document.querySelectorAll(".source-list button"))
      .find(b=>b.querySelector("em") && b.textContent.includes("CPU usage")));
    reuse.click();
    await see(".source-detail .monitor");
    await click("Add meter");
    await custom("18,52,86",true);
    (await see('[aria-label="Move layer down"]')).click();
    await custom("18,52,86");
    (await see(".layers .layer:first-child button")).click();
    await click("Move to bottom");
    await custom("18,52,86",true);
    await click("Save setup");
    await wait("review both layers",()=>document.querySelectorAll(".binding-review section").length===2);
    (await see('dialog input[type="checkbox"]')).click();
    await type(".copy-name input","Custom CPU scale");
    await click("Save copy");
    await wait("saved scale",()=>document.querySelector(".toolbar .badge")?.textContent==="Saved");
    await blank();
    await click("Library");
    (await wait("custom scale entry",()=>Array.from(document.querySelectorAll(".reuse"))
      .find(row=>row.querySelector("b")?.textContent==="Custom CPU scale"))).querySelector("button").click();
    await click("Discard and open");
    await wait("overrides not persisted",()=>!document.querySelector(".preview-banner") &&
      document.querySelectorAll(".layer").length===2);
    (await see(".layer:last-child button")).click();
    await rows(3);
    (await see('[aria-label="Simulate Stop 2"]')).click();
    await custom("18,52,86",true);
    await finish("passed");
  } catch { await finish(stage); }
})();
