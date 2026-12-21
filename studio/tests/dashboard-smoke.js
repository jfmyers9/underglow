// Injected into the installed fixture WebView. All edits and lighting changes
// go through the same controls and Tauri commands as an interactive session.
async function dashboardSmoke(pauseOnly) {
  const report = stage => window.__TAURI_INTERNALS__.invoke("smoke_presented", { keys: [stage] });
  const copyName = "System dashboard copy";
  async function wait(label, find) {
    const deadline = performance.now() + 10000;
    while (performance.now() < deadline) {
      const value = find();
      if (value) return value;
      await new Promise(resolve => setTimeout(resolve, 40));
    }
    const alert = document.querySelector(".banner[role=alert], dialog [role=alert]");
    throw Error(alert ? label + " · " + alert.textContent.trim() : label);
  }
  function buttons(label, scope = document) {
    return Array.from(scope.querySelectorAll("button"))
      .filter(button => button.offsetWidth && button.textContent.trim() === label);
  }
  async function click(label, selector = "body") {
    const button = await wait(label, () => {
      const scope = document.querySelector(selector);
      return scope && buttons(label, scope).find(b => !b.disabled && !b.closest("[inert]"));
    });
    button.scrollIntoView({ block: "nearest" });
    button.click();
  }
  const see = selector => wait(selector, () => document.querySelector(selector));
  const text = (selector, expected) =>
    wait(selector + " shows " + expected, () => document.querySelector(selector)?.textContent.trim() === expected);
  const setup = name =>
    wait(name, () => document.querySelector('[aria-label="Setup name"]')?.value === name);
  async function selectLayer(name) {
    const label = await wait(name, () => Array.from(document.querySelectorAll(".layers .layer button > span"))
      .find(span => span.firstChild?.textContent === name));
    label.closest("button").click();
  }
  async function fill(selector, value) {
    const input = await see(selector);
    input.focus();
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set.call(input, value);
    input.dispatchEvent(new Event("input", { bubbles: true }));
    input.blur();
  }

  try {
    if (pauseOnly) {
      await see(".connection.connected");
      await setup(copyName);
      await text(".toolbar .lighting", "Lighting active");
      await click("Pause lighting", ".toolbar");
      await text(".toolbar .lighting", "Lighting paused");
    } else {
      await see(".connection.offline");
      await click("Start engine", ".toolbar");
      await text(".toolbar .lighting", "Lighting paused");
      await click("New setup", ".toolbar");
      const starter = await wait("System dashboard starter", () =>
        Array.from(document.querySelectorAll("dialog[open] .starter b"))
          .find(label => label.textContent === "System dashboard"));
      starter.closest("button").click();
      await setup("System dashboard");
      await text(".toolbar .badge", "Unsaved");
      await wait("unsaved dashboard cannot resume", () => buttons("Resume lighting")[0]?.disabled);

      // Use a narrow RAM range so the live capture includes a full, nonblack
      // number row on hosts with different RAM loads or no battery.
      await selectLayer("RAM on 1–0");
      await text(".monitor .line b", "RAM usage");
      await fill('.inspector [aria-label="Maximum percentage"]', "1");
      await text(".monitor .scaled span", "Normalized · 0–1%");
      await text(".stage .count", "10 / 10 keys filled");

      await selectLayer("CPU on F1–F12");
      await text(".monitor .line b", "CPU usage");
      await click("Simulate", ".monitor");
      await click("50%", ".monitor");
      await wait("simulated F1–F6", () => {
        const lit = Array.from(document.querySelectorAll(".cap.lit[data-key]"), cap => cap.dataset.key)
          .filter(key => /^f\d+$/.test(key));
        return lit.join(",") === "f1,f2,f3,f4,f5,f6";
      });
      await click("Save setup", ".toolbar");
      (await see('dialog[open] input[type="checkbox"]')).click();
      await click("Save copy", "dialog[open]");
      await setup(copyName);
      await text(".toolbar .badge", "Saved");
      await see(".preview-banner");
      await text(".toolbar .action-hint", "Return all to Live to resume");
      if (buttons("Resume lighting").some(button => !button.disabled)) {
        throw Error("Resume is available while a signal is simulated");
      }
      await text(".toolbar .lighting", "Lighting paused");

      await click("Library", ".toolbar");
      const saved = await wait("saved dashboard in Library", () =>
        Array.from(document.querySelectorAll("dialog[open] .reuse"))
          .find(row => row.querySelector("b")?.textContent === copyName));
      buttons("Open", saved)[0].click();
      await wait("reopened dashboard with live inputs", () =>
        !document.querySelector("dialog[open], .preview-banner") &&
        document.querySelector('.monitor[data-simulated="false"] button[aria-pressed="true"]')?.textContent === "Live");
      await selectLayer("CPU on F1–F12");
      await text(".monitor .line b", "CPU usage");
      await wait("live CPU reading", () =>
        document.querySelector(".monitor output")?.textContent.endsWith("%"));
      await click("Resume lighting", ".toolbar");
      await see("dialog[open]");
      await report("before-resume");
      await click("Resume lighting", "dialog[open]");
      await text(".toolbar .lighting", "Lighting active");
    }
    await report("passed");
  } catch (error) {
    await report(String(error));
  }
}
