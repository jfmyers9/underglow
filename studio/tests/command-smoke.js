// Simulator only. Exercise compact Studio with a private, paused fixture engine.
(async () => {
  let stage="start";
  const finish=result=>window.__TAURI_INTERNALS__.invoke("smoke_presented",{keys:[result]});
  const find=selector=>document.querySelector(selector);
  async function wait(label,check){
    stage=label;
    for(let i=0;i<150;i++){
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
    await click("Sources");
    await click("+ Add command");
    await click("Try example data");
    await wait("disk example",()=>find(".command-work .api-tree")?.textContent.includes("44%"));
    await click("Run once");
    const available=await wait("available",()=>find(".command-work .api-row:nth-child(2) input"));
    available.click();
    await click("Save source");
    await click("Allow live runs");
    await click("Show readings");
    await wait("both readings",()=>find(".command-work .api-card")?.textContent.includes("507.355 GiB")&&find(".command-work .api-card")?.textContent.includes("44%"));
    await click("Stop live runs");
    await wait("stopped",()=>find(".command-work .api-status")?.textContent==="Runs off");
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
    await finish("passed");
  }catch{
    await finish(stage+" "+(find(".command-work .invalid")?.textContent??""));
  }
})();
