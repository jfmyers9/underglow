// Runs only in the explicitly selected simulator smoke test. Exercise the real
// React controls and Tauri commands, with no live request or hardware access.
(async function () {
  let stage = "start";
  const finish = result => window.__TAURI_INTERNALS__.invoke("smoke_presented", {keys:[result]});
  async function wait(label, find) {
    stage = label;
    const deadline = performance.now() + 7000;
    while (performance.now() < deadline) {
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
    for (const element of document.querySelectorAll(".api-work, .api-heading, .api-content, .api-confirm, .api-footer")) {
      if (element.scrollWidth > element.clientWidth + 1) {
        stage = "overflow " + element.className + " at " + text;
        throw Error();
      }
    }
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
    const source = async name => {
      await click("Sources");
      const button=await wait(name,()=>Array.from(document.querySelectorAll(".source-list button"))
        .find(b=>b.textContent.startsWith(name)));
      button.click();
      await see(".api-value");
    };
    const choose = async label => {
      const row=await wait(label,()=>Array.from(document.querySelectorAll(".api-value"))
        .find(r=>r.textContent.startsWith(label)));
      row.querySelector("button").click();
      await see(".native-fields");
    };
    const check = async (value,count) => {
      await wait("reading "+value,()=>document.querySelector(".field-monitor output")?.textContent===value);
      await wait("key fill "+count,()=>document.querySelector(".stage .count")?.textContent.startsWith(count+" keys filled"));
    };
    const pixels=async keys=>wait("keyboard "+keys.join(","),()=>{
      const lit=Array.from(document.querySelectorAll(".cap.lit[data-key]"),cap=>cap.dataset.key);
      return lit.length===keys.length && keys.every(k=>lit.includes(k));
    });
    const rows = count => wait(count+" color stops",()=>document.querySelectorAll(".stop-row").length===count);
    const wash = rgb => wait("all 84 mapped keycaps at "+rgb, () => {
      const caps = Array.from(document.querySelectorAll(".cap[data-key]"));
      return caps.length === 84 && caps.every(cap =>
        cap.style.getPropertyValue("--rgb").replace(/\s/g,"") === rgb);
    });
    await blank();
    await click("Sources");
    await click("+ Add web API");
    await see(".api-demo");
    const test = () => click("Test with example data");
    await test();
    await see(".api-tree");
    await wait("three weather selections", () => document.querySelectorAll(".api-tree input:checked").length === 3);
    await type('[aria-label="Search response"]', "humidity");
    await wait("filtered fields", () => document.querySelectorAll(".api-tree input:checked").length === 1);
    await type('[aria-label="Search response"]', "");
    await wait("selection retained", () => document.querySelectorAll(".api-tree input:checked").length === 3);
    await click("Review 3 fields →");
    await click("Save source");
    await see(".api-status[data-on=false]");
    await click("Enable live updates");
    await click("Allow live updates");
    await see(".api-status[data-on=true]");
    await choose("Temperature");
    await click("Color scale");
    await see('option[value="weather"]');
    await click("Add color scale");
    await rows(5);
    await wash("47,215,203");
    (await see('[aria-label="Simulate Stop 1"]')).click();
    await wash("50,100,245");
    await click("Return all to Live");
    await wash("47,215,203");
    await click("↶ Undo");
    await see(".empty");
    await source("Berlin weather");
    await choose("Temperature");
    await click("Add meter");
    await check("4.8 °C","4 / 12");
    const temperature=["f1","f2","f3","f4"];
    await pixels(temperature);
    // Conversion keeps the meter palette and selection until the user chooses whole.
    await click("Convert to color scale");
    await pixels(Array.from({length:12},(_,i)=>"f"+(i+1)));
    await click("Entire keyboard");
    await wash("88,207,200");
    await click("Simulate");
    await click("30 °C");
    await wash("255,118,75");
    await click("-10 °C");
    await wash("79,151,255");
    await click("Return all to Live");
    await wash("88,207,200");
    await click("Convert to F1–F12 meter");
    await check("4.8 °C","4 / 12");
    await pixels(temperature);
    await source("Berlin weather");
    await choose("Humidity");
    await click("Add meter");
    await check("95%","9 / 10");
    const humid=temperature.concat([..."123456789"]);
    await pixels(humid);
    await source("Berlin weather");
    await choose("Precipitation");
    await click("Add meter");
    await check("0 mm","0 / 4");
    await click("Simulate");
    await click("Try 1 mm");
    await check("1 mm","2 / 4");
    await pixels([...humid,"arrowup","arrowleft"]);
    await click("Return all to Live");
    await check("0 mm","0 / 4");
    await blank();
    await source("Berlin weather");
    await click("Disable live updates");
    await see(".api-status[data-on=false]");
    await click("Delete source");
    await click("Delete permanently");
    await see(".source-detail");
    await click("+ Add web API");
    await click("Custom API");
    await type('input[placeholder="Name your source"]', "Wind sensor");
    await type('input[placeholder="https://example.org/readings"]', "https://example.org/readings?region=land");
    await wait("pasted query", () => document.querySelector('[aria-label="Parameter value 1"]')?.value === "land");
    await test();
    const field = await see('input[aria-label="sensors › [1] › speed.m/s"]');
    stage = "response redaction";
    const tree = document.querySelector(".api-tree").textContent;
    if (/studio-canary-8|api_key|827365/.test(tree)) throw Error();
    field.click();
    await click("Review 1 field →");
    await wait("signed sample", () => document.querySelector(".api-value output")?.textContent.includes("-3.501"));
    await click("Save source");
    await see(".api-status[data-on=false]");
    await click("Enable live updates");
    await click("Allow live updates");
    await see(".api-status[data-on=true]");
    await choose("sensors");
    await type('.native-fields [aria-label="Minimum"]',"-5");
    await type('.native-fields [aria-label="Maximum"]',"0");
    await type('.native-fields [aria-label="Display unit"]',"m/s");
    await click("Add meter");
    await check("-3.501 m/s","3 / 12");
    const min=document.querySelector('.inspector [aria-label="Minimum"]');
    min.focus();
    await type('.inspector [aria-label="Minimum"]',"-7.002");
    min.blur();
    await check("-3.501 m/s","6 / 12");
    await click("↶ Undo");
    await check("-3.501 m/s","3 / 12");
    await blank();
    await source("Wind sensor");
    await click("Disable live updates");
    await see(".api-status[data-on=false]");
    await click("Delete source");
    await click("Delete permanently");
    await see(".source-detail");
    await click("+ Add web API");
    await test();
    await click("Review 3 fields →");
    await click("Save source");
    await click("Create weather dashboard");
    await pixels(humid);
    await wait("three private examples",()=>document.querySelector(".preview-banner")?.textContent.includes("3 signals"));
    await click("Save setup");
    await see(".binding-review .shared");
    await click("Save and select");
    await wait("saved weather",()=>document.querySelector(".toolbar .badge")?.textContent==="Saved");
    await click("Return all to Live");
    await source("Berlin weather");
    await click("Enable live updates");
    await click("Allow live updates");
    await see(".api-status[data-on=true]");
    (await see('dialog button[aria-label="Close"]')).click();
    await pixels(humid);
    await click("Save as…");
    await see(".binding-review section");
    await click("Save copy");
    await wait("saved weather copy",()=>document.querySelector('[aria-label="Setup name"]')?.value==="Weather dashboard copy");
    await blank();
    await click("Library");
    (await wait("saved weather entry",()=>Array.from(document.querySelectorAll(".reuse"))
      .find(row=>row.querySelector("b")?.textContent==="Weather dashboard"))).querySelector("button").click();
    await click("Discard and open");
    await pixels(humid);
    await source("Berlin weather");
    await wait("shared usage",()=>document.querySelector(".api-content")?.textContent.includes("Weather dashboard copy"));
    (await see('dialog button[aria-label="Close"]')).click();
    const temp=await wait("temperature signal",()=>Array.from(document.querySelectorAll(".signal-row")).find(b=>b.textContent.includes("Temperature")));
    temp.click();
    await click("Relink field");
    const selectOption=async (label,text)=>{
      const select=await wait(label,()=>Array.from(document.querySelectorAll(".api-note select"))
        .find(s=>s.parentElement.textContent.startsWith(label) && Array.from(s.options).some(o=>o.textContent.includes(text))));
      select.value=Array.from(select.options).find(o=>o.textContent.includes(text)).value;
      select.dispatchEvent(new Event("change",{bubbles:true}));
    };
    await selectOption("Replacement source","Berlin weather");
    await selectOption("Replacement field","relative_humidity_2m");
    await click("Confirm relink");
    await wait("repaired draft",()=>document.querySelector(".toolbar .badge")?.textContent==="Unsaved");
    (await see('dialog button[aria-label="Close"]')).click();
    await click("↶ Undo");
    await pixels(humid);
    await finish("passed");
  } catch { await finish(stage); }
})();
