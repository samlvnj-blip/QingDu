import test from "node:test";
import assert from "node:assert/strict";
import {
  chunkText,
  chunkIndexForOffset,
  advanceScroll,
  MAX_FRAME_DT,
  formatSmart, identityModel, toOrig, toDisp,
} from "../src/novel/logic.js";
import { isTextEntry, formatBytes, fontFamilyCss, FONT_PRESETS } from "../src/shared/util.js";

const novel = (lines) =>
  Array.from({ length: lines }, (_, i) => `第${i + 1}段：气温骤降，“十米之内，皆我所有”。`).join("\n") + "\n";

test("chunkText 拼接后与原文逐字一致，且起点连续", () => {
  for (const text of ["", "a", "a\n", "\n\n\n", novel(1), novel(500), "没有换行的一整行".repeat(1000)]) {
    const chunks = chunkText(text, 200);
    assert.equal(chunks.map((c) => c.text).join(""), text);
    let next = 0;
    for (const c of chunks) {
      assert.equal(c.start, next);
      assert.ok(c.text.length > 0);
      next += c.text.length;
    }
  }
});

test("chunkText 块边界总在换行之后（不会把一行从中间切开）", () => {
  const chunks = chunkText(novel(400), 300);
  assert.ok(chunks.length > 5);
  for (const c of chunks.slice(0, -1)) assert.ok(c.text.endsWith("\n"));
});

test("chunkText 对超长单行不切断", () => {
  const line = "字".repeat(10000);
  const chunks = chunkText(line + "\n" + "尾", 300);
  assert.equal(chunks[0].text, line + "\n");
});

test("chunkText 处理含代理对的文本时按 UTF-16 下标计位置", () => {
  const text = "𠮷野家\n第二行\n";
  const chunks = chunkText(text, 3);
  assert.equal(chunks[0].text, "𠮷野家\n");
  assert.equal(chunks[1].start, "𠮷野家\n".length); // 𠮷 占两个码元
  assert.equal(chunks[1].start, 5);
});

test("chunkIndexForOffset：起点、中间、末尾、越界", () => {
  const starts = [0, 100, 250, 400];
  assert.equal(chunkIndexForOffset(starts, 0), 0);
  assert.equal(chunkIndexForOffset(starts, 99), 0);
  assert.equal(chunkIndexForOffset(starts, 100), 1);
  assert.equal(chunkIndexForOffset(starts, 399), 2);
  assert.equal(chunkIndexForOffset(starts, 400), 3);
  assert.equal(chunkIndexForOffset(starts, 10_000_000), 3);
  assert.equal(chunkIndexForOffset([], 5), 0);
  assert.equal(chunkIndexForOffset([0], 5), 0);
});

test("anchor → 块 → 偏移 的往返不丢位置", () => {
  const text = novel(2000);
  const chunks = chunkText(text);
  const starts = chunks.map((c) => c.start);
  for (const anchor of [0, 1, 2999, 3000, 12345, text.length - 1, text.length]) {
    const i = chunkIndexForOffset(starts, anchor);
    const c = chunks[i];
    assert.ok(c.start <= anchor);
    assert.ok(anchor <= c.start + c.text.length);
  }
});

test("advanceScroll 按速度匀速前进，且不超过末尾", () => {
  assert.equal(advanceScroll(0, 100, 0.05, 1000), 5);
  assert.equal(advanceScroll(990, 100, 0.05, 992), 992);
});

test("advanceScroll 的单帧步长有上限：休眠恢复不会跳一大段", () => {
  const jumped = advanceScroll(0, 100, 30 /* 休眠 30 秒后第一帧 */, 1e9);
  assert.equal(jumped, 100 * MAX_FRAME_DT);
  assert.equal(advanceScroll(10, 100, -5, 1e9), 10, "负时间差不倒退");
});

test("isTextEntry：文字输入框不被空格劫持，滑块和按钮不受影响", () => {
  const el = (tagName, attrs = {}, extra = {}) => ({
    tagName,
    getAttribute: (k) => attrs[k] ?? null,
    isContentEditable: false,
    ...extra,
  });
  assert.equal(isTextEntry(el("INPUT", { type: "text" })), true);
  assert.equal(isTextEntry(el("INPUT")), true);
  assert.equal(isTextEntry(el("INPUT", { type: "search" })), true);
  assert.equal(isTextEntry(el("TEXTAREA")), true);
  assert.equal(isTextEntry(el("DIV", {}, { isContentEditable: true })), true);
  assert.equal(isTextEntry(el("INPUT", { type: "range" })), false);
  assert.equal(isTextEntry(el("BUTTON")), false);
  assert.equal(isTextEntry(el("DIV")), false);
  assert.equal(isTextEntry(null), false);
});

test("formatBytes", () => {
  assert.equal(formatBytes(0), "0 B");
  assert.equal(formatBytes(1536), "1.5 KB");
  assert.equal(formatBytes(5 * 1024 * 1024), "5.00 MB");
});

test("formatSmart merges hard-wrapped prose but preserves paragraph boundaries", () => {
  const row = "天地之间".repeat(15);
  const hard = Array.from({ length: 6 }, (_, i) => `${row}\n${row}\n${row}${i === 5 ? "。" : ""}`).join("\n\n");
  const m = formatSmart(hard);
  assert.equal(m.text.split("\n").length, 6);
  assert.ok(m.wrapWidth >= 60);
  assert.equal(formatSmart("自然段一。\n\n自然段二。").text, "自然段一。\n自然段二。");
  assert.equal(formatSmart("普通短行\n接续短行").wrapWidth, 0);
});

test("formatSmart recognizes standalone headings and protects punctuation/indent", () => {
  const input = ["第一章 风起", "第123回", "楔子", "番外 新年", "正文甲。", "正文乙。", "  缩进段首", "后续"].join("\n");
  const m = formatSmart(input);
  for (const h of ["第一章 风起", "第123回", "楔子", "番外 新年"]) assert.ok(m.headings.has(m.text.indexOf(h)), h);
  assert.ok(m.text.includes("正文甲。\n正文乙。"));
  assert.ok(m.text.includes("缩进段首\n后续"));
  assert.equal(formatSmart(`前文第一章 后文\n${"长".repeat(31)}`).headings.size, 0);
});

test("formatSmart trims allowed line-edge whitespace and maps offsets monotonically", () => {
  const orig = "　 第一章 风起 \t\n天地之间仍然在路上天地之间仍然在路上天地之间\n仍然在路上。\n\n尾声 ";
  const m = formatSmart(orig);
  assert.equal(m.text.startsWith("第一章 风起\n"), true);
  let prev = -1;
  for (let d = 0; d <= m.text.length; d++) {
    const o = toOrig(m, d);
    assert.ok(o >= prev); prev = o;
    assert.equal(m.text[d] === undefined ? undefined : orig[toOrig(m, d)], m.text[d]);
  }
  prev = -1;
  for (let o = 0; o <= orig.length; o++) { const d = toDisp(m, o); assert.ok(d >= prev); prev = d; }
  const identity = identityModel(orig);
  for (const i of [0, 1, orig.length - 1, orig.length]) { assert.equal(toOrig(identity, i), i); assert.equal(toDisp(identity, i), i); }
});

test("fontFamilyCss returns exact preset chains and user family", () => {
  assert.equal(fontFamilyCss("song"), '"Songti SC", "STSong", "SimSun", "Noto Serif CJK SC", serif');
  assert.equal(fontFamilyCss("hei"), '"PingFang SC", "Hiragino Sans GB", "Microsoft YaHei", "Noto Sans CJK SC", sans-serif');
  assert.equal(fontFamilyCss("kai"), '"Kaiti SC", "STKaiti", "KaiTi", "BiauKai", serif');
  assert.equal(fontFamilyCss("fang"), '"STFangsong", "FangSong", "FangSong_GB2312", serif');
  assert.equal(fontFamilyCss("user:0123456789abcdef"), '"QingDuUser-0123456789abcdef", serif');
  assert.equal(fontFamilyCss("unknown"), FONT_PRESETS.song);
});

test("fontFamilyCss safely quotes custom names and falls back when empty", () => {
  assert.equal(fontFamilyCss("custom", 'A"B\\C;{D}\nE'), '"A\\"B\\\\CDE", serif');
  assert.equal(fontFamilyCss("custom", "  \n;{}  "), FONT_PRESETS.song);
});
