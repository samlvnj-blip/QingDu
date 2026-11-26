import { chunkText, chunkIndexForOffset, advanceScroll } from "./logic.js";
import { clamp } from "../shared/util.js";

/**
 * 阅读视图：分块渲染长文本、按「字符偏移」定位、自动滚动。
 *
 * - 位置（anchor）= 显示文本里的 UTF-16 码元偏移，而不是像素。
 *   字号或窗口宽度变化后，用 anchor 重新定位，所以「读到哪」在排版变化后仍然成立。
 * - 文本被分成约 3000 字的块（总在换行之后切），每块 content-visibility:auto，
 *   视口之外的块浏览器不做布局，长篇 TXT 不会一次性卡住。
 */
export class Reader {
  /**
   * @param {HTMLElement} area  可滚动容器（position:relative）
   * @param {HTMLElement} article  正文容器
   * @param {{onPosition?:()=>void, onEnd?:()=>void, onPlayState?:(p:boolean)=>void}} hooks
   */
  constructor(area, article, hooks = {}) {
    this.area = area;
    this.article = article;
    this.hooks = hooks;
    this.text = "";
    this.chunks = [];
    this.starts = [];
    this.els = [];
    this.loaded = false;
    this.playing = false;
    this.speed = 30;
    this.pos = 0; // 自动滚动用的浮点位置：低速时不会被浏览器的整数像素取整吃掉
    this.lastSet = 0;
    this.prevTime = 0;
    this.lastAnchor = 0;
    this.resizing = false;
    this.resizeAnchor = null;
    this.resizeTimer = null;
    this.settleToken = 0;

    area.addEventListener("scroll", () => this._onScroll(), { passive: true });
    window.addEventListener("resize", () => this._onWindowResize());
    requestAnimationFrame(this._frame);
  }

  // ---------- 载入与定位 ----------

  load(model, anchor = 0) {
    this.pause();
    const smart = typeof model === "object" && model !== null;
    const text = smart ? model.text : model;
    this.text = text;
    const headingOffsets = smart ? [...model.headings] : [];
    let headingIndex = 0;
    this.chunks = chunkText(text).map((c) => {
      if (!smart) return c;
      while (headingIndex < headingOffsets.length && headingOffsets[headingIndex] < c.start) headingIndex++;
      const headings = [];
      while (headingIndex < headingOffsets.length && headingOffsets[headingIndex] < c.start + c.text.length) headings.push(headingOffsets[headingIndex++]);
      return { ...c, headings };
    });
    this.starts = this.chunks.map((c) => c.start);
    const frag = document.createDocumentFragment();
    for (const c of this.chunks) {
      const div = document.createElement("div");
      div.className = `chunk${smart ? " smart" : ""}`;
      if (smart) {
        let offset = c.start;
        const fragment = document.createDocumentFragment();
        const paragraphs = c.text.split("\n");
        if (paragraphs.at(-1) === "") paragraphs.pop();
        for (const paragraph of paragraphs) {
          const p = document.createElement("p");
          p.textContent = paragraph;
          if (c.headings.includes(offset)) p.classList.add("h");
          fragment.appendChild(p);
          offset += paragraph.length + 1;
        }
        div.appendChild(fragment);
      } else div.textContent = c.text;
      frag.appendChild(div);
    }
    this.article.replaceChildren(frag);
    this.els = Array.from(this.article.children);
    this.article.hidden = false;
    this.loaded = true;
    this.restore(anchor);
  }

  /** 清空当前书籍状态，保留 Reader 实例以便之后重新打开书。 */
  clear() {
    this.pause();
    ++this.settleToken;
    clearTimeout(this.restTimer);
    clearTimeout(this.resizeTimer);
    this.restTimer = null;
    this.resizeTimer = null;
    this.resizing = false;
    this.resizeAnchor = null;
    this.loaded = false;
    this.text = "";
    this.chunks = [];
    this.starts = [];
    this.els = [];
    this.lastAnchor = 0;
    this.pos = 0;
    this.article.replaceChildren();
    this.article.hidden = true;
    this.area.scrollTop = 0;
    this.lastSet = this.area.scrollTop;
  }

  /** 视口顶部所在的块下标（块的 offsetTop 单调递增，二分查找）。 */
  _firstVisibleIndex() {
    const st = this.area.scrollTop;
    let lo = 0;
    let hi = this.els.length - 1;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      const e = this.els[mid];
      if (e.offsetTop + e.offsetHeight <= st) lo = mid + 1;
      else hi = mid;
    }
    return lo;
  }

  /** 当前视口顶部对应的文本偏移。 */
  anchor() {
    if (!this.loaded || this.els.length === 0) return 0;
    const i = this._firstVisibleIndex();
    const e = this.els[i];
    const frac = clamp((this.area.scrollTop - e.offsetTop) / (e.offsetHeight || 1), 0, 1);
    const c = this.chunks[i];
    return c.start + Math.floor(frac * c.text.length);
  }

  /** 0..1。读到末尾（含正文后的留白区）为 1。 */
  progress() {
    if (!this.loaded || this.text.length === 0) return 0;
    return clamp(this.anchor() / this.text.length, 0, 1);
  }

  /** 滚动到某个文本偏移。多帧校正 content-visibility 块渲染前后的布局变化。 */
  restore(anchor) {
    if (!this.loaded) return;
    const token = ++this.settleToken;
    const target = () => {
      const i = chunkIndexForOffset(this.starts, anchor);
      const e = this.els[i];
      const c = this.chunks[i];
      const frac = clamp((anchor - c.start) / Math.max(1, c.text.length), 0, 1);
      return e.offsetTop + frac * e.offsetHeight;
    };
    this._setScroll(target());
    this.lastAnchor = anchor;
    let frames = 0;
    const settle = () => {
      if (token !== this.settleToken || frames++ > 6) return;
      const t = target();
      if (Math.abs(t - this.area.scrollTop) > 1.5) this._setScroll(t);
      requestAnimationFrame(settle);
    };
    requestAnimationFrame(settle);
  }

  _setScroll(v) {
    this.pos = v;
    this.area.scrollTop = v;
    this.lastSet = this.area.scrollTop;
  }

  _onScroll() {
    const st = this.area.scrollTop;
    // 与我们自己设置的位置相差明显 → 用户手动滚动了（滚轮/拖滚动条），同步内部位置
    if (Math.abs(st - this.lastSet) > 1.5) this.pos = st;
    this.lastSet = st;
    if (!this.resizing && this.loaded) this.lastAnchor = this.anchor();
    this.hooks.onPosition?.();
    // 滚动停下后同步最新的字符锚点。
    clearTimeout(this.restTimer);
    this.restTimer = setTimeout(() => {
      if (this.resizing || !this.loaded) return;
      this.lastAnchor = this.anchor();
    }, 150);
  }

  // ---------- 排版 ----------

  setUnderline(on) {
    this.article.classList.toggle("allUnderlined", !!on);
  }

  /** 改字号并保持阅读位置（按字符偏移，不是按滚动百分比）。 */
  setFontSize(px) {
    const keep = this.loaded ? this.anchor() : 0;
    document.documentElement.style.setProperty("--reader-font-size", `${px}px`);
    if (this.loaded) {
      this.restore(keep);
    }
  }

  _onWindowResize() {
    if (!this.loaded) return;
    // 锚点只在 resize 起始时取一次。缩放期间的 scroll/ResizeObserver 事件
    // 可能由布局变化自动产生，不能把它们当成用户的新阅读位置。
    if (!this.resizing) {
      this.resizing = true;
      // lastAnchor 在每个非缩放 scroll 事件同步更新；resize 事件发生时
      // DOM 可能已按新宽度重排，因此不能在这里重新计算 anchor()。
      this.resizeAnchor = this.lastAnchor;
    }
    clearTimeout(this.resizeTimer);
    this.resizeTimer = setTimeout(() => {
      const a = this.resizeAnchor ?? this.lastAnchor;
      this.resizing = false;
      this.resizeAnchor = null;
      this.restore(a);
    }, 120);
  }

  // ---------- 自动滚动 ----------

  setSpeed(pxPerSec) {
    this.speed = pxPerSec;
  }

  atEnd() {
    const last = this.els.at(-1);
    const lastRendered = !!last && last.getBoundingClientRect().height > 0;
    return lastRendered && this.area.scrollTop >= this.area.scrollHeight - this.area.clientHeight - 0.5;
  }

  play() {
    if (!this.loaded) return;
    if (this.atEnd()) this._setScroll(0);
    this.pos = this.area.scrollTop;
    this.lastSet = this.area.scrollTop;
    this.prevTime = 0;
    this._setPlaying(true);
  }

  pause() {
    if (!this.playing) return;
    this._setPlaying(false);
  }

  toggle() {
    if (this.playing) this.pause();
    else this.play();
  }

  _setPlaying(v) {
    this.playing = v;
    this.prevTime = 0;
    this.hooks.onPlayState?.(v);
  }

  _frame = (t) => {
    if (this.playing && this.loaded) {
      if (this.prevTime) {
        const max = this.area.scrollHeight - this.area.clientHeight;
        this.pos = advanceScroll(this.pos, this.speed, (t - this.prevTime) / 1000, max);
        this.area.scrollTop = this.pos;
        this.lastSet = this.area.scrollTop;
        if (this.pos >= max - 0.5 && this.atEnd()) {
          this.pos = max;
          this.area.scrollTop = max;
          this.lastSet = this.area.scrollTop;
          this._setPlaying(false);
          this.hooks.onEnd?.();
        }
      }
      this.prevTime = t;
    } else {
      this.prevTime = 0;
    }
    requestAnimationFrame(this._frame);
  };
}
