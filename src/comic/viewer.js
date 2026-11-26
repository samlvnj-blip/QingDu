import { groups, groupOf } from "./pagination.js";
import { ComicController } from "./controller.js";
import { api as defaultApi, comicPageUrl } from "../shared/tauri.js";
import { isTextEntry } from "../shared/util.js";

export function keyAction(key, direction) {
  if (direction === "rtl") {
    if (key === "ArrowLeft") return "next";
    if (key === "ArrowRight") return "previous";
  } else {
    if (key === "ArrowRight") return "next";
    if (key === "ArrowLeft") return "previous";
  }
  return null;
}

const $ = (id) => document.getElementById(id);

export function createComicViewer({
  api = defaultApi, elements, reader, getSettings, saveSettingsSoon,
  flushNovelProgress, clearNovelCurrent, setReopenLast, setStatus,
  showError, toast, errorText, refreshHistory,
}) {
  let current = null;
  let controller = null;
  let readingScrollTop = 0;
  let renderGeneration = 0;
  let chapterLookupGeneration = 0;
  let chapterNeighbors = { next: null, previous: null };
  let chapterLookup = { next: "idle", previous: "idle" };
  let chapterFailure = "";

  async function flush() {
    if (!current) return;
    const c = current, group = c.groups[c.groupIndex];
    await api.saveComicProgress(c.book.id, group?.start || 0, c.direction, c.coverSingle);
  }
  async function lookupChapter(direction, force = false) {
    if (!current) return null;
    if (!force && chapterLookup[direction] === "loaded") return chapterNeighbors[direction];
    if (!force && chapterLookup[direction] === "loading") return null;
    const c = current, token = chapterLookupGeneration;
    chapterLookup[direction] = "loading";
    renderChapterControls();
    try {
      const remote = c.history?.remote;
      const neighbor = c.book.format === "komga" && remote
        ? await api.komgaNeighbor(remote.serverId, remote.bookId, direction === "next" ? "next" : "previous")
        : c.history?.path
          ? await api.comicNeighbor(c.history.path, direction === "next" ? "next" : "prev")
          : null;
      if (token !== chapterLookupGeneration || c !== current) return null;
      chapterNeighbors[direction] = neighbor;
      chapterLookup[direction] = "loaded";
      chapterFailure = "";
      if (direction === "next") controller?.setNextChapterAvailable(!!neighbor);
      renderChapterControls();
      return neighbor;
    } catch (error) {
      if (token === chapterLookupGeneration && c === current) {
        chapterNeighbors[direction] = null;
        chapterLookup[direction] = "loaded";
        chapterFailure = errorText(error);
        if (direction === "next") controller?.setNextChapterAvailable(false);
        renderChapterControls();
      }
      return null;
    }
  }
  function renderChapterControls() {
    if (!current) return;
    elements.comicPrevChapter.disabled = chapterLookup.previous !== "loaded" || !chapterNeighbors.previous;
    elements.comicNextChapter.disabled = chapterLookup.next !== "loaded" || !chapterNeighbors.next;
    const atEnd = !!controller && controller.index === current.groups.length - 1;
    const next = chapterNeighbors.next;
    elements.comicChapterPrompt.hidden = true;
    elements.comicChapterText.textContent = "";
    elements.comicChapterCancel.hidden = true;
    elements.comicChapterPlay.hidden = true;
    if (chapterFailure && atEnd) {
      elements.comicChapterPrompt.hidden = false;
      elements.comicChapterText.textContent = `下一话无法打开：${chapterFailure}`;
    } else if (next && controller?.state === "CHAPTER_END_WAITING") {
      elements.comicChapterPrompt.hidden = false;
      elements.comicChapterText.textContent = `即将播放下一话《${next.name}》· 空格取消`;
      elements.comicChapterCancel.hidden = false;
    } else if (!next && chapterLookup.next === "loading" && controller?.state === "CHAPTER_END_WAITING") {
      elements.comicChapterPrompt.hidden = false;
      elements.comicChapterText.textContent = "本话已读完 · 正在查找同系列下一话";
      elements.comicChapterCancel.hidden = false;
    } else if (next && atEnd && ["ENDED", "PAUSED"].includes(controller?.state)) {
      elements.comicChapterPrompt.hidden = false;
      elements.comicChapterText.textContent = `已读完 · 下一话《${next.name}》`;
      elements.comicChapterPlay.hidden = false;
    }
  }
  async function navigateChapter(direction, automatic = false) {
    const original = current;
    if (!original) return;
    const neighbor = chapterNeighbors[direction] ?? await lookupChapter(direction);
    if (!neighbor) {
      if (automatic && controller) {
        controller.cancel(); controller.state = "ENDED"; controller.onChange(controller);
        chapterFailure = "没有找到同系列下一话"; renderChapterControls();
      }
      return;
    }
    const inherited = { direction: original.direction, coverSingle: original.coverSingle };
    try {
      await flush();
      let opened;
      if (original.book.format === "komga" && original.history?.remote) {
        opened = await api.komgaOpen(original.history.remote.serverId, neighbor.bookId || neighbor.id);
      } else {
        opened = await api.openComic(neighbor.path);
      }
      if (opened.existingHistory === false && opened.history?.comic) {
        opened.history.comic.direction = inherited.direction;
        opened.history.comic.coverSingle = inherited.coverSingle;
      }
      if (automatic && opened.history?.comic) opened.history.comic.page = 0;
      await openOpened(opened);
      if (automatic) controller?.play();
    } catch (error) {
      if (current === original && controller) {
        controller.cancel(); controller.state = "ENDED"; controller.onChange(controller);
        chapterFailure = errorText(error); renderChapterControls();
        setStatus(`下一话无法打开：${chapterFailure}`);
      }
    }
  }
  function comicImageUrl(session, index) {
    if (window.__QINGDU_FAKE_TAURI__) {
      const fake = window.__QINGDU_FAKE_TAURI__;
      return `data:image/png;base64,${fake.comicImagesByIndex?.[index] || fake.comicImage}`;
    }
    return comicPageUrl(session, index);
  }
  function releaseSpread(spread) { for (const img of spread.querySelectorAll("img")) img.removeAttribute("src"); }
  function clearContainer(container, keep = null) {
    for (const child of [...container.children]) if (child !== keep) releaseSpread(child);
    container.replaceChildren(...(keep ? [keep] : []));
  }
  function fitSpread(spread) {
    if (!current || !spread) return;
    const availableWidth = elements.comicStage.clientWidth;
    const availableHeight = elements.comicStage.clientHeight - 32;
    if (availableWidth <= 0 || availableHeight <= 0) return;
    const images = [...spread.querySelectorAll("img:not([hidden])")];
    if (!images.length) return;
    const sizes = images.map((img) => {
      let width = Number(img.dataset.pageWidth) || img.naturalWidth;
      let height = Number(img.dataset.pageHeight) || img.naturalHeight;
      if (width <= 0 || height <= 0) { width = img.naturalWidth; height = img.naturalHeight; }
      return width > 0 && height > 0 ? { width, height, ratio: width / height } : { width: 1, height: 1, ratio: 1 };
    });
    const totalRatio = sizes.reduce((sum, size) => sum + size.ratio, 0);
    const sourceHeight = sizes.reduce((min, size) => Math.min(min, size.height), Number.POSITIVE_INFINITY);
    const height = Math.min(availableHeight, availableWidth / totalRatio, sourceHeight);
    if (!Number.isFinite(height) || height <= 0) return;
    spread.style.width = `${height * totalRatio}px`;
    spread.style.height = `${height}px`;
    images.forEach((img, index) => {
      img.style.width = `${height * sizes[index].ratio}px`;
      img.style.height = `${height}px`;
      img.style.maxWidth = "none";
      img.style.maxHeight = "none";
    });
  }
  function relayoutSpreads() {
    if (!current) return;
    elements.comicStage.querySelectorAll(".comicSpread").forEach(fitSpread);
    elements.comicPrefetch.querySelectorAll(".comicSpread").forEach(fitSpread);
  }
  function makeSpread(groupIndex) {
    const c = current, group = c.groups[groupIndex], spread = document.createElement("div");
    spread.className = "comicSpread"; spread.dataset.group = String(groupIndex);
    let indices = Array.from({ length: group.end - group.start + 1 }, (_, i) => group.start + i);
    if (c.direction === "rtl") indices.reverse();
    for (const i of indices) {
      const page = c.book.pages[i], img = document.createElement("img"); img.alt = page.name; img.draggable = false;
      if (page.broken) {
        const box = document.createElement("div"); box.className = "comicBroken";
        box.textContent = `页面无法读取：${page.name}（可重试）`; spread.append(box); continue;
      }
      img.src = comicImageUrl(c.session, i);
      img.dataset.pageIndex = String(i);
      img.dataset.pageWidth = String(page.width || 0);
      img.dataset.pageHeight = String(page.height || 0);
      img.addEventListener("load", () => fitSpread(spread));
      img.addEventListener("error", () => {
        img.dataset.loadFailed = "true"; img.hidden = true;
        const box = document.createElement("div"); box.className = "comicBroken";
        box.textContent = `页面无法读取：${page.name}（点击重试）`;
        box.addEventListener("click", () => {
          img.hidden = false; delete img.dataset.loadFailed;
          img.src = `${comicImageUrl(c.session, i)}?retry=${Date.now()}`; box.remove();
        });
        spread.append(box);
      });
      spread.append(img);
    }
    return spread;
  }
  async function preloadSpread(spread, tolerateFailure = false) {
    const results = await Promise.all([...spread.querySelectorAll("img")].map(async (img) => {
      try {
        if (img.dataset.loadFailed) throw new Error("image load failed");
        if (!img.complete) await new Promise((resolve, reject) => { img.onload = resolve; img.onerror = reject; });
        if (img.decode) await img.decode();
        return true;
      } catch { return false; }
    }));
    if (!tolerateFailure && results.some((ok) => !ok)) throw new Error("下一组漫画图片载入失败，可点击重试");
  }
  function prefetchNeighbors(center) {
    if (!current) return;
    const keep = new Set([center - 1, center + 1]);
    for (const spread of [...elements.comicPrefetch.children]) {
      if (!keep.has(Number(spread.dataset.group))) { releaseSpread(spread); spread.remove(); }
    }
    const next = center + 1;
    if (next < current.groups.length && !elements.comicPrefetch.querySelector(`[data-group="${next}"]`)) {
      const spread = makeSpread(next); elements.comicPrefetch.append(spread); preloadSpread(spread, true);
    }
  }
  function comicChanged(ctrl) {
    if (!current) return;
    current.groupIndex = ctrl.index;
    elements.comicPlay.textContent = ctrl.state === "WAITING" ? "Ⅱ 暂停自动翻页" : ctrl.state === "CHAPTER_END_WAITING" ? "Ⅱ 取消自动下一话" : ctrl.state === "ERROR" ? "↻ 重试" : "▶ 自动翻页";
    if (ctrl.state === "WAITING") setStatus("自动翻页中 · 空格暂停");
    else if (ctrl.state === "CHAPTER_END_WAITING") setStatus("本话已读完 · 正在准备下一话");
    else if (ctrl.state === "ENDED") setStatus("已经是最后一组 · 点击开始可从头再读");
    else if (ctrl.state === "ERROR") setStatus("下一组图片载入失败 · 点击重试");
    else if (ctrl.state === "PAUSED") setStatus("漫画已打开 · 空格开始 / 暂停翻页");
    const group = current.groups[ctrl.index], page = group?.start || 0;
    elements.comicPageCount.textContent = `第 ${page + 1}–${(group?.end ?? page) + 1} 页 / 共 ${current.book.pages.length} 页`;
    elements.progressFill.style.width = `${current.book.pages.length ? ((group?.end ?? page) + 1) / current.book.pages.length * 100 : 0}%`;
    elements.progressText.textContent = `${current.book.pages.length ? Math.round(((group?.end ?? page) + 1) / current.book.pages.length * 100) : 0}%`;
    if (ctrl.state !== "PRELOADING" && ctrl.state !== "ANIMATING") api.saveComicProgress(current.book.id, page, current.direction, current.coverSingle).catch(showError);
    if (ctrl.state !== "PRELOADING" && ctrl.state !== "ANIMATING" && ctrl.state !== "ERROR") prefetchNeighbors(ctrl.index);
    if (ctrl.index >= current.groups.length - 2) lookupChapter("next");
    renderChapterControls();
  }
  async function animate(direction, nextIndex = controller.index + 1) {
    if (!current || nextIndex < 0 || nextIndex >= current.groups.length) return;
    const token = ++renderGeneration;
    const next = elements.comicPrefetch.querySelector(`[data-group="${nextIndex}"]`) || makeSpread(nextIndex);
    next.style.position = "absolute"; next.style.inset = "0";
    next.style.transform = `translateX(${direction === "left" ? "100%" : "-100%"})`;
    elements.comicStage.append(next);
    try { await preloadSpread(next); fitSpread(next); }
    catch (e) { releaseSpread(next); next.remove(); throw e; }
    if (token !== renderGeneration) { releaseSpread(next); next.remove(); return; }
    const old = elements.comicStage.querySelector(`.comicSpread[data-group="${current?.groupIndex}"]`);
    const reduced = matchMedia("(prefers-reduced-motion: reduce)").matches, duration = reduced ? 150 : 600;
    if (old) {
      const out = reduced ? [{ opacity: 1 }, { opacity: 0 }] : [{ transform: "translateX(0)" }, { transform: `translateX(${direction === "left" ? "-100%" : "100%"})` }];
      const incoming = reduced ? [{ opacity: 0 }, { opacity: 1 }] : [{ transform: `translateX(${direction === "left" ? "100%" : "-100%"})` }, { transform: "translateX(0)" }];
      const a = old.animate(out, { duration, easing: "ease", fill: "forwards" });
      const b = next.animate(incoming, { duration, easing: "ease", fill: "forwards" });
      await Promise.all([a.finished, b.finished]);
      if (token !== renderGeneration) { releaseSpread(next); next.remove(); return; }
      a.cancel(); b.cancel(); old.remove(); old.removeAttribute("style"); elements.comicPrefetch.append(old);
    }
    next.style.position = ""; next.style.inset = ""; next.style.transform = "";
  }
  async function openComic(path) {
    try {
      setStatus("正在读取漫画压缩包…");
      const opened = await api.openComic(path); await openOpened(opened);
    } catch (e) { showError(e); }
  }
  async function openOpened(opened) {
    try {
      if (reader.loaded) await flushNovelProgress();
      if (current) await closeComic();
      readingScrollTop = elements.readingArea.scrollTop;
      elements.readingArea.scrollTop = 0;
      elements.readingArea.classList.add("comicOpen");
      reader.clear(); clearNovelCurrent();
      chapterLookupGeneration++;
      chapterNeighbors = { next: null, previous: null };
      chapterLookup = { next: "idle", previous: "idle" };
      chapterFailure = "";
      const saved = opened.history?.comic, coverSingle = saved?.coverSingle ?? true, direction = saved?.direction || "ltr";
      current = { ...opened, direction, coverSingle, groups: groups(opened.book.pages, { coverSingle }), groupIndex: 0 };
      await setReopenLast(true);
      const at = Math.max(0, groupOf(current.groups, saved?.page || 0));
      elements.comicCover.checked = coverSingle;
      elements.comicDirection.textContent = direction === "rtl" ? "日漫" : "从左往右";
      elements.comicDirection.setAttribute("aria-pressed", String(direction === "rtl"));
      elements.comicControls.hidden = false;
      elements.comicAutoNext.checked = getSettings().comicAutoNext !== false;
      elements.speed.closest(".speedBox").hidden = true; elements.fontSize.closest(".fontBox").hidden = true;
      elements.playBtn.hidden = true; elements.underlineBtn.hidden = true; elements.layoutBtn.hidden = true; elements.appearanceBtn.hidden = true;
      elements.comicViewer.hidden = false; $("empty").hidden = true; $("content").hidden = true;
      elements.closeBookBtn.hidden = false; elements.fileName.textContent = opened.book.name;
      elements.fileMeta.textContent = `漫画 · ${opened.book.format.toUpperCase()} · ${opened.book.pages.length} 页`;
      document.title = `${opened.book.name} · 轻读`;
      controller = new ComicController({
        interval: (getSettings().comicIntervalMs ?? 3000) / 1000,
        autoNext: getSettings().comicAutoNext !== false,
        nextChapterAvailable: null,
        animate,
        onChange: comicChanged,
        onNextChapter: () => navigateChapter("next", true),
      });
      controller.configure(current.groups.length, at, direction); current.groupIndex = at;
      clearContainer(elements.comicStage); clearContainer(elements.comicPrefetch);
      const spread = makeSpread(at); elements.comicStage.append(spread); await preloadSpread(spread, true); fitSpread(spread);
      comicChanged(controller); setStatus("漫画已打开 · 空格开始 / 暂停翻页");
      lookupChapter("previous"); lookupChapter("next"); await refreshHistory();
    } catch (e) { showError(e); }
  }
  async function closeComic() {
    if (!current) return;
    const c = current; renderGeneration++; elements.comicStage.getAnimations().forEach((a) => a.cancel());
    controller?.cancel(); controller = null; chapterLookupGeneration++;
    await api.saveComicProgress(c.book.id, c.groups[c.groupIndex]?.start || 0, c.direction, c.coverSingle)
      .catch((e) => toast(`阅读位置保存失败：${errorText(e)}`));
    await setReopenLast(false); await api.closeComic(c.session).catch(showError);
    current = null; clearContainer(elements.comicStage); clearContainer(elements.comicPrefetch);
    elements.comicViewer.hidden = true; elements.comicControls.hidden = true;
    elements.comicChapterPrompt.hidden = true;
    elements.speed.closest(".speedBox").hidden = false; elements.fontSize.closest(".fontBox").hidden = false;
    elements.playBtn.hidden = false; elements.underlineBtn.hidden = false; elements.layoutBtn.hidden = false; elements.appearanceBtn.hidden = false;
    elements.closeBookBtn.hidden = true; $("empty").hidden = false; $("content").hidden = true;
    elements.readingArea.classList.remove("comicOpen"); elements.readingArea.scrollTop = readingScrollTop;
    elements.fileName.textContent = "还没有打开文件"; elements.fileMeta.textContent = "文件只在本机读取，不会上传";
    document.title = "轻读"; elements.progressFill.style.width = "0%"; elements.progressText.textContent = "0%";
    setStatus("空格：开始 / 暂停　　Ctrl/⌘ + O：打开文件"); elements.readingArea.focus(); await refreshHistory();
  }
  function togglePlayback() {
    if (controller?.state === "WAITING" || controller?.state === "ANIMATING" || controller?.state === "PRELOADING" || controller?.state === "CHAPTER_END_WAITING") { controller.pause(); return; }
    if (controller?.state === "ERROR") { controller.next(false); return; }
    if (controller?.state === "ENDED") {
      current.groupIndex = 0; controller.configure(current.groups.length, 0, current.direction);
      clearContainer(elements.comicStage, makeSpread(0));
    }
    controller?.play();
  }
  function resetCurrentSpread() {
    if (!current) return;
    controller?.suspend(); renderGeneration++; elements.comicStage.getAnimations().forEach((a) => a.cancel());
    const keep = elements.comicStage.querySelector(`.comicSpread[data-group="${current.groupIndex}"]`);
    clearContainer(elements.comicStage, keep || makeSpread(current.groupIndex));
    clearContainer(elements.comicPrefetch); fitSpread(keep || elements.comicStage.querySelector(".comicSpread")); prefetchNeighbors(current.groupIndex);
  }
  function onHidden() {
    if (!current) return;
    controller?.suspend(); renderGeneration++; elements.comicStage.getAnimations().forEach((a) => a.cancel());
    const keep = elements.comicStage.querySelector(`.comicSpread[data-group="${current.groupIndex}"]`);
    clearContainer(elements.comicStage, keep || makeSpread(current.groupIndex)); clearContainer(elements.comicPrefetch);
    flush().catch(showError);
  }
  function onShown() { if (current) prefetchNeighbors(current.groupIndex); }
  function handleKey(e) {
    if (!current || e.metaKey || e.ctrlKey || e.altKey || isTextEntry(e.target)) return false;
    if (e.shiftKey) {
      const action = keyAction(e.key, current.direction);
      if (!action) return false;
      e.preventDefault();
      navigateChapter(action === "next" ? "next" : "previous");
      return true;
    }
    if (e.code === "Space") { e.preventDefault(); if (!e.repeat) togglePlayback(); return true; }
    const action = keyAction(e.key, current.direction);
    if (!action) return false;
    e.preventDefault(); action === "next" ? controller?.next(false) : controller?.previous(); return true;
  }
  elements.comicPlay.addEventListener("click", togglePlayback);
  elements.comicNext.addEventListener("click", () => controller?.next(false));
  elements.comicPrev.addEventListener("click", () => controller?.previous());
  elements.comicPrevChapter.addEventListener("click", () => navigateChapter("previous"));
  elements.comicNextChapter.addEventListener("click", () => navigateChapter("next"));
  elements.comicChapterCancel.addEventListener("click", () => controller?.pause());
  elements.comicChapterPlay.addEventListener("click", () => navigateChapter("next"));
  elements.comicAutoNext.addEventListener("change", () => {
    getSettings().comicAutoNext = elements.comicAutoNext.checked;
    controller?.setAutoNext(elements.comicAutoNext.checked);
    saveSettingsSoon(); renderChapterControls();
  });
  elements.comicInterval.addEventListener("input", () => {
    const settings = getSettings(), seconds = Number(elements.comicInterval.value);
    settings.comicIntervalMs = Math.round(seconds * 1000);
    elements.comicIntervalValue.textContent = `${seconds} 秒/组`;
    controller?.setInterval(seconds); saveSettingsSoon();
  });
  elements.comicDirection.addEventListener("click", () => {
    if (!current) return;
    controller.suspend(); renderGeneration++; elements.comicStage.getAnimations().forEach((a) => a.cancel());
    clearContainer(elements.comicPrefetch); current.direction = current.direction === "ltr" ? "rtl" : "ltr";
    controller.direction = current.direction; elements.comicDirection.textContent = current.direction === "rtl" ? "日漫" : "从左往右";
    elements.comicDirection.setAttribute("aria-pressed", String(current.direction === "rtl"));
    clearContainer(elements.comicStage, makeSpread(current.groupIndex)); prefetchNeighbors(current.groupIndex);
    flush().catch(showError);
  });
  elements.comicCover.addEventListener("change", () => {
    if (!current) return;
    renderGeneration++; elements.comicStage.getAnimations().forEach((a) => a.cancel()); clearContainer(elements.comicPrefetch);
    const c = current, page = c.groups[c.groupIndex]?.start || 0; c.coverSingle = elements.comicCover.checked;
    c.groups = groups(c.book.pages, { coverSingle: c.coverSingle });
    controller.configure(c.groups.length, Math.max(0, groupOf(c.groups, page)), c.direction);
    clearContainer(elements.comicStage, makeSpread(controller.index)); prefetchNeighbors(controller.index); flush().catch(showError);
  });
  const stageObserver = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(relayoutSpreads);
  stageObserver?.observe(elements.comicStage);
  return {
    openComic, openOpened, closeComic, isOpen: () => !!current, handleKey, flush,
    onHidden, onShown, onResize: resetCurrentSpread, get current() { return current; }, get controller() { return controller; },
    setInterval(value) { elements.comicInterval.value = String(value); elements.comicIntervalValue.textContent = `${value} 秒/组`; controller?.setInterval(value); },
    setAutoNext(value) { elements.comicAutoNext.checked = !!value; controller?.setAutoNext(value); },
  };
}
