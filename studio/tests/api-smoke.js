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
    field.click();
    await click("Review 1 field →");
    await wait("signed sample", () => document.querySelector(".api-value output")?.textContent.includes("-3.501"));
    await click("Save source");
    await see(".api-status[data-on=false]");
    await click("Delete source");
    await click("Delete permanently");
    await see(".source-detail");
    await finish("passed");
  } catch { await finish(stage); }
})();
