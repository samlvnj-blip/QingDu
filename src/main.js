import { api, hasTauri } from "./shared/tauri.js";
import { Reader } from "./novel/reader.js";
import { isTextEntry, formatBytes, FONT_PRESETS, fontFamilyCss } from "./shared/util.js";
import { formatSmart, identityModel, toOrig, toDisp } from "./novel/logic.js";
import { initLibrarySettings } from "./library/settings.js";
import { initKomgaLibrary } from "./library/komga.js";
import { createComicViewer } from "./comic/viewer.js";

const $ = (id) => document.getElementById(id);
const el = {
  fileName: $("fileName"), fileMeta: $("fileMeta"), status: $("status"),
  openBtn: $("openBtn"), emptyOpenBtn: $("emptyOpenBtn"), closeBookBtn: $("closeBookBtn"),
  layoutBtn: $("layoutBtn"), layoutPanel: $("layoutPanel"), appearanceBtn: $("appearanceBtn"), appearancePanel: $("appearancePanel"), layoutMode: $("layoutMode"),
  lineHeight: $("lineHeight"), lineHeightValue: $("lineHeightValue"), paraGap: $("paraGap"),
  paraGapValue: $("paraGapValue"), indent: $("indent"), layoutNote: $("layoutNote"),
  adFilter: $("adFilter"), adWords: $("adWords"), saveAdWordsBtn: $("saveAdWordsBtn"),
  adFilterReviewBtn: $("adFilterReviewBtn"), adFilterList: $("adFilterList"),
  fontFamily: $("fontFamily"), fontCustom: $("fontCustom"), fontBold: $("fontBold"), theme: $("theme"),
  fontAvailability: $("fontAvailability"), importedFonts: $("importedFonts"), importFontBtn: $("importFontBtn"), deleteFontBtn: $("deleteFontBtn"),
  readingArea: $("readingArea"), historyBtn: $("historyBtn"),
  historyCount: $("historyCount"), underlineBtn: $("underlineBtn"), playBtn: $("playBtn"),
  fullscreenBtn: $("fullscreenBtn"), speed: $("speed"), speedValue: $("speedValue"),
  fontSize: $("fontSize"), fontSizeValue: $("fontSizeValue"),
  progressFill: $("progressFill"), progressText: $("progressText"), toast: $("toast"),
  overlay: $("historyOverlay"), historyList: $("historyList"), cacheHint: $("cacheHint"),
  libraryBrowse: $("libraryBrowseOverlay"), librarySearch: $("librarySearch"), libraryInfo: $("libraryServerInfo"),
  libraryList: $("libraryBrowseList"), libraryStatus: $("libraryBrowseStatus"), libraryLoadMore: $("libraryLoadMore"),
  closeHistoryBtn: $("closeHistoryBtn"), clearHistoryBtn: $("clearHistoryBtn"), clearCacheBtn: $("clearCacheBtn"),
  comicViewer: $("comicViewer"), comicControls: $("comicControls"), comicStage: $("comicStage"),
  comicPrefetch: $("comicPrefetch"),
  comicPlay: $("comicPlay"), comicPrev: $("comicPrev"), comicNext: $("comicNext"), comicInterval: $("comicInterval"),
  comicPrevChapter: $("comicPrevChapter"), comicNextChapter: $("comicNextChapter"), comicAutoNext: $("comicAutoNext"),
  comicChapterPrompt: $("comicChapterPrompt"), comicChapterText: $("comicChapterText"), comicChapterCancel: $("comicChapterCancel"), comicChapterPlay: $("comicChapterPlay"),
  comicIntervalValue: $("comicIntervalValue"), comicDirection: $("comicDirection"), comicCover: $("comicCover"), comicPageCount: $("comicPageCount"),
};

let settings = { speed: 30, fontSize: 20, underline: true, reopenLast: true, layoutMode: "smart", lineHeight: 2, paraGap: 0.6, indent: true,
  fontFamily: "song", fontCustom: "", fontBold: false, theme: "system", adFilter: true, adWords: [], adAllow: {}, comicIntervalMs: 3000, comicAutoNext: true };
let current = null; // 正在阅读的书（历史条目）；被用户从历史里删除后为 null，不再保存进度
let sourceText = "";
let displayModel = identityModel("");
let books = [];
let saveTimer = null;
let settingsTimer = null;
let toastTimer = null;
let importedFonts = [];
let fontLoadToken = 0;
let activeUserFace = null;
let comicViewer;

// ---------- 小工具 ----------

const errorText = (e) => (typeof e === "string" ? e : e?.message || String(e));
const setStatus = (t) => { el.status.textContent = t; };
function toast(message) {
  el.toast.textContent = message;
  el.toast.hidden = false;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => { el.toast.hidden = true; }, 3200);
}
function showError(e) {
  const m = errorText(e);
  toast(m);
  setStatus(m);
}

// ---------- 阅读器 ----------

const reader = new Reader($("readingArea"), $("content"), {
  onPosition: () => { updateProgress(); scheduleSave(); },
  onEnd: () => { setStatus("已经读到结尾 · 点击开始可从头再读"); flushProgress(); },
  onPlayState: (playing) => {
    el.playBtn.textContent = playing ? "Ⅱ 暂停滚动" : "▶ 开始滚动";
    el.playBtn.dataset.playing = String(playing);
    setStatus(playing ? "正在自动滚动 · 空格暂停" : "已暂停 · 空格继续");
    if (!playing) flushProgress();
  },
});

function updateProgress() {
  const pct = reader.progress() * 100;
  el.progressFill.style.width = `${pct.toFixed(1)}%`;
  el.progressText.textContent = `${Math.round(pct)}%`;
}

// ---------- 进度保存（节流 + 切书/暂停/隐藏时立即冲刷） ----------

function scheduleSave() {
  if (!current || saveTimer) return;
  saveTimer = setTimeout(() => { saveTimer = null; flushProgress(); }, 900);
}
async function flushProgress({ toastOnError = false } = {}) {
  if (saveTimer) { clearTimeout(saveTimer); saveTimer = null; }
  if (!current || !reader.loaded) return;
  try {
    await api.saveProgress(current.id, reader.progress(), toOrig(displayModel, reader.anchor()));
  } catch (e) {
    console.warn("保存阅读位置失败");
    const message = `阅读位置保存失败：${errorText(e)}`;
    setStatus(message);
    if (toastOnError) toast(message);
  }
}
comicViewer = createComicViewer({
  api, elements: el, reader, getSettings: () => settings, saveSettingsSoon,
  flushNovelProgress: flushProgress, clearNovelCurrent: () => { current = null; },
  setReopenLast, setStatus, showError, toast, errorText, refreshHistory,
});
document.addEventListener("visibilitychange", () => {
  if (document.visibilityState === "hidden") { if (comicViewer.isOpen()) comicViewer.onHidden(); else flushProgress(); }
  else comicViewer.onShown();
});
window.addEventListener("resize", () => comicViewer.onResize());
window.addEventListener("pagehide", () => { comicViewer.isOpen() ? comicViewer.flush() : flushProgress(); });

// ---------- 设置 ----------

function applySettings() {
  el.speed.value = String(settings.speed);
  el.speedValue.textContent = `${settings.speed} px/s`;
  el.fontSize.value = String(settings.fontSize);
  el.fontSizeValue.textContent = `${settings.fontSize} px`;
  reader.setSpeed(settings.speed);
  reader.setUnderline(settings.underline);
  reader.setFontSize(settings.fontSize);
  document.documentElement.style.setProperty("--line-height", String(settings.lineHeight));
  document.documentElement.style.setProperty("--para-gap", `${settings.paraGap}em`);
  document.documentElement.style.setProperty("--indent", settings.indent ? "2em" : "0");
  el.layoutMode.value = settings.layoutMode;
  el.lineHeight.value = String(settings.lineHeight);
  el.lineHeightValue.textContent = Number(settings.lineHeight).toFixed(1);
  el.paraGap.value = String(settings.paraGap);
  el.paraGapValue.textContent = `${Number(settings.paraGap).toFixed(1)} em`;
  el.indent.checked = settings.indent;
  el.fontFamily.value = settings.fontFamily;
  el.fontCustom.value = settings.fontCustom;
  el.fontCustom.hidden = settings.fontFamily !== "custom";
  el.fontBold.checked = settings.fontBold;
  el.theme.value = settings.theme;
  el.adFilter.checked = settings.adFilter;
  el.comicAutoNext.checked = settings.comicAutoNext !== false;
  el.adWords.value = settings.adWords.join("\n");
  applyTheme(settings.theme);
  applyFont(false);
  updateLayoutControls();
  renderAdFilterList();
  updateUnderlineButton();
}

function fontAvailable(family) {
  const canvas = document.createElement("canvas");
  const ctx = canvas.getContext("2d");
  const sample = "轻读 QingDu 123 中文字体";
  const measure = (font) => { ctx.font = font; return ctx.measureText(sample).width; };
  const mono = measure("32px monospace");
  if (measure(`32px ${family}, monospace`) !== mono) return true;
  const serif = measure("32px serif");
  return measure(`32px ${family}, serif`) !== serif;
}

function detectPresetFonts() {
  const states = {};
  for (const [id, family] of Object.entries(FONT_PRESETS)) {
    const candidates = family.replace(/,\s*(serif|sans-serif)\s*$/, "");
    const available = fontAvailable(candidates);
    states[id] = available;
    const option = el.fontFamily.querySelector(`#fontFamily > optgroup option[value="${id}"]`);
    option.disabled = !available;
    option.textContent = `${id === "song" ? "宋体" : id === "hei" ? "黑体" : id === "kai" ? "楷体" : "仿宋"}${available ? "" : "（本机未安装）"}`;
  }
  const custom = settings.fontCustom.replace(/[;{}\r\n]/g, "").slice(0, 60).trim();
  const quotedCustom = `"${custom.replace(/\\/g, "\\\\").replace(/"/g, "\\\"")}"`;
  el.fontAvailability.textContent = custom ? `自定义字体${fontAvailable(quotedCustom) ? "可用" : "未检测到"}` : "";
  window.__qingduFontAvailability = states;
}

async function refreshFonts() {
  try { importedFonts = await api.listFonts(); } catch { importedFonts = []; }
  el.importedFonts.replaceChildren();
  for (const font of importedFonts) {
    const option = document.createElement("option");
    option.value = `user:${font.id}`;
    option.textContent = `${font.name} (${font.ext})`;
    el.importedFonts.appendChild(option);
  }
  if (settings.fontFamily.startsWith("user:") && !importedFonts.some((f) => `user:${f.id}` === settings.fontFamily)) {
    settings.fontFamily = "song";
    await api.saveSettings(settings).catch(() => {});
  }
  el.fontFamily.value = settings.fontFamily;
  el.deleteFontBtn.hidden = !settings.fontFamily.startsWith("user:");
}

function applyTheme(theme) {
  if (theme === "light" || theme === "dark") document.documentElement.dataset.theme = theme;
  else document.documentElement.removeAttribute("data-theme");
  try { localStorage.setItem("qingdu-theme", theme); } catch {}
  if (hasTauri) api.setWindowTheme(theme === "system" ? null : theme).catch(() => console.warn("窗口主题设置失败"));
}

async function applyFont(preserveAnchor = true) {
  const token = ++fontLoadToken;
  if (activeUserFace) { document.fonts.delete(activeUserFace); activeUserFace = null; }
  const anchor = preserveAnchor && reader.loaded ? reader.anchor() : 0;
  const id = settings.fontFamily;
  let css = fontFamilyCss(id, settings.fontCustom);
  if (id.startsWith("user:")) {
    const fontId = id.slice(5);
    try {
      const bytes = await api.loadFont(fontId);
      if (token !== fontLoadToken) return;
      const data = bytes instanceof Uint8Array ? bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength) : bytes;
      const face = new FontFace(`QingDuUser-${fontId}`, data);
      await face.load();
      if (token !== fontLoadToken) return;
      document.fonts.add(face);
      activeUserFace = face;
      css = fontFamilyCss(id);
    } catch (e) {
      console.warn("用户字体加载失败");
      settings.fontFamily = "song";
      el.fontFamily.value = "song";
      css = FONT_PRESETS.song;
      toast("字体加载失败，已回落为宋体");
      saveSettingsSoon();
    }
  }
  document.documentElement.style.setProperty("--reader-font", css);
  document.documentElement.style.setProperty("--reader-weight", settings.fontBold ? "700" : "400");
  el.fontCustom.hidden = settings.fontFamily !== "custom";
  el.deleteFontBtn.hidden = !settings.fontFamily.startsWith("user:");
  if (reader.loaded) requestAnimationFrame(() => reader.restore(anchor));
}

async function selectFont() {
  settings.fontFamily = el.fontFamily.value;
  await applyFont();
  saveSettingsSoon();
}

function buildModel(bookId = current?.id) {
  displayModel = settings.layoutMode === "smart"
    ? formatSmart(sourceText, { adFilter: settings.adFilter, adWords: settings.adWords, adAllow: settings.adAllow?.[bookId] || [] })
    : identityModel(sourceText);
  renderAdFilterList();
  return displayModel;
}
function renderAdFilterList() {
  if (!el.adFilterReviewBtn) return;
  const ads = displayModel.filteredAds || [];
  el.adFilterReviewBtn.textContent = `已过滤 ${ads.length} 行广告`;
  el.adFilterReviewBtn.disabled = ads.length === 0;
  el.adFilterList.replaceChildren();
  for (const ad of ads.slice(0, 200)) {
    const row = document.createElement("div");
    row.className = "adFilterItem";
    const label = document.createElement("span");
    label.textContent = `第 ${ad.lineNumber} 行：${ad.text}`;
    const allow = document.createElement("button");
    allow.type = "button";
    allow.className = "btn";
    allow.textContent = "这不是广告";
    allow.addEventListener("click", () => allowAdLine(ad.text));
    row.append(label, allow);
    el.adFilterList.appendChild(row);
  }
}

function rebuildAtOriginalAnchor() {
  const sourceAnchor = toOrig(displayModel, reader.anchor());
  buildModel();
  if (reader.loaded) reader.load(displayModel, toDisp(displayModel, sourceAnchor));
  updateLayoutControls();
}

function parseAdWords() {
  const seen = new Set();
  settings.adWords = el.adWords.value.split(/\r?\n/).map((word) => word.trim())
    .filter((word) => word && Array.from(word).length <= 30 && !seen.has(word) && seen.add(word)).slice(0, 50);
  el.adWords.value = settings.adWords.join("\n");
  rebuildAtOriginalAnchor();
  saveSettingsSoon();
}

async function allowAdLine(line) {
  if (!current) return;
  const allowed = settings.adAllow[current.id] || [];
  if (allowed.includes(line)) return;
  if (allowed.length >= 200) { toast("这本书的广告白名单已达 200 行上限"); return; }
  settings.adAllow = { ...settings.adAllow, [current.id]: [...allowed, line] };
  rebuildAtOriginalAnchor();
  clearTimeout(settingsTimer);
  settingsTimer = null;
  try { settings = await api.saveSettings(settings); }
  catch (e) { showError(e); }
}
function updateLayoutControls() {
  const original = settings.layoutMode === "original";
  el.paraGap.disabled = original;
  el.indent.disabled = original;
  el.adFilter.disabled = original;
  if (current && settings.layoutMode === "smart") {
    el.layoutNote.textContent = displayModel.wrapWidth
      ? `已整理：检测到硬换行（每行约 ${displayModel.wrapWidth} 字宽）`
      : "已整理：未检测到硬换行";
  } else el.layoutNote.textContent = "";
}
function applyLayoutMode() {
  const originalAnchor = toOrig(displayModel, reader.anchor());
  settings.layoutMode = el.layoutMode.value === "original" ? "original" : "smart";
  buildModel();
  if (reader.loaded) reader.load(displayModel, toDisp(displayModel, originalAnchor));
  updateLayoutControls();
  saveSettingsSoon();
}
function applyIndent() {
  const originalAnchor = toOrig(displayModel, reader.anchor());
  settings.indent = el.indent.checked;
  buildModel();
  if (reader.loaded) reader.load(displayModel, toDisp(displayModel, originalAnchor));
  document.documentElement.style.setProperty("--indent", settings.indent ? "2em" : "0");
  updateLayoutControls();
  saveSettingsSoon();
}
function applyLayoutStyles() {
  const anchor = reader.loaded ? reader.anchor() : 0;
  document.documentElement.style.setProperty("--line-height", String(settings.lineHeight));
  document.documentElement.style.setProperty("--para-gap", `${settings.paraGap}em`);
  document.documentElement.style.setProperty("--indent", settings.indent ? "2em" : "0");
  if (reader.loaded) reader.restore(anchor);
  saveSettingsSoon();
}
function updateUnderlineButton() {
  el.underlineBtn.classList.toggle("underlineActive", settings.underline);
  el.underlineBtn.textContent = settings.underline ? "U̲ 关闭下划线" : "U̲ 全文下划线";
  el.underlineBtn.setAttribute("aria-pressed", String(settings.underline));
}
function saveSettingsSoon() {
  clearTimeout(settingsTimer);
  settingsTimer = setTimeout(async () => {
    try { await api.saveSettings(settings); } catch (e) { showError(e); }
  }, 300);
}

async function setReopenLast(value) {
  settings.reopenLast = value;
  clearTimeout(settingsTimer);
  settingsTimer = null;
  try { settings = await api.saveSettings(settings); }
  catch (e) {
    console.warn("保存启动恢复设置失败");
    toast(`启动恢复设置保存失败：${errorText(e)}`);
  }
}

el.speed.addEventListener("input", () => {
  settings.speed = Number(el.speed.value);
  el.speedValue.textContent = `${settings.speed} px/s`;
  reader.setSpeed(settings.speed); // 实时生效，自动滚动中也立刻按新速度走
  saveSettingsSoon();
});
el.fontSize.addEventListener("input", () => {
  settings.fontSize = Number(el.fontSize.value);
  el.fontSizeValue.textContent = `${settings.fontSize} px`;
  reader.setFontSize(settings.fontSize);
  saveSettingsSoon();
});
function closeSettingsPanels() {
  el.layoutPanel.hidden = true;
  el.appearancePanel.hidden = true;
  document.getElementById("libraryPanel").hidden = true;
  el.layoutBtn.setAttribute("aria-expanded", "false");
  el.appearanceBtn.setAttribute("aria-expanded", "false");
  document.getElementById("librarySettingsBtn").setAttribute("aria-expanded", "false");
}
const librarySettings = initLibrarySettings(closeSettingsPanels);
const komgaLibrary = initKomgaLibrary({onOpen:async(opened)=>{closeLibraryBrowse();await comicViewer.openOpened(opened);}});
let libraryStart=0, libraryTotal=0, libraryQuery=null, talebookServer=null, conversionTimer=null, conversionStarted=0, libraryLoading=false;
el.layoutBtn.addEventListener("click", () => {
  const open = el.layoutPanel.hidden;
  closeSettingsPanels();
  if (open) {
    el.layoutPanel.hidden = false;
    el.layoutBtn.setAttribute("aria-expanded", "true");
  }
});
el.appearanceBtn.addEventListener("click", () => {
  const open = el.appearancePanel.hidden;
  closeSettingsPanels();
  if (open) {
    el.appearancePanel.hidden = false;
    el.appearanceBtn.setAttribute("aria-expanded", "true");
    detectPresetFonts();
    refreshFonts();
  }
});

async function refreshTalebookServers(){
  const servers=await api.listServers(); talebookServer=servers.find(s=>s.kind==="talebook")||servers[0]||null;
  if(!talebookServer) throw "没有配置 TaleBook 服务器";
}
function closeLibraryBrowse(){el.libraryBrowse.hidden=true;document.getElementById("libraryBtn").setAttribute("aria-expanded","false");}
function setLibraryBrowseError(error){el.libraryInfo.textContent=errorText(error);el.libraryStatus.replaceChildren();const retry=document.createElement("button");retry.className="btn";retry.textContent="重试";retry.onclick=()=>loadLibraryPage(true);el.libraryStatus.append(retry);}
function isNetworkError(error){const message=errorText(error);return message.startsWith("连不上服务器")||message.startsWith("连接超时")||message.startsWith("网络错误:");}
function renderTalebookRows(items,append){
  if(!append)el.libraryList.replaceChildren();
  for(const b of items){const row=document.createElement("div");row.className=`libraryBookRow${b.status==="unsupported"?" unsupported":""}`;
    const open=document.createElement("button");open.className="historyOpen";open.type="button";open.disabled=b.status==="unsupported";
    const title=document.createElement("div");title.className="historyName";title.textContent=b.title;
    const detail=document.createElement("div");detail.className="historyDetail";detail.textContent=b.author||"作者未知";open.append(title,detail);
    const tags=document.createElement("div");tags.className="libraryTags";for(const f of b.formats||[]){const t=document.createElement("span");t.className="libraryTag";t.textContent=f;tags.append(t);}
    const status=document.createElement("span");status.className="libraryTag";status.textContent=b.status==="readable"?"可读":b.status==="convert"?"需转换":b.message||"暂不支持";tags.append(status);
    open.addEventListener("click",()=>openTalebookBook(b));row.append(open,tags);el.libraryList.append(row);
  }
}
async function loadLibraryPage(reset=false,autoPages=5){
  if(libraryLoading)return;
  if(reset){libraryStart=0;el.libraryList.replaceChildren();}
  libraryLoading=true;el.libraryInfo.textContent="正在读取书库…";el.libraryStatus.textContent="";
  let continueAuto=false;
  try{
    await refreshTalebookServers();let result;
    try{result=await api.talebookList(talebookServer.id,libraryQuery,libraryStart);}
    catch(error){if(!isNetworkError(error))throw error;el.libraryInfo.textContent="连接暂时失败，1.5 秒后重试…";await new Promise(resolve=>setTimeout(resolve,1500));result=await api.talebookList(talebookServer.id,libraryQuery,libraryStart);}
    libraryTotal=result.total;renderTalebookRows(result.books,libraryStart>0);libraryStart=result.nextStart;
    el.libraryInfo.textContent=`${result.title||result.serverName||"TaleBook"}${result.version?` ${result.version}`:""} · ${result.bookCount??result.total} 本 · ${result.user?`已登录为 ${result.user}`:"游客"}`;
    el.libraryLoadMore.hidden=libraryStart>=libraryTotal||result.books.length===0;
    continueAuto=autoPages>1&&!el.libraryLoadMore.hidden;
  }
  catch(e){setLibraryBrowseError(e);}
  finally{libraryLoading=false;}
  if(continueAuto){await new Promise(resolve=>requestAnimationFrame(resolve));if(el.libraryList.scrollHeight<=el.libraryList.clientHeight)await loadLibraryPage(false,autoPages-1);}
}
function selectLibraryTab(tab){const isKomga=tab==="komga";document.getElementById("talebookTab").setAttribute("aria-selected",String(!isKomga));document.getElementById("komgaTab").setAttribute("aria-selected",String(isKomga));document.getElementById("talebookLibraryPane").hidden=isKomga;document.getElementById("komgaLibraryPane").hidden=!isKomga;el.librarySearch.hidden=isKomga;try{localStorage.setItem("qingdu-library-tab",tab)}catch{};if(isKomga)komgaLibrary.open();else{libraryQuery=null;el.librarySearch.value="";loadLibraryPage(true);}}
document.getElementById("talebookTab").addEventListener("click",()=>selectLibraryTab("talebook"));
document.getElementById("komgaTab").addEventListener("click",()=>selectLibraryTab("komga"));
document.getElementById("libraryBtn").addEventListener("click",async()=>{closeSettingsPanels();el.libraryBrowse.hidden=false;document.getElementById("libraryBtn").setAttribute("aria-expanded","true");let tab="talebook";try{tab=localStorage.getItem("qingdu-library-tab")||"talebook"}catch{}selectLibraryTab(tab);});
document.getElementById("libraryBrowseClose").addEventListener("click",closeLibraryBrowse);
el.libraryBrowse.addEventListener("pointerdown",e=>{if(e.target===el.libraryBrowse)closeLibraryBrowse();});
document.getElementById("librarySettingsBtn").addEventListener("click",()=>{closeLibraryBrowse();document.getElementById("libraryBtn").setAttribute("aria-expanded","false");},true);
// The settings module exposes its panel toggle, keeping the existing server form intact.
el.librarySearch.addEventListener("keydown",e=>{if(e.key==="Enter"){e.preventDefault();libraryQuery=el.librarySearch.value.trim()||null;loadLibraryPage(true);}});
el.libraryLoadMore.addEventListener("click",()=>loadLibraryPage(false));
el.libraryList.addEventListener("scroll",()=>{if(el.libraryList.scrollTop+el.libraryList.clientHeight>=el.libraryList.scrollHeight-80&&!el.libraryLoadMore.hidden)el.libraryLoadMore.click();});
async function openTalebookBook(book){
  el.libraryStatus.textContent="正在下载…";
  try{const result=await api.talebookOpen(talebookServer.id,book.id);
    if(result.kind==="opened"){closeLibraryBrowse();await showOpened(result.opened);setStatus("TaleBook · 空格开始 / 暂停");return;}
    if(result.kind==="unsupported"){toast(result.message);return;}
    await confirmAndConvert(book,result.title,result.sourceFormat);
  }catch(e){const message=errorText(e);if(message.includes("连不上服务器")||message.includes("连接超时")){el.libraryInfo.textContent="需要连接 TaleBook 才能下载";el.libraryStatus.textContent=message;}else setLibraryBrowseError(e);}
}
async function confirmAndConvert(book,title,sourceFormat){
  const message=`《${title}》只有 ${sourceFormat} 格式。将在 TaleBook 服务器上为这本书生成一份 EPUB 文件(会占用书库磁盘空间,之后阅读都使用它)。`;
  if(!(await api.confirm(message,"转换并阅读","取消"))){el.libraryStatus.textContent="已取消转换";return;}
  try{await api.talebookConvert(talebookServer.id,book.id);conversionStarted=Date.now();el.libraryStatus.replaceChildren();
    const label=document.createElement("span");const update=()=>{label.textContent=`正在转换…已等待 ${Math.floor((Date.now()-conversionStarted)/1000)} 秒`;};update();
    const cancel=document.createElement("button");cancel.className="btn";cancel.textContent="取消等待";cancel.onclick=()=>{clearTimeout(conversionTimer);conversionTimer=null;el.libraryStatus.textContent="已取消等待；服务器转换仍会继续";console.info(`[QingDu TaleBook] conversion result=wait-cancelled duration_ms=${Date.now()-conversionStarted}`);};el.libraryStatus.append(label,cancel);
    const poll=async()=>{
      conversionTimer=null;
      try{
        const ready=await api.talebookPollEpub(talebookServer.id,book.id);
        if(Date.now()-conversionStarted>=300000){const elapsed=Date.now()-conversionStarted;console.info(`[QingDu TaleBook] conversion result=timeout duration_ms=${elapsed}`);showConversionFailure(book,title,sourceFormat,"转换超时(5 分钟),可稍后重试");return;}
        if(ready){console.info(`[QingDu TaleBook] conversion result=ready duration_ms=${Date.now()-conversionStarted}`);await openTalebookBook({...book,status:"readable"});return;}
      }catch{console.info(`[QingDu TaleBook] conversion result=network-error duration_ms=${Date.now()-conversionStarted}`);showConversionFailure(book,title,sourceFormat,"网络中断,可稍后重试");return;}
      update();conversionTimer=setTimeout(poll,3000);
    };
    conversionTimer=setTimeout(poll,3000);
  }catch(e){console.info("[QingDu TaleBook] conversion result=failed");showConversionFailure(book,title,sourceFormat,errorText(e));}
}
function showConversionFailure(book,title,sourceFormat,message){el.libraryStatus.replaceChildren();const label=document.createElement("span");label.textContent=message;const retry=document.createElement("button");retry.className="btn";retry.textContent="稍后重试";retry.onclick=()=>confirmAndConvert(book,title,sourceFormat);el.libraryStatus.append(label,retry);}
el.fontFamily.addEventListener("change", selectFont);
el.fontCustom.addEventListener("input", () => { settings.fontCustom = el.fontCustom.value; applyFont(); detectPresetFonts(); saveSettingsSoon(); });
el.fontBold.addEventListener("change", () => { settings.fontBold = el.fontBold.checked; applyFont(); saveSettingsSoon(); });
el.theme.addEventListener("change", () => { settings.theme = el.theme.value; applyTheme(settings.theme); saveSettingsSoon(); });
el.importFontBtn.addEventListener("click", async () => {
  try {
    const path = await api.pickFont();
    if (!path) return;
    const entry = await api.importFont(path);
    await refreshFonts();
    settings.fontFamily = `user:${entry.id}`;
    el.fontFamily.value = settings.fontFamily;
    await selectFont();
    toast(`已导入字体：${entry.name}`);
  } catch (e) { toast(errorText(e)); }
});
el.deleteFontBtn.addEventListener("click", async () => {
  const id = settings.fontFamily.slice(5);
  const entry = importedFonts.find((f) => f.id === id);
  if (!entry || !(await api.confirm(`删除已导入字体「${entry.name}」？`))) return;
  try {
    if (activeUserFace?.family === `QingDuUser-${id}`) { document.fonts.delete(activeUserFace); activeUserFace = null; }
    await api.removeFont(id);
    settings.fontFamily = "song";
    await refreshFonts();
    await applyFont();
    saveSettingsSoon();
  } catch (e) { showError(e); }
});
el.layoutMode.addEventListener("change", applyLayoutMode);
el.lineHeight.addEventListener("input", () => {
  settings.lineHeight = Number(el.lineHeight.value);
  el.lineHeightValue.textContent = settings.lineHeight.toFixed(1);
  applyLayoutStyles();
});
el.paraGap.addEventListener("input", () => {
  settings.paraGap = Number(el.paraGap.value);
  el.paraGapValue.textContent = `${settings.paraGap.toFixed(1)} em`;
  applyLayoutStyles();
});
el.indent.addEventListener("change", applyIndent);
el.adFilter.addEventListener("change", () => {
  settings.adFilter = el.adFilter.checked;
  rebuildAtOriginalAnchor();
  saveSettingsSoon();
});
el.adWords.addEventListener("blur", parseAdWords);
el.saveAdWordsBtn.addEventListener("click", parseAdWords);
el.adFilterReviewBtn.addEventListener("click", () => {
  const open = el.adFilterList.hidden;
  el.adFilterList.hidden = !open;
  el.adFilterReviewBtn.setAttribute("aria-expanded", String(open));
});
function toggleUnderline() {
  settings.underline = !settings.underline;
  reader.setUnderline(settings.underline);
  updateUnderlineButton();
  saveSettingsSoon();
}
el.underlineBtn.addEventListener("click", () => { toggleUnderline(); el.underlineBtn.blur(); });
el.playBtn.addEventListener("click", () => { reader.toggle(); el.playBtn.blur(); });
el.fullscreenBtn.addEventListener("click", async () => {
  try {
    const on = await api.toggleFullscreen();
    el.fullscreenBtn.textContent = on ? "退出全屏" : "⛶ 全屏";
  } catch (e) { showError(e); }
  el.fullscreenBtn.blur();
});

// ---------- 打开书籍 ----------

async function showOpened(opened, openedAt = null) {
  if(comicViewer.isOpen())await comicViewer.closeComic();
  await flushProgress(); // 先把上一本的位置存好
  sourceText = opened.text;
  buildModel(opened.book.id);
  reader.load(displayModel, toDisp(displayModel, opened.book.anchor || 0));
  current = opened.book;
  await setReopenLast(true);
  $("empty").hidden = true;
  el.closeBookBtn.hidden = false;
  const displayName=current.source==="talebook"&&current.author?`${current.name} · ${current.author}`:current.name;
  el.fileName.textContent = displayName;
  el.fileName.title = displayName;
  el.fileMeta.textContent =
    `${current.source==="talebook"?`TaleBook${current.author?` · ${current.author}`:""} · `:""}${formatBytes(current.sizeBytes)} · ${current.encoding}` + (opened.lossy ? " · 部分字符无法识别" : "");
  document.title = `${current.name} · 轻读`;
  el.playBtn.disabled = false;
  el.underlineBtn.disabled = false;
  updateProgress();
  updateLayoutControls();
  setStatus("已打开 · 空格开始 / 暂停 · 全文下划线可开关");
  await refreshHistory();
  if (openedAt !== null) {
    requestAnimationFrame(() => requestAnimationFrame(() => {
      const area = $("readingArea");
      const elapsed = performance.now() - openedAt;
      const canScroll = area.scrollHeight > area.clientHeight;
      console.info(`[QingDu perf] 选择文件→首屏已渲染${canScroll ? "且可滚动" : "（当前内容不足一屏）"}: ${elapsed.toFixed(1)} ms`);
      setStatus(`已打开 · 首屏 ${Math.round(elapsed)} ms · 空格开始 / 暂停`);
    }));
  }
}

async function closeBook() {
  if (comicViewer.isOpen()) { await comicViewer.closeComic(); return; }
  if (!reader.loaded) return;
  reader.pause();
  await flushProgress({ toastOnError: true });
  await setReopenLast(false);
  current = null;
  reader.clear();
  sourceText = "";
  displayModel = identityModel("");
  $("empty").hidden = false;
  el.closeBookBtn.hidden = true;
  el.fileName.textContent = "还没有打开文件";
  el.fileName.removeAttribute("title");
  el.fileMeta.textContent = "文件只在本机读取，不会上传";
  document.title = "轻读";
  el.playBtn.disabled = true;
  el.playBtn.textContent = "▶ 开始滚动";
  el.playBtn.dataset.playing = "false";
  el.underlineBtn.disabled = true;
  updateProgress();
  setStatus("空格：开始 / 暂停　　全文下划线：一键开关　　Ctrl/⌘ + O：打开文件");
  el.readingArea.focus();
}

el.closeBookBtn.addEventListener("click", closeBook);

async function openPath(path) {
  if (await api.detectFileKind(path) === "comic") { await comicViewer.openComic(path); return; }
  try {
    const openedAt = performance.now();
    setStatus("正在读取…");
    const opened = await api.openBookPath(path);
    await showOpened(opened, openedAt);
    if (opened.lossy) toast("文件里有无法识别的字符，已用 � 代替，可能是特殊编码");
  } catch (e) { showError(e); }
}

async function openPicker() {
  try {
    const path = await api.pickTxt();
    if (path) await openPath(path);
  } catch (e) { showError(e); }
}
async function openFromHistory(id) {
  try {
    const item=books.find(b=>b.id===id);
    if(item?.source==="komga"&&item.remote){closeHistory();el.libraryBrowse.hidden=false;document.getElementById("libraryBtn").setAttribute("aria-expanded","true");selectLibraryTab("komga");try{const opened=await api.komgaOpen(item.remote.serverId,item.remote.bookId);closeLibraryBrowse();await comicViewer.openOpened(opened);}catch(e){el.libraryInfo.textContent="需要连接 Komga";el.libraryStatus.textContent=errorText(e);}return;}
    if(item?.kind==="comic"&&item.path){closeHistory();await comicViewer.openComic(item.path);return;}
    const opened = await api.openBookCached(id);
    closeHistory();
    await showOpened(opened);
    setStatus("已恢复上次阅读位置");
  } catch (e) { showError(e); }
}
el.openBtn.addEventListener("click", openPicker);
el.emptyOpenBtn.addEventListener("click", openPicker);

// ---------- 历史记录 ----------

async function refreshHistory() {
  try { books = await api.listBooks(); } catch (e) { showError(e); books = []; }
  el.historyCount.textContent = String(books.length);
  if (!el.overlay.hidden) renderHistory();
}

const shortDate = (ms) =>
  new Date(ms || Date.now()).toLocaleDateString("zh-CN", { month: "numeric", day: "numeric" });

async function renderHistory() {
  el.historyList.replaceChildren();
  if (!books.length) {
    const p = document.createElement("p");
    p.className = "historyHint";
    p.textContent = "还没有历史记录。打开一本 TXT 后，这里就会显示。";
    el.historyList.appendChild(p);
  }
  for (const b of books) {
    const row = document.createElement("div");
    row.className = "historyItem";

    const open = document.createElement("button");
    open.type = "button";
    open.className = "historyOpen";
    const name = document.createElement("div");
    name.className = "historyName";
    name.textContent = (current?.id === b.id || comicViewer.current?.book.id === b.id ? "📖 " : "") + b.name;
    const detail = document.createElement("div");
    detail.className = "historyDetail";
    const pct = Math.round(Math.max(0, Math.min(1, Number(b.progress) || 0)) * 100);
    detail.textContent =
      `${b.kind==="comic"?(b.source==="komga"?"Komga 漫画":"漫画")+` · 第 ${(b.comic?.page||0)+1}/${b.comic?.pageCount||0} 页`:b.source==="talebook"?`TaleBook${b.author?` · ${b.author}`:""}`:"本地文件"} · ${pct}% · ${shortDate(b.lastOpened)}` + (b.available||b.source==="komga" ? "" : b.source==="talebook"?" · 缓存已清理,需连接书库重新下载":" · 需要重新选择文件");
    open.append(name, detail);
    open.title = b.source==="komga" ? "需要连接 Komga 后继续阅读" : b.available ? "继续阅读" : "缓存和原文件都找不到了，点击重新选择原文件";
    open.addEventListener("click", () => {
      if(b.source==="komga"&&b.remote){openFromHistory(b.id);return;}
      if (!b.available) {
        if(b.source==="talebook"&&b.remote){
          closeHistory();el.libraryBrowse.hidden=false;document.getElementById("libraryBtn").setAttribute("aria-expanded","true");
          refreshTalebookServers().then(()=>openTalebookBook({id:b.remote.bookId,title:b.name,status:"readable"})).catch(()=>{el.libraryInfo.textContent="需要连接 TaleBook 才能下载";});return;
        }
        closeHistory();
        toast("这本书的缓存和原文件都找不到了，请重新选择原文件（阅读位置会自动接上）");
        openPicker();
        return;
      }
      openFromHistory(b.id);
    });

    const del = document.createElement("button");
    del.type = "button";
    del.className = "historyDelete";
    del.textContent = "删除";
    del.title = `删除「${b.name}」的历史记录和阅读位置`;
    del.addEventListener("click", async () => {
      if (!(await api.confirm(`删除「${b.name}」的历史和阅读位置？`))) return;
      try {
        if (comicViewer.current?.book.id === b.id) await comicViewer.closeComic();
        if (current?.id === b.id) current = null; // 正文留在屏幕上，但不再保存为这本书的进度
        await api.removeBook(b.id);
        await refreshHistory();
        toast("历史记录已删除");
      } catch (e) { showError(e); }
    });
    row.append(open, del);
    el.historyList.appendChild(row);
  }
  el.clearHistoryBtn.disabled = !books.length;
  try {
    const bytes = await api.cacheBytes();
    el.cacheHint.textContent = `离线缓存 ${formatBytes(bytes)}`;
  } catch { el.cacheHint.textContent = ""; }
}

async function openHistory() {
  await flushProgress();
  await refreshHistory();
  el.overlay.hidden = false;
  renderHistory();
}
function closeHistory() { el.overlay.hidden = true; }
el.historyBtn.addEventListener("click", openHistory);
el.closeHistoryBtn.addEventListener("click", closeHistory);
el.overlay.addEventListener("pointerdown", (e) => { if (e.target === el.overlay) closeHistory(); });

el.clearHistoryBtn.addEventListener("click", async () => {
  if (!books.length) return;
  if (!(await api.confirm("确定清空全部阅读历史、阅读位置和离线缓存吗？这无法撤销。"))) return;
  try {
    if(comicViewer.isOpen())await comicViewer.closeComic();
    current = null;
    await api.clearHistory();
    await refreshHistory();
    toast("历史记录已清空");
  } catch (e) { showError(e); }
});
el.clearCacheBtn.addEventListener("click", async () => {
  const bytes = await api.cacheBytes().catch(() => 0);
  const ok = await api.confirm(
    `清理离线缓存（${formatBytes(bytes)}）？\n历史和阅读位置会保留；原文件还在原位置的书仍可打开，已被移动或删除的书需要重新选择文件。`,
  );
  if (!ok) return;
  try {
    const freed = await api.clearTextCache();
    await refreshHistory();
    toast(`已清理缓存 ${formatBytes(freed)}`);
  } catch (e) { showError(e); }
});

// ---------- 键盘 ----------

window.addEventListener("keydown", async (e) => {
  if (e.key === "Escape") {
    if(!el.libraryBrowse.hidden){closeLibraryBrowse();return;}
    if (!el.layoutPanel.hidden || !el.appearancePanel.hidden || librarySettings.isOpen()) { closeSettingsPanels(); return; }
    if (!el.overlay.hidden) { closeHistory(); return; }
    if (!reader.loaded && !comicViewer.isOpen()) return;
    try {
      if (!(await api.isFullscreen())) await closeBook();
    } catch { console.error("关闭本书失败"); }
    return;
  }
  const mod = e.metaKey || e.ctrlKey;
  if (mod && e.key.toLowerCase() === "o") { e.preventDefault(); openPicker(); return; }
  if (mod && e.shiftKey && e.key.toLowerCase() === "u") { e.preventDefault(); toggleUnderline(); return; }
  if (!el.overlay.hidden || !el.libraryBrowse.hidden) return;
  if (comicViewer.handleKey(e)) return;
  if (e.code === "Space" && !mod && !e.altKey && !e.shiftKey) {
    if (el.layoutPanel.contains(e.target) || el.appearancePanel.contains(e.target) || document.getElementById("libraryPanel").contains(e.target)) return;
    if (isTextEntry(e.target)) return; // 正在输入文字时不抢空格
    e.preventDefault(); // 同时阻止按钮被空格“点击”、页面被空格翻页
    if (!e.repeat) reader.toggle();
  }
});
window.addEventListener("keyup", (e) => {
  if (e.code === "Space" && !isTextEntry(e.target)) e.preventDefault();
});

// ---------- 启动 ----------

async function init() {
  if (!hasTauri) {
    setStatus("当前页面没有连接到轻读桌面后端，请使用轻读程序打开");
    return;
  }
  try {
    settings = { ...settings, ...(await api.getSettings()) };
    comicViewer.setInterval((settings.comicIntervalMs ?? 3000) / 1000);
    applySettings();
    await api.onFileDrop((ev) => {
      if (ev.type === "over") document.body.classList.add("dropzone");
      else document.body.classList.remove("dropzone");
      if (ev.type === "drop" && ev.paths[0]) openPath(ev.paths[0]);
    });
    if (hasTauri) {
      await api.onCloseRequested(() => comicViewer.isOpen() ? comicViewer.flush() : flushProgress());
    }
    await refreshHistory();
    const last = books.find((b) => b.available); // 列表按最近阅读排序
    if (settings.reopenLast && last) await openFromHistory(last.id);
  } catch (e) { showError(e); }
}

if (new URLSearchParams(location.search).has("test")) {
  window.__qingdu = { reader, flushProgress, get current() { return current; }, get currentComic() { return comicViewer.current; }, get comicController() { return comicViewer.controller; }, get model() { return displayModel; }, get sourceText() { return sourceText; }, originalAnchor: () => toOrig(displayModel, reader.anchor()) };
}
init();
