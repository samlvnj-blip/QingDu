import { api } from "../shared/tauri.js";

export function initLibrarySettings(closeOtherPanels) {
  const $ = (id) => document.getElementById(id);
  const el = {
    button: $("librarySettingsBtn"), panel: $("libraryPanel"), url: $("serverUrl"), login: $("serverLoginToggle"),
    username: $("serverUsername"), usernameLabel: $("serverUsernameLabel"), password: $("serverPassword"), passwordLabel: $("serverPasswordLabel"),
    save: $("saveServerBtn"), test: $("testServerBtn"), result: $("serverResult"),
  };
  let config = null;
  let komgaConfig=null;
  const k={url:$("komgaUrl"),mode:$("komgaAuthMode"),username:$("komgaUsername"),usernameLabel:$("komgaUsernameLabel"),secret:$("komgaSecret"),secretLabel:$("komgaSecretLabel"),save:$("komgaSaveBtn"),test:$("komgaTestBtn"),result:$("komgaResult")};
  function setLoginFields() {
    const visible=el.login.checked;
    for (const node of [el.username,el.usernameLabel,el.password,el.passwordLabel]) node.hidden=!visible;
    if (!visible) { el.username.value=""; el.password.value=""; }
  }
  async function refresh() {
    const servers=await api.listServers();
    config=servers.find((s)=>s.kind==="talebook") || null;
    if (config) {
      el.url.value=config.baseUrl;
      el.login.checked=!!config.username;
      el.username.value=config.username || "";
      el.password.value="";
      el.password.placeholder=config.hasPassword ? "已保存,留空则不修改" : "";
    }
    komgaConfig=servers.find((s)=>s.kind==="komga")||null;
    if(komgaConfig){k.url.value=komgaConfig.baseUrl;k.mode.value=komgaConfig.authMode||"basic";k.username.value=komgaConfig.username||"";k.secret.value="";k.secret.placeholder=komgaConfig.hasPassword?"已保存,留空则不修改":"";}
    setKomgaFields();
    setLoginFields();
  }
  function setKomgaFields(){const basic=k.mode.value==="basic";k.username.hidden=!basic;k.usernameLabel.hidden=!basic;k.secretLabel.textContent=basic?"密码":"API Key";k.secret.setAttribute("aria-label",basic?"Komga 密码":"Komga API Key");}
  // Keep the old ID to detect a URL change before replacing config.
  async function saveConfig() {
    const oldId=config?.id;
    const username=el.login.checked ? el.username.value.trim() || null : null;
    const saved=await api.saveServer({id:oldId || null,kind:"talebook",name:"TaleBook",baseUrl:el.url.value,username,password:el.password.value});
    const changed=!!oldId && oldId!==saved.id;
    config=saved; el.password.value="";
    el.password.placeholder=saved.hasPassword ? "已保存,留空则不修改" : "";
    el.result.textContent=changed ? "地址已修改,请重新输入密码" : "已保存";
    el.result.className="serverResult success";
    await refresh(); return config;
  }
  async function saveKomga(){const oldId=komgaConfig?.id,mode=k.mode.value,username=mode==="basic"?k.username.value.trim()||null:null;const saved=await api.saveServer({id:oldId||null,kind:"komga",name:"Komga",baseUrl:k.url.value,username,authMode:mode,password:k.secret.value});komgaConfig=saved;k.secret.value="";k.secret.placeholder=saved.hasPassword?"已保存,留空则不修改":"";k.result.textContent="已保存";k.result.className="serverResult success";await refresh();return komgaConfig;}
  async function open(){
    const opening=el.panel.hidden;
    closeOtherPanels();
    if(opening){el.panel.hidden=false;el.button.setAttribute("aria-expanded","true");try{await refresh();}catch(e){el.result.textContent=String(e);el.result.className="serverResult failure";}}
  }
  el.button.addEventListener("click",()=>{if(el.panel.hidden)open();else{el.panel.hidden=true;el.button.setAttribute("aria-expanded","false");}});
  el.login.addEventListener("change",setLoginFields);
  el.save.addEventListener("click",async()=>{try{await saveConfig();}catch(e){el.result.textContent=String(e);el.result.className="serverResult failure";}});
  el.test.addEventListener("click",async()=>{
    el.test.disabled=true;el.result.textContent="正在测试连接…";el.result.className="serverResult";
    try { const saved=await saveConfig(); const result=await api.testServer(saved.id);el.result.textContent=result.message;el.result.className=`serverResult ${result.ok?"success":"failure"}`; }
    catch(e){el.result.textContent=String(e);el.result.className="serverResult failure";}
    finally{el.test.disabled=false;}
  });
  k.mode.addEventListener("change",setKomgaFields);
  k.save.addEventListener("click",async()=>{try{await saveKomga()}catch(e){k.result.textContent=String(e);k.result.className="serverResult failure";}});
  k.test.addEventListener("click",async()=>{k.test.disabled=true;k.result.textContent="正在测试连接…";k.result.className="serverResult";try{const s=await saveKomga();const result=await api.testServer(s.id);k.result.textContent=result.message;k.result.className=`serverResult ${result.ok?"success":"failure"}`;}catch(e){k.result.textContent=String(e);k.result.className="serverResult failure"}finally{k.test.disabled=false}});
  return { isOpen:()=>!el.panel.hidden, open, close:()=>{el.panel.hidden=true;el.button.setAttribute("aria-expanded","false");}, refresh };
}
