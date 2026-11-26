import test from "node:test";
import assert from "node:assert/strict";
import { formatSmart, identityModel, toDisp, toOrig } from "../src/novel/logic.js";

const row = "天地".repeat(15);

test("hard-wrapped prose becomes six paragraphs and reports detected width", () => {
  const source = Array.from({ length: 6 }, (_, i) => `${row}\n${row}\n${row}${i === 5 ? "。" : ""}`).join("\n\n");
  const model = formatSmart(source);
  assert.equal(model.text.split("\n").length, 6);
  assert.ok(model.wrapWidth >= 58 && model.wrapWidth <= 62);
});

test("natural blank-line paragraphs remain separate and short rows do not merge", () => {
  assert.equal(formatSmart("甲段。\n\n乙段。\n").text, "甲段。\n乙段。");
  const model = formatSmart("短行一\n短行二");
  assert.equal(model.wrapWidth, 0);
  assert.equal(model.text, "短行一\n短行二");
});

test("sentence punctuation, fullwidth indentation and headings prevent unsafe joins", () => {
  const source = `${row}。\n${row}\n\u3000${row}\n${row}\n第一章 风起\n第123回\n楔子\n番外 新年\nCHAPTER 10 The End`;
  const model = formatSmart(source);
  assert.ok(model.text.includes(`${row}。\n${row}`));
  assert.ok(model.text.includes(`${row}\n${row}`));
  for (const title of ["第一章 风起", "第123回", "楔子", "番外 新年", "CHAPTER 10 The End"]) {
    assert.ok(model.headings.has(model.text.indexOf(title)), title);
    assert.equal(model.text.split("\n").find((line) => line.includes(title)), title);
  }
});

test("fullwidth colon and ideographic space are recognized in chapter headings", () => {
  const titles = ["第一章\uFF1A风起", "第十回\uFF1A大结局", "第3章 标题", "第一章\u3000风起"];
  const model = formatSmart(titles.join("\n"));
  for (const title of titles) {
    const start = model.text.indexOf(title);
    assert.ok(start >= 0, title);
    assert.ok(model.headings.has(start), title);
  }
});

test("fullwidth right parenthesis ends a hard-wrapped line", () => {
  const row = "天地".repeat(15);
  const model = formatSmart(`${row}\uFF09\n${row}\n${row}`);
  assert.ok(model.wrapWidth >= 60);
  assert.ok(model.text.includes(`${row}\uFF09\n${row}`));
});

test("trim only specified edge whitespace and keep monotonic source/display mappings", () => {
  const samples = [
    "\u3000 标题 \t\n正文 \n\n尾声",
    "a\tb\n  c  \n\n  d",
    `${row}\n${row}\n普通段落。`,
  ];
  for (const source of samples) {
    const model = formatSmart(source);
    let previous = -1;
    for (let d = 0; d <= model.text.length; d++) {
      const o = toOrig(model, d);
      assert.ok(o >= previous); previous = o;
      if (d < model.text.length) assert.equal(source[o], model.text[d]);
    }
    previous = -1;
    for (let o = 0; o <= source.length; o++) {
      const d = toDisp(model, o);
      assert.ok(d >= previous); previous = d;
      assert.ok(d >= 0 && d <= model.text.length);
      assert.ok(toOrig(model, d) >= o, `deleted source offset ${o} maps forward`);
    }
  }
  const identity = identityModel("原文\n保持");
  for (let i = 0; i <= identity.text.length; i++) {
    assert.equal(toOrig(identity, i), i);
    assert.equal(toDisp(identity, i), i);
  }
});

test("deterministic mixed input preserves mapped characters", () => {
  let seed = 7;
  const rnd = (n) => { seed = (seed * 48271) % 2147483647; return seed % n; };
  const pieces = ["天地", " prose ", "\t缩进", "第十章", "。", "\u3000", "\n", "\n\n", "𠮷野"];
  for (let sample = 0; sample < 60; sample++) {
    let source = "";
    for (let i = 0, count = 12 + rnd(60); i < count; i++) source += pieces[rnd(pieces.length)];
    const model = formatSmart(source);
    let lastOrig = -1;
    for (let d = 0; d < model.text.length; d++) {
      const o = toOrig(model, d);
      assert.ok(o >= lastOrig && o < source.length);
      assert.equal(source[o], model.text[d]);
      lastOrig = o;
    }
    let lastDisp = -1;
    for (let o = 0; o <= source.length; o++) {
      const d = toDisp(model, o);
      assert.ok(d >= lastDisp && d <= model.text.length);
      assert.ok(toOrig(model, d) >= o);
      lastDisp = d;
    }
  }
});

test("synthetic 20 MiB smart formatter timing is recorded", () => {
  const hardRow = "x".repeat(60) + "\n";
  const source = hardRow.repeat(Math.ceil((20 * 1024 * 1024) / hardRow.length)).slice(0, 20 * 1024 * 1024);
  const start = performance.now();
  const model = formatSmart(source);
  const elapsed = performance.now() - start;
  console.info(`[QingDu perf] layout.test 20 MiB formatSmart: ${elapsed.toFixed(1)} ms`);
  assert.ok(model.text.length > 0 && model.text.length < source.length);
});
