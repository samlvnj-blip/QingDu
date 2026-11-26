// 与 DOM 无关的纯逻辑，便于用 `node --test` 直接测试。
import { clamp } from "../shared/util.js";

/** 每个渲染块的目标字符数。块边界总在换行之后，所以分块不会改变文字的视觉排布。 */
export const CHUNK_TARGET = 3000;

/** 自动滚动单帧最大时间步长（秒）：窗口休眠/卡顿恢复时不会突然跳一大段。 */
export const MAX_FRAME_DT = 0.08;

const trimChar = (c) => c === " " || c === "\t" || c === "\u00a0" || c === "\u3000";
const headingPatterns = [
  /^第[零一二三四五六七八九十百千万〇两\d]+[章回节卷集部篇](\s.*|[:\uFF1A].*|)$/,
  /^(序章|序言|楔子|引子|尾声|后记|番外.*|终章|完本感言)$/,
  /^(Chapter|CHAPTER)\s+\d+.*$/,
];
const STRONG_AD_KEYWORD = /本书由.{0,8}(?:整理|提供|首发|收集|制作)|(?:天才)?一秒记住|请记住(?:本书首发域名|本站)|最新章节(?:请|尽在|访问|百度|搜索)|手机用户请(?:访问|浏览|到)|本章未完[,，]?请点击下一页|关注公众号.{0,12}(?:领|福利|红包|回复|免费)/i;
const WEAK_AD_KEYWORD = /笔趣阁|顶点小说|免费小说|小说网|txt全集下载|txt下载|电子书下载|下载地址|书友群|qq群|加群|群号|无弹窗/gi;
const AD_KEYWORD_HINT = /[本一请最手免小说tT笔顶书qQ加群电下无弹注]/;
const AD_CUSTOM_GUARD = /(?:作者有话说|求月票|求推荐票)/;
const URL_PATTERN = /https?:\/\/[a-z0-9-]+(?:\.[a-z0-9-]+)*(?:[/?#][^\s<>，,。！？!?）】\]]*)?|www\.[a-z0-9-]+(?:\.[a-z0-9-]+)*|(?:[a-z0-9-]+\.)+(?:com|net|org|cc|cn|info|la|me|tw|co|vip|xyz|top)(?![a-z])/gi;

function isHeading(text) {
  return text.length <= 30 && headingPatterns.some((p) => p.test(text));
}

function urlRanges(text) {
  let normalized = "";
  const sourceStarts = [], sourceEnds = [];
  for (let i = 0; i < text.length;) {
    const cp = text.codePointAt(i);
    const ch = String.fromCodePoint(cp);
    const end = i + ch.length;
    if (!/\s/u.test(ch)) {
      const mapped = ch === "。" || ch === "．" || ch === "点" ? "." : ch;
      normalized += mapped;
      for (let j = 0; j < mapped.length; j++) { sourceStarts.push(i); sourceEnds.push(end); }
    }
    i = end;
  }
  const ranges = [];
  URL_PATTERN.lastIndex = 0;
  for (const match of normalized.matchAll(URL_PATTERN)) {
    const a = match.index;
    const b = a + match[0].length;
    if (a === undefined || b <= a) continue;
    let start = sourceStarts[a], end = sourceEnds[b - 1];
    const openToClose = { "(": ")", "（": "）", "【": "】", "[": "]" };
    const closeToOpen = { ")": "(", "）": "（", "】": "【", "]": "[" };
    if (openToClose[text[start - 1]] === text[end]) { start--; end++; }
    else if (closeToOpen[text[start - 1]] === text[end]) { start--; end++; }
    if (ranges.length && start <= ranges.at(-1)[1]) ranges.at(-1)[1] = Math.max(end, ranges.at(-1)[1]);
    else ranges.push([start, end]);
  }
  return ranges;
}

function onlyWhitespaceOrPunctuation(text) {
  return /^[\s\p{P}]*$/u.test(text);
}

function hasUrlHint(text) {
  return text.includes(":") || text.includes("/") || text.includes(".")
    || text.includes("。") || text.includes("．") || text.includes("点");
}

function isWrappedWeakKeyword(text, start, end) {
  return (text[start - 1] === "【" && text[end] === "】")
    || (text[start - 1] === "[" && text[end] === "]");
}

function adDecision(text, customWords) {
  const relativeUrls = hasUrlHint(text) ? urlRanges(text) : [];
  const shortLine = text.length <= 80;
  if (!shortLine) return { relativeUrls, wholeLineAd: false };

  const strongAd = AD_KEYWORD_HINT.test(text) && STRONG_AD_KEYWORD.test(text);
  const customAd = customWords.length > 0 && customWords.some((word) => text.includes(word));
  WEAK_AD_KEYWORD.lastIndex = 0;
  const weakMatches = AD_KEYWORD_HINT.test(text)
    ? [...text.matchAll(WEAK_AD_KEYWORD)].map((match) => [match.index, match.index + match[0].length])
    : [];
  const bracketedWeak = weakMatches.some(([start, end]) => isWrappedWeakKeyword(text, start, end));
  const multipleKeywords = weakMatches.some(([start, end], index) => weakMatches.some(([otherStart, otherEnd], otherIndex) =>
    otherIndex !== index && (end <= otherStart || otherEnd <= start)));
  const dialogue = /^[“「]/u.test(text);
  const weakAd = !dialogue && weakMatches.length > 0
    && (relativeUrls.length > 0 || /\d{5,}/.test(text) || multipleKeywords || bracketedWeak);
  return { relativeUrls, wholeLineAd: relativeUrls.length > 0 || strongAd || customAd || weakAd };
}

function lineWidth(s) {
  let width = 0;
  for (const c of s) {
    const cp = c.codePointAt(0);
    width += (cp >= 0x1100 && cp <= 0x11ff) || (cp >= 0x2e80 && cp <= 0xa4cf)
      || (cp >= 0xac00 && cp <= 0xd7af) || (cp >= 0xf900 && cp <= 0xfaff)
      || (cp >= 0xfe10 && cp <= 0xfe6f) || (cp >= 0xff01 && cp <= 0xff60)
      || (cp >= 0xffe0 && cp <= 0xffe6) || (cp >= 0x20000 && cp <= 0x3ffff) ? 2 : 1;
  }
  return width;
}

/** Identity display model for original layout; offsets remain UTF-16 code units. */
export function identityModel(text) {
  return { text, origLength: text.length, mode: "original", runs: { dispStart: Int32Array.from(text.length ? [0] : []), origStart: Int32Array.from(text.length ? [0] : []) }, headings: new Set(), wrapWidth: 0 };
}

/** Format hard-wrapped TXT for display without modifying source text or its anchors. */
export function formatSmart(orig, { adFilter = true, adWords = [], adAllow = [] } = {}) {
  const lines = [];
  const filteredAds = [];
  const allowLines = adAllow instanceof Set ? adAllow : new Set(adAllow);
  const customWords = adWords.filter((word) => typeof word === "string" && word.length > 0);
  const headingCache = new Map();
  const adDecisionCache = new Map();
  let lineNumber = 0;
  let start = 0;
  while (start < orig.length) {
    lineNumber++;
    const nl = orig.indexOf("\n", start);
    const end = nl < 0 ? orig.length : nl;
    let a = start, b = end;
    while (a < b && trimChar(orig[a])) a++;
    while (b > a && trimChar(orig[b - 1])) b--;
    const sourceText = orig.slice(a, b);
    let heading = headingCache.get(sourceText);
    if (heading === undefined) {
      heading = isHeading(sourceText);
      if (sourceText.length <= 80 && headingCache.size < 4096) headingCache.set(sourceText, heading);
    }
    let text = sourceText;
    let parts;
    if (adFilter && text && !heading) {
      let decision = adDecisionCache.get(text);
      if (decision === undefined) {
        decision = adDecision(text, customWords);
        if (text.length <= 160 && adDecisionCache.size < 4096) adDecisionCache.set(text, decision);
      }
      const urls = decision.relativeUrls.map(([x, y]) => [a + x, a + y]);
      const wholeLineAd = decision.wholeLineAd;
      if (wholeLineAd || urls.length) {
        const rawText = orig.slice(start, end);
        if (!AD_CUSTOM_GUARD.test(rawText) && !allowLines.has(rawText)) {
          filteredAds.push({ lineNumber, text: rawText });
          if (wholeLineAd) {
            text = "";
            parts = [];
          } else {
            parts = [];
            let cursor = a;
            for (const [urlStart, urlEnd] of urls) {
              if (urlStart > cursor) parts.push({ start: cursor, end: urlStart });
              cursor = Math.max(cursor, urlEnd);
            }
            if (cursor < b) parts.push({ start: cursor, end: b });
            const remaining = parts.map((part) => orig.slice(part.start, part.end)).join("");
            if (onlyWhitespaceOrPunctuation(remaining)) {
              text = "";
              parts = [];
            } else text = remaining;
          }
        }
      }
    }
    const line = { start: a, end: b, newline: nl, text, width: text ? lineWidth(text) : 0, heading,
      indent: /^[ ]{2,}|^\u3000/.test(orig.slice(start, end)) };
    if (parts !== undefined) line.parts = parts;
    lines.push(line);
    if (nl < 0) { start = orig.length; break; }
    start = nl + 1;
  }
  if (!orig.length) return { ...identityModel(orig), mode: "smart", filteredAds, runs: { dispStart: new Int32Array(), origStart: new Int32Array() } };

  const freq = new Map();
  let nonempty = 0;
  for (const l of lines) if (l.text) { nonempty++; if (l.width >= 40) freq.set(l.width, (freq.get(l.width) || 0) + 1); }
  let W = 0, best = 0;
  for (const [w, n] of freq) if (n > best || (n === best && w > W)) { W = w; best = n; }
  const near = W ? lines.filter((l) => l.text && l.width >= W - 2 && l.width <= W).length : 0;
  const wrapWidth = near >= nonempty * 0.3 ? W : 0;

  const paragraphs = [];
  for (let i = 0; i < lines.length;) {
    const first = lines[i];
    if (!first.text) { i++; continue; }
    const group = [first];
    let j = i;
    while (wrapWidth && j + 1 < lines.length) {
      const cur = lines[j], next = lines[j + 1];
      if (cur.heading || cur.width < wrapWidth - 2 || /[\u3002\uFF01\uFF1F…」』”)\uFF09】.!?]$/.test(cur.text) || next.heading || !next.text || next.indent) break;
      group.push(next); j++;
    }
    paragraphs.push({ lines: group, heading: first.heading });
    i = j + 1;
  }
  let text = "", runD = [], runO = [], lastEndD = -1, lastEndO = -1, headings = new Set();
  const append = (s, o) => {
    if (!s.length) return;
    const d = text.length;
    text += orig.slice(o, o + s.length);
    if (lastEndD !== d || lastEndO !== o) { runD.push(d); runO.push(o); }
    lastEndD = d + s.length; lastEndO = o + s.length;
  };
  for (let p = 0; p < paragraphs.length; p++) {
    const para = paragraphs[p];
    if (p) {
      const prev = paragraphs[p - 1].lines.at(-1);
      if (prev.newline >= 0) append("\n", prev.newline);
    }
    if (para.heading) headings.add(text.length);
    for (const l of para.lines) {
      if (l.parts !== undefined) for (const part of l.parts) append(orig.slice(part.start, part.end), part.start);
      else append(orig.slice(l.start, l.end), l.start);
    }
  }
  return { text, origLength: orig.length, mode: "smart", filteredAds, runs: { dispStart: Int32Array.from(runD), origStart: Int32Array.from(runO) }, headings, wrapWidth };
}

export function toOrig(model, offset) {
  const d = model.runs.dispStart, o = model.runs.origStart;
  if (!d.length) return model.origLength || 0;
  let lo = 0, hi = d.length;
  while (lo + 1 < hi) { const m = (lo + hi) >> 1; if (d[m] <= offset) lo = m; else hi = m; }
  const displayOffset = Math.max(0, Math.min(model.text.length, offset));
  if (displayOffset === model.text.length) return model.origLength ?? model.text.length;
  return o[lo] + Math.min(displayOffset - d[lo], (lo + 1 < d.length ? d[lo + 1] : model.text.length) - d[lo]);
}

export function toDisp(model, offset) {
  const d = model.runs.dispStart, o = model.runs.origStart;
  if (!d.length) return 0;
  const target = Math.max(0, offset);
  if (target < o[0]) return 0;
  let lo = 0, hi = o.length;
  while (lo < hi) { const m = (lo + hi) >> 1; if (o[m] <= target) lo = m + 1; else hi = m; }
  const i = Math.max(0, lo - 1);
  const len = (i + 1 < d.length ? d[i + 1] : model.text.length) - d[i];
  if (target < o[i] + len) return d[i] + target - o[i];
  return i + 1 < d.length ? d[i + 1] : model.text.length;
}

/**
 * 把全文切成块。每块以 "\n" 结尾（最后一块除外），拼接后与原文逐字一致。
 * 位置用 UTF-16 码元偏移（即 JS 字符串下标），与 Rust 端保存的 anchor 同一单位。
 * @returns {{start:number,text:string}[]}
 */
export function chunkText(text, target = CHUNK_TARGET) {
  const chunks = [];
  let start = 0;
  while (start < text.length) {
    let end = start;
    while (end < text.length && end - start < target) {
      const nl = text.indexOf("\n", end);
      end = nl === -1 ? text.length : nl + 1;
    }
    chunks.push({ start, text: text.slice(start, end) });
    start = end;
  }
  return chunks;
}

/** 在升序的块起点数组里找「起点 <= offset」的最后一块。 */
export function chunkIndexForOffset(starts, offset) {
  if (starts.length === 0) return 0;
  let lo = 0;
  let hi = starts.length - 1;
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1;
    if (starts[mid] <= offset) lo = mid;
    else hi = mid - 1;
  }
  return lo;
}

/** 自动滚动一帧后的位置。 */
export function advanceScroll(pos, speedPxPerSec, elapsedSec, maxPos) {
  const dt = clamp(elapsedSec, 0, MAX_FRAME_DT);
  return Math.min(maxPos, pos + speedPxPerSec * dt);
}
