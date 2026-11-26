import { api, comicThumbUrl } from "../shared/tauri.js";

export function initKomgaLibrary({ onOpen }) {
  const $ = (id) => document.getElementById(id);
  const el = {
    select: $("komgaLibrarySelect"), list: $("komgaBrowseList"),
    info: $("komgaLibraryInfo"), status: $("komgaBrowseStatus"),
    more: $("komgaLoadMore"), back: $("komgaBackBtn"),
  };
  let server = null, libraries = [], libraryId = null, series = null;
  let page = 0, totalPages = 0, mode = "series", busy = false;
  const network = (e) => /连不上服务器|连接超时|网络错误/.test(typeof e === "string" ? e : e?.message || String(e));
  const message = (e) => typeof e === "string" ? e : e?.message || String(e);
  const nextFrame = () => new Promise((resolve) => requestAnimationFrame(resolve));

  async function retryFirstRequest(request) {
    try { return await request(); }
    catch (e) {
      if (!network(e)) throw e;
      el.info.textContent = "连接暂时失败，1.5 秒后重试…";
      await new Promise((resolve) => setTimeout(resolve, 1500));
      return request();
    }
  }

  function tile({ kind, id, name, detail, disabled = false, reason = "" }, click) {
    const button = document.createElement("button");
    button.type = "button"; button.className = "komgaTile"; button.disabled = disabled; button.title = reason;
    const image = document.createElement("img");
    image.alt = ""; image.loading = "lazy"; image.src = comicThumbUrl(server.id, kind, id);
    image.addEventListener("error", () => { image.removeAttribute("src"); image.alt = "封面暂不可用"; });
    const title = document.createElement("span"); title.className = "komgaTileName"; title.textContent = name;
    const subtitle = document.createElement("span"); subtitle.className = "komgaTileDetail";
    subtitle.textContent = disabled ? reason : detail;
    button.append(image, title, subtitle);
    if (!disabled) button.addEventListener("click", click);
    return button;
  }

  async function loadLibraries() {
    const servers = await api.listServers();
    server = servers.find((item) => item.kind === "komga");
    if (!server) throw "没有配置 Komga 服务器";
    libraries = await retryFirstRequest(() => api.komgaLibraries(server.id));
    el.select.replaceChildren(...libraries.map((item) => {
      const option = document.createElement("option"); option.value = item.id; option.textContent = item.name; return option;
    }));
    if (!libraries.length) { el.info.textContent = "Komga 中没有可用书库"; return; }
    libraryId = libraries[0].id;
    await loadSeries(true, true);
  }

  async function loadSeries(reset = false, retryNetwork = false, autoPages = 5) {
    if (!server || !libraryId || busy) return;
    busy = true; mode = "series"; series = null; el.back.hidden = true;
    if (reset) { page = 0; totalPages = 0; el.list.replaceChildren(); }
    el.status.textContent = "正在读取系列…";
    let continueAuto = false;
    try {
      const request = () => api.komgaSeries(server.id, libraryId, page);
      const result = retryNetwork ? await retryFirstRequest(request) : await request();
      if (reset) { totalPages = result.totalPages; el.list.replaceChildren(); }
      for (const item of result.items) {
        el.list.append(tile({ kind: "series", id: item.id, name: item.name, detail: `${item.booksCount} 本` }, () => {
          series = item; page = 0; loadBooks(true);
        }));
      }
      page++; totalPages = result.totalPages;
      el.more.hidden = page >= totalPages || result.items.length === 0;
      continueAuto = autoPages > 1 && !el.more.hidden;
      el.info.textContent = `${libraries.find((item) => item.id === libraryId)?.name || "Komga"} · 系列`;
      el.status.textContent = "";
    } catch (e) { el.status.textContent = message(e); }
    finally { busy = false; }
    if (continueAuto) {
      await nextFrame();
      if (el.list.scrollHeight <= el.list.clientHeight) await loadSeries(false, false, autoPages - 1);
    }
  }

  async function loadBooks(reset = false, autoPages = 5) {
    if (!server || !series || busy) return;
    busy = true; mode = "books"; el.back.hidden = false;
    if (reset) { page = 0; totalPages = 0; el.list.replaceChildren(); }
    el.status.textContent = "正在读取书籍…";
    let continueAuto = false;
    try {
      const result = await api.komgaBooks(server.id, series.id, page);
      for (const item of result.items) {
        const ready = item.status === "READY", supported = item.profile === "DIVINA";
        const disabled = !ready || !supported;
        const reason = !ready ? "Komga 还在分析这本书,请稍后再试" : !supported ? "暂不支持此类书(仅支持图片漫画)" : "";
        el.list.append(tile({ kind: "book", id: item.id, name: item.name,
          detail: `${item.pagesCount} 页 · ${item.status}`, disabled, reason }, async () => {
          el.status.textContent = "正在打开漫画…";
          try { await onOpen(await api.komgaOpen(server.id, item.id)); }
          catch (e) { el.status.textContent = message(e); }
        }));
      }
      page++; totalPages = result.totalPages;
      el.more.hidden = page >= totalPages || result.items.length === 0;
      continueAuto = autoPages > 1 && !el.more.hidden;
      el.info.textContent = `${series.name} · 书籍`; el.status.textContent = "";
    } catch (e) { el.status.textContent = message(e); }
    finally { busy = false; }
    if (continueAuto) {
      await nextFrame();
      if (el.list.scrollHeight <= el.list.clientHeight) await loadBooks(false, autoPages - 1);
    }
  }

  el.select.addEventListener("change", () => { libraryId = el.select.value; loadSeries(true); });
  el.more.addEventListener("click", () => mode === "series" ? loadSeries() : loadBooks());
  el.back.addEventListener("click", () => loadSeries(true));
  el.list.addEventListener("scroll", () => {
    if (el.list.scrollTop + el.list.clientHeight >= el.list.scrollHeight - 80 && !el.more.hidden) el.more.click();
  });

  return {
    open: async () => {
      el.info.textContent = "正在连接 Komga…";
      try { await loadLibraries(); } catch (e) { el.status.textContent = message(e); }
    },
    reset: () => {
      server = null; libraries = []; libraryId = null; series = null; page = 0;
      el.list.replaceChildren(); el.select.replaceChildren(); el.status.textContent = "";
    },
    reload: () => loadLibraries(),
  };
}
