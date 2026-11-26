// 对 Tauri 全局 API 的薄封装（tauri.conf.json 里 withGlobalTauri: true）。
// 前端不直接读写磁盘或访问网络；所有文件读取都由 Rust 命令按用户选择的路径完成。

const T = window.__TAURI__;

export const hasTauri = !!T;

export function comicPageUrl(session, index) {
  if (window.__QINGDU_FAKE_TAURI__) {
    return `data:image/png;base64,${window.__QINGDU_FAKE_TAURI__.comicImage}`;
  }
  return need().core.convertFileSrc(`${session}/${index}`, "qdimg");
}
export function comicThumbUrl(serverId, kind, id) {
  if (window.__QINGDU_FAKE_TAURI__) return `data:image/png;base64,${window.__QINGDU_FAKE_TAURI__.comicImage}`;
  return need().core.convertFileSrc(`t/${serverId}/${kind}/${id}`, "qdimg");
}

const need = () => {
  if (!T) throw "请在轻读桌面程序里使用（当前页面没有连接到 Tauri 后端）";
  return T;
};

export const api = {
  getSettings: () => need().core.invoke("get_settings"),
  saveSettings: (settings) => need().core.invoke("save_settings", { settings }),
  listBooks: () => need().core.invoke("list_books"),
  detectFileKind: (path) => need().core.invoke("detect_file_kind", { path }),
  openComic: (path) => need().core.invoke("open_comic", { path }),
  closeComic: (session) => need().core.invoke("close_comic", { session }),
  comicNeighbor: (path, direction) => need().core.invoke("comic_neighbor", { path, direction }),
  saveComicProgress: (id, page, direction, coverSingle) => need().core.invoke("save_comic_progress", { id, page, direction, coverSingle }),
  openBookPath: (path) => need().core.invoke("open_book_path", { path }),
  openBookCached: (id) => need().core.invoke("open_book_cached", { id }),
  saveProgress: (id, progress, anchor) =>
    need().core.invoke("save_progress", { id, progress, anchor }),
  removeBook: (id) => need().core.invoke("remove_book", { id }),
  clearHistory: () => need().core.invoke("clear_history"),
  clearTextCache: () => need().core.invoke("clear_text_cache"),
  cacheBytes: () => need().core.invoke("cache_bytes"),
  listFonts: () => need().core.invoke("list_fonts"),
  importFont: (path) => need().core.invoke("import_font", { path }),
  loadFont: (id) => need().core.invoke("load_font", { id }),
  removeFont: (id) => need().core.invoke("remove_font", { id }),
  listServers: () => need().core.invoke("list_servers"),
  saveServer: (input) => need().core.invoke("save_server", { input }),
  removeServer: (id) => need().core.invoke("remove_server", { id }),
  testServer: (id) => need().core.invoke("test_server", { id }),
  talebookList: (serverId, query, start) => need().core.invoke("talebook_list", { serverId, query, start }),
  talebookOpen: (serverId, bookId) => need().core.invoke("talebook_open", { serverId, bookId }),
  talebookConvert: (serverId, bookId) => need().core.invoke("talebook_convert", { serverId, bookId }),
  talebookPollEpub: (serverId, bookId) => need().core.invoke("talebook_poll_epub", { serverId, bookId }),
  komgaLibraries: (serverId) => need().core.invoke("komga_libraries", { serverId }),
  komgaSeries: (serverId, libraryId, page) => need().core.invoke("komga_series", { serverId, libraryId, page }),
  komgaBooks: (serverId, seriesId, page) => need().core.invoke("komga_books", { serverId, seriesId, page }),
  komgaOpen: (serverId, bookId) => need().core.invoke("komga_open", { serverId, bookId }),
  komgaNeighbor: (serverId, bookId, direction) => need().core.invoke("komga_neighbor", { serverId, bookId, direction }),
  async pickFont() {
    const r = await need().dialog.open({ multiple: false, directory: false,
      filters: [{ name: "字体文件", extensions: ["ttf", "otf", "woff", "woff2"] }] });
    return typeof r === "string" ? r : null;
  },
  async setWindowTheme(theme) { return need().window.getCurrentWindow().setTheme(theme); },

  /** 系统文件选择框，返回路径或 null。 */
  async pickTxt() {
    const r = await need().dialog.open({
      multiple: false,
      directory: false,
      filters: [{ name: "轻读支持的文件", extensions: ["txt", "text", "cbz", "zip", "cbr", "rar"] }],
    });
    return typeof r === "string" ? r : null;
  },

  /** 确认框。Tauri 的网页视图里 window.confirm 并不可靠，所以走系统对话框；非 Tauri 环境才回退。 */
  async confirm(message, okLabel = "确定", cancelLabel = "取消") {
    if (!T?.dialog?.confirm) return window.confirm(message);
    return T.dialog.confirm(message, { title: "轻读", kind: "warning", okLabel, cancelLabel });
  },

  async toggleFullscreen() {
    const w = need().window.getCurrentWindow();
    const next = !(await w.isFullscreen());
    await w.setFullscreen(next);
    return next;
  },

  isFullscreen: async () => need().window.getCurrentWindow().isFullscreen(),

  /** 在当前主窗口关闭前冲刷进度；Tauri handler 返回后负责销毁窗口。 */
  async onCloseRequested(handler) {
    return need().window.getCurrentWindow().onCloseRequested(async () => {
      try { await handler(); }
      catch { console.error("[QingDu] flush on close failed"); }
    });
  },

  /** 监听拖入窗口的文件。handler 收到 {type:'over'|'leave'|'drop', paths?:string[]} */
  async onFileDrop(handler) {
    return need().webview.getCurrentWebview().onDragDropEvent((e) => {
      const p = e.payload;
      if (p.type === "drop") handler({ type: "drop", paths: p.paths || [] });
      else if (p.type === "leave") handler({ type: "leave" });
      else handler({ type: "over" });
    });
  },
};
