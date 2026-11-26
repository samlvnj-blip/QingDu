import test from "node:test";
import assert from "node:assert/strict";
import { formatSmart, identityModel, toDisp, toOrig } from "../src/novel/logic.js";

test("removes requested whole-line website ads and custom blocked words", () => {
  const ads = [
    "天才一秒记住本站地址:www.biquge.com",
    "手机用户请访问 m.xxx.net",
    "本书由书友整理提供",
    "最新章节请到笔趣阁",
    "w w w . x x x . c o m",
    "biquge。com",
    "QQ群:123456789",
    "本章未完,请点击下一页",
    "xx文学网",
  ];
  const model = formatSmart(ads.join("\n"), { adWords: ["xx文学网"] });
  for (const ad of ads) assert.ok(!model.text.includes(ad), ad);
  assert.equal(model.filteredAds.length, ads.length);
});

test("removes only a parenthesized inline URL from long prose", () => {
  const line = "他走进屋里(www.abc.com)坐下了,心里想着明天的事情……" + "他仍在认真思考。".repeat(8);
  assert.ok(line.length > 80);
  const model = formatSmart(line);
  assert.ok(!model.text.includes("www.abc.com"));
  assert.ok(!model.text.includes("(www.abc.com)"));
  assert.ok(model.text.includes("他走进屋里"));
  assert.ok(model.text.includes("坐下了,心里想着明天的事情"));
  assert.equal(model.filteredAds.length, 1);
});

test("preserves titles, ordinary prose, author notes, endings, decimals and long narration", () => {
  const longBiquge = "他只听说过笔趣阁这个名字，却从来没有访问过。".repeat(8);
  assert.ok(longBiquge.length > 80);
  const safe = [
    "第一章 网址",
    "他打开网站查了一下资料,发现什么都没有。",
    "作者有话说:求月票!",
    "(本章完)",
    "她身高1.65米,体重50.5公斤。",
    "Node.js 和 Vue.js 都是工具。",
    longBiquge,
  ];
  const model = formatSmart(safe.join("\n"));
  for (const line of safe) assert.ok(model.text.includes(line), line);
  assert.equal(model.filteredAds.length, 0);
});

test("keeps source/display mappings monotonic when ads are removed", () => {
  let seed = 17;
  const rnd = (n) => { seed = (seed * 48271) % 2147483647; return seed % n; };
  const pieces = ["天地仍在", "正文继续。", "广告：www.example.com", "更多正文", "\n", "笔趣阁"];
  let source = "第一章 风起\n";
  for (let i = 0; i < 120; i++) source += `${pieces[rnd(pieces.length)]}\n`;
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
    assert.ok(d >= previous && d <= model.text.length); previous = d;
    assert.ok(toOrig(model, d) >= o);
  }
});

test("book allowlist restores the full line and raw layout leaves every byte of text visible", () => {
  const ad = "天才一秒记住本站地址:www.biquge.com";
  const source = `正文开头\n${ad}\n正文结尾`;
  const filtered = formatSmart(source);
  assert.ok(!filtered.text.includes(ad));
  assert.ok(formatSmart(source, { adAllow: [ad] }).text.includes(ad));
  assert.equal(identityModel(source).text, source);
  assert.equal(formatSmart(source, { adFilter: false }).text.includes(ad), true);
});

test("strong keywords and weak keywords with a second signal are removed", () => {
  const ads = [
    "一秒记住【顶点小说】,精彩小说无弹窗免费阅读!",
    "【看书福利】关注公众号,每天领现金红包!",
    "QQ群:123456789",
    "笔趣阁 www.biquge.com",
    "txt全集下载 http://a.cc",
  ];
  const model = formatSmart(ads.join("\n"));
  for (const ad of ads) assert.ok(!model.text.includes(ad), ad);
  assert.equal(model.filteredAds.length, ads.length);
});

test("weak keywords alone and ordinary Chinese dialogue are preserved", () => {
  const prose = [
    "你加群了吗?他问。",
    "这个小说网站的名字叫起点。",
    "下载地址他早就忘了。",
    "他在QQ上给她发了条消息,说今晚加班。",
    "我们在笔趣阁认识的。",
    "她说下载地址发你QQ了。",
  ];
  const model = formatSmart(prose.join("\n"));
  for (const line of prose) assert.ok(model.text.includes(line), line);
  assert.equal(model.filteredAds.length, 0);
});

test("strong and weak keyword samples keep all source/display mappings monotonic", () => {
  const samples = [
    "一秒记住【顶点小说】,精彩小说无弹窗免费阅读!",
    "【看书福利】关注公众号,每天领现金红包!",
    "QQ群:123456789",
    "笔趣阁 www.biquge.com",
    "txt全集下载 http://a.cc",
    "你加群了吗?他问。",
    "这个小说网站的名字叫起点。",
    "下载地址他早就忘了。",
    "他在QQ上给她发了条消息,说今晚加班。",
    "我们在笔趣阁认识的。",
    "她说下载地址发你QQ了。",
  ];
  const source = `第一章 风起\n${samples.join("\n")}\n正文继续。`;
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
    assert.ok(d >= previous && d <= model.text.length); previous = d;
    assert.ok(toOrig(model, d) >= o);
  }
});

test("synthetic 20 MiB input with one ad row per 50 rows is timed", () => {
  const body = "x".repeat(60);
  const ad = "天才一秒记住本站地址:www.biquge.com";
  const target = 20 * 1024 * 1024;
  const block = `${`${body}\n`.repeat(49)}${ad}\n`;
  const source = block.repeat(Math.ceil(target / block.length)).slice(0, target);
  const started = performance.now();
  const model = formatSmart(source);
  const elapsed = performance.now() - started;
  console.info(`[QingDu perf] adfilter.test 20 MiB (1 ad / 50 rows): ${elapsed.toFixed(1)} ms`);
  assert.ok(model.filteredAds.length > 0);
  assert.ok(model.text.length < source.length);
});
