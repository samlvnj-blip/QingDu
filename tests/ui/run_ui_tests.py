#!/usr/bin/env python3
"""
前端交互测试：在无头 Chrome 里加载真实的 src/ 页面，后端用 fake_tauri.js 模拟。

覆盖（对应 docs/PRODUCT_SPEC.md 的 R-02..R-08 与验收场景 A、B）：
  宽屏、全文下划线、空格启停（>=5 次，含焦点在滑块/按钮上）、速度/字号实时生效、
  自动滚动到结尾自动停止、重启后恢复位置、两本书独立进度、删除一本不影响另一本、
  字号与窗口宽度变化后保持阅读位置。

用法：python3 tests/ui/run_ui_tests.py   （需要 playwright 与系统 Chrome）
"""
import json
import os
import base64
import struct
import sys
import zlib
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from threading import Thread

from playwright.sync_api import sync_playwright

if hasattr(sys.stdout, "reconfigure"):
    sys.stdout.reconfigure(encoding="utf-8")

ROOT = Path(__file__).resolve().parents[2]
URL = ""
CHROME = os.environ.get("CHROME_BIN", "/usr/bin/google-chrome")

results = []


def check(name, cond, detail=""):
    results.append((name, bool(cond), detail))
    print(("PASS  " if cond else "FAIL  ") + name + (f"   [{detail}]" if detail else ""))


def novel(tag, lines):
    body = "天空中飘着雪，气温骤降到零下五十度，“十米之内，皆我所有”。" * 2
    return "".join(f"{tag}第{i + 1}段 {body}\n" for i in range(lines))


BOOK_A = novel("甲", 3000)
BOOK_B = novel("乙", 2500)
SMART_ROW = "天地之间故事仍然在继续读者沿着长路向前行走" * 3
SMART_SAMPLE = "第一章 排版验收\n\n" + "\n\n".join("\n".join([SMART_ROW] * 3) for _ in range(6))
AD_LINES = [
    "正文开头，风从窗外吹进来。",
    "天才一秒记住本站地址:www.biquge.com",
    "她继续向前走，回想起昨天的事情。",
    "正文里提到网址这个普通词语，但没有具体地址。",
    "手机用户请访问 m.xxx.net",
    "这一行含有自定义屏蔽词xx文学网，后面仍是正文。",
    "他走进屋里(www.abc.com)坐下了,心里想着明天的事情……" + "他仍在认真思考。" * 8,
] * 40
AD_SAMPLE = "第一章 广告过滤验收\n" + "\n".join(AD_LINES)
FIXTURE = {"files": {"/books/甲.txt": BOOK_A, "/books/乙.txt": BOOK_B, "/books/排版样本.txt": SMART_SAMPLE,
                      "/books/广告样本.txt": AD_SAMPLE}}


def st(page):
    return page.evaluate(
        """() => ({ anchor: __qingdu.reader.anchor(), originalAnchor: __qingdu.originalAnchor(), playing: __qingdu.reader.playing,
                    top: document.getElementById('readingArea').scrollTop,
                    name: __qingdu.current && __qingdu.current.name,
                    len: __qingdu.reader.text.length })"""
    )


def settle(page, ms=400):
    page.wait_for_timeout(ms)


def pick_and_open(page, path):
    page.evaluate("p => { window.__nextPick = p }", path)
    page.click("#openBtn")
    page.wait_for_function("() => window.__qingdu.current !== null")
    settle(page)


def scroll_to_ratio(page, ratio):
    page.evaluate(
        """r => { const a = document.getElementById('readingArea');
                  a.scrollTop = (a.scrollHeight - a.clientHeight) * r; }""",
        ratio,
    )
    settle(page, 300)


def new_page(browser, width=1600, height=900, keep_context=None, init_flags=None):
    ctx = keep_context or browser.new_context(viewport={"width": width, "height": height})
    page = ctx.new_page()
    page.add_init_script(f"window.__FIXTURE = {json.dumps(FIXTURE, ensure_ascii=False)};")
    if init_flags:
        page.add_init_script(f"Object.assign(window, {json.dumps(init_flags)});")
    if init_flags and init_flags.get("__comicLargeFixture"):
        page.add_init_script(f"window.__COMIC_IMAGE_FIXTURES = {json.dumps(make_comic_pngs())};")
    page.add_init_script(path=str(ROOT / "tests/ui/fake_tauri.js"))
    errors = []
    page.on("pageerror", lambda e: errors.append(str(getattr(e, "stack", None) or e)))
    page.on("console", lambda m: errors.append(m.text) if m.type == "error" else None)
    page.goto(URL)
    page.wait_for_selector("#openBtn")
    # Static markup is present before the module's asynchronous settings/history
    # initialization finishes. Wait for its backend handshake before interacting.
    page.wait_for_function(
        "() => window.__qingdu && window.__calls?.includes('list_books')",
        timeout=30000,
    )
    return ctx, page, errors


def make_comic_pngs():
    """Generate compact solid-color PNGs with large source dimensions for sizing tests."""
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data) & 0xffffffff)

    def png(width, height, rgb):
        compressor = zlib.compressobj(9)
        compressed = bytearray()
        row = b"\0" + bytes(rgb) * width
        for _ in range(height):
            compressed.extend(compressor.compress(row))
        compressed.extend(compressor.flush())
        data = b"\x89PNG\r\n\x1a\n"
        data += chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
        data += chunk(b"IDAT", bytes(compressed)) + chunk(b"IEND", b"")
        return base64.b64encode(data).decode("ascii")

    return {
        "0": png(4000, 5800, (80, 110, 150)),
        "1": png(2800, 4059, (140, 100, 80)),
        "2": png(2800, 4059, (90, 140, 100)),
        "3": png(2560, 1707, (130, 90, 140)),
    }


def main():
    global URL
    class QuietHandler(SimpleHTTPRequestHandler):
        def log_message(self, *_args):
            pass
    class QuietServer(ThreadingHTTPServer):
        # A fresh page loads many ES modules in parallel. Keep the test server's
        # accept backlog above the stdlib default so transient bursts do not reset
        # module requests before the app initializes.
        request_queue_size = 128
    server = QuietServer(("127.0.0.1", 0), partial(QuietHandler, directory=str(ROOT / "src")))
    URL = f"http://127.0.0.1:{server.server_address[1]}/index.html?test"
    server_thread = Thread(target=server.serve_forever, daemon=True)
    server_thread.start()
    try:
        with sync_playwright() as p:
            browser = p.chromium.launch(executable_path=CHROME, args=["--no-sandbox"])
            run(browser)
            browser.close()
    finally:
        server.shutdown()
        server.server_close()
        server_thread.join(timeout=2)
    failed = [r for r in results if not r[1]]
    print(f"\n{len(results) - len(failed)}/{len(results)} 通过")
    sys.exit(1 if failed else 0)


def run(browser):
    ctx, page, errors = new_page(browser, init_flags={"__EMPTY_SERVERS__": True})

    # ---- 初始状态 ----
    check("空状态：播放/下划线按钮禁用", page.is_disabled("#playBtn") and page.is_disabled("#underlineBtn"))
    check("空状态：显示『选择文件』", page.is_visible("#emptyOpenBtn"))
    check("空状态：关闭本书按钮隐藏", page.is_hidden("#closeBookBtn"))
    page.click("#appearanceBtn")
    check("未打开书时也能打开外观面板并设置字体/主题",
          page.is_visible("#appearancePanel") and page.is_enabled("#fontFamily") and page.is_enabled("#theme"))
    page.keyboard.press("Escape")
    check("空首页按 Esc 可关闭外观面板", page.is_hidden("#appearancePanel") and page.is_visible("#empty"))
    page.click("#layoutBtn")
    page.click("#libraryBtn")
    page.click("#librarySettingsBtn")
    check("书库浏览入口后可打开服务器设置且与排版面板互斥", page.is_hidden("#layoutPanel") and page.is_visible("#libraryPanel")
          and page.is_hidden("#libraryBrowseOverlay"))
    check("首次安装不预填地址且不会自动连接",
          page.input_value("#serverUrl") == "" and page.input_value("#komgaUrl") == ""
          and not any(call in page.evaluate("window.__calls") for call in ["test_server", "talebook_list", "komga_libraries"]))
    page.fill("#serverUrl", "http://localhost:8082")
    page.select_option("#komgaAuthMode","apikey")
    check("Komga API Key 模式隐藏用户名并标明凭据类型", page.is_hidden("#komgaUsername") and page.get_attribute("#komgaSecret","aria-label")=="Komga API Key")
    page.select_option("#komgaAuthMode","basic")
    check("游客模式隐藏用户名和密码框", page.is_hidden("#serverUsername") and page.is_hidden("#serverPassword"))
    page.check("#serverLoginToggle")
    check("账号模式显示用户名和密码框", page.is_visible("#serverUsername") and page.is_visible("#serverPassword"))
    page.uncheck("#serverLoginToggle")
    check("切回游客模式隐藏用户名和密码框", page.is_hidden("#serverUsername") and page.is_hidden("#serverPassword"))
    page.check("#serverLoginToggle")
    page.fill("#serverUsername", "reader")
    page.fill("#serverPassword", "synthetic-password")
    page.click("#saveServerBtn")
    page.wait_for_function("() => document.querySelector('#serverPassword').value === ''")
    check("保存后密码清空并显示已保存提示", page.input_value("#serverPassword") == ""
          and "已保存" in page.get_attribute("#serverPassword", "placeholder"))
    page.click("#testServerBtn")
    page.wait_for_function("() => document.querySelector('#serverResult').textContent.includes('连接成功')")
    check("测试连接成功显示中文绿色结果", "连接成功" in page.inner_text("#serverResult")
          and "success" in (page.get_attribute("#serverResult", "class") or ""))
    page.evaluate("window.__serverTestFails = true")
    page.click("#testServerBtn")
    page.wait_for_function("() => document.querySelector('#serverResult').textContent.includes('连不上服务器')")
    check("测试连接失败显示中文红色结果", "failure" in (page.get_attribute("#serverResult", "class") or ""))
    page.click("#appearanceBtn")
    check("书库与外观面板互斥", page.is_hidden("#libraryPanel") and page.is_visible("#appearancePanel"))
    page.keyboard.press("Escape")
    check("Esc 关闭书库设置面板", page.is_hidden("#appearancePanel") and page.is_hidden("#libraryPanel"))

    # ---- 打开甲 ----
    pick_and_open(page, "/books/甲.txt")
    s = st(page)
    check("打开后显示书名", s["name"] == "甲.txt")
    before_space = st(page)
    page.click("#libraryBtn")
    page.click("#librarySettingsBtn")
    page.fill("#serverUrl", "")
    page.focus("#serverUrl")
    page.keyboard.press("Space")
    after_space = st(page)
    check("书库地址框中的空格只输入文字不触发滚动",
          page.input_value("#serverUrl") == " " and not after_space["playing"] and after_space["top"] == before_space["top"])
    page.keyboard.press("Escape")
    check("正文被分块渲染", page.locator(".chunk").count() > 20, f"{page.locator('.chunk').count()} 块")
    paragraph_count = page.locator("#content p").count()
    expected_paragraphs = page.evaluate("() => window.__qingdu.model.text.split('\\n').length")
    empty_paragraphs = page.locator("#content p").evaluate_all("ps => ps.filter(p => p.textContent === '').length")
    check("智能分块没有块尾空段落且段数与模型一致",
          page.locator(".chunk").count() > 10 and empty_paragraphs == 0 and paragraph_count == expected_paragraphs,
          f"chunks={page.locator('.chunk').count()}, p={paragraph_count}, model={expected_paragraphs}, empty={empty_paragraphs}")
    check("打开后可播放", not page.is_disabled("#playBtn"))
    check("打开书后关闭本书按钮可见", page.is_visible("#closeBookBtn"))

    # ---- 关闭本书、历史恢复、Esc 与 reopen_last ----
    scroll_to_ratio(page, 0.42)
    page.evaluate("window.__qingdu.flushProgress()")
    settle(page, 250)
    anchor_before_close = st(page)["anchor"]
    page.click("#closeBookBtn")
    page.wait_for_function("() => window.__qingdu.current === null")
    check("关闭本书后首页显示且正文隐藏", page.is_visible("#empty") and page.locator("#content").is_hidden())
    check("关闭本书后按钮隐藏、播放禁用、进度归零",
          page.is_hidden("#closeBookBtn") and page.is_disabled("#playBtn")
          and page.inner_text("#progressText").strip() == "0%")

    page.click("#historyBtn"); settle(page, 250)
    check("关闭本书不删除历史记录", page.locator(".historyItem").filter(has_text="甲.txt").count() == 1)
    page.locator(".historyOpen").filter(has_text="甲.txt").click()
    page.wait_for_function("() => window.__qingdu.current?.name === '甲.txt'"); settle(page, 500)
    check("从历史重新打开恢复关闭前位置",
          abs(st(page)["anchor"] - anchor_before_close) < 600,
          f"{anchor_before_close} → {st(page)['anchor']}")

    page.click("#historyBtn"); settle(page, 200)
    page.keyboard.press("Escape"); settle(page, 100)
    check("历史面板打开时 Esc 只关闭面板",
          page.is_hidden("#historyOverlay") and st(page)["name"] == "甲.txt")
    page.click("#fullscreenBtn"); settle(page, 100)
    page.keyboard.press("Escape"); settle(page, 150)
    check("全屏时 Esc 不关闭本书", st(page)["name"] == "甲.txt")
    page.click("#fullscreenBtn"); settle(page, 100)
    page.keyboard.press("Escape")
    page.wait_for_function("() => window.__qingdu.current === null")
    check("历史面板关闭且非全屏时 Esc 关闭本书", page.is_visible("#empty"))

    page.reload()
    page.wait_for_function("() => window.__calls && window.__calls.includes('list_books')")
    settle(page, 200)
    check("关闭本书后模拟重启停在首页",
          page.evaluate("window.__qingdu.current === null") and page.is_visible("#empty"))
    pick_and_open(page, "/books/甲.txt")
    scroll_to_ratio(page, 0.36)
    page.evaluate("window.__qingdu.flushProgress()")
    settle(page, 250)
    anchor_before_restart = st(page)["anchor"]
    page.reload()
    page.wait_for_function("() => window.__qingdu.current?.name === '甲.txt'"); settle(page, 600)
    check("打开书状态下模拟重启自动续读",
          abs(st(page)["anchor"] - anchor_before_restart) < 600,
          f"{anchor_before_restart} → {st(page)['anchor']}")

    page.keyboard.press("Space")
    page.wait_for_function("() => window.__qingdu.reader.playing")
    page.click("#closeBookBtn")
    page.wait_for_function("() => window.__qingdu.current === null")
    check("自动滚动中关闭本书会停止滚动", not st(page)["playing"] and page.is_visible("#empty"))
    check("关闭本书过程没有页面或控制台错误", not errors, "; ".join(errors)[:200])

    pick_and_open(page, "/books/甲.txt")

    # R-02 宽屏
    w1 = page.evaluate("document.getElementById('content').getBoundingClientRect().width")
    check("宽屏：正文宽度 >= 窗口 95%（1600 宽）", w1 >= 1600 * 0.95, f"{w1:.0f}px")
    page.set_viewport_size({"width": 1000, "height": 900}); settle(page, 500)
    w2 = page.evaluate("document.getElementById('content').getBoundingClientRect().width")
    check("窗口缩小后正文随之变窄（不是固定窄栏）", w2 < w1 and w2 >= 1000 * 0.95, f"{w2:.0f}px")
    page.set_viewport_size({"width": 1600, "height": 900}); settle(page, 500)

    # R-06 全文下划线
    def underlined():
        return page.evaluate(
            """() => {
                 const smart = [...document.querySelectorAll('.chunk.smart p')];
                 if (smart.length) return smart.every(p => getComputedStyle(p).textDecorationLine.includes('underline'));
                 return [...document.querySelectorAll('.chunk')].slice(0, 50)
                   .every(c => getComputedStyle(c).textDecorationLine.includes('underline'));
               }"""
        )
    check("全文下划线默认开启（每个块都有下划线）", underlined())
    check("下划线按钮 aria-pressed=true", page.get_attribute("#underlineBtn", "aria-pressed") == "true")
    page.click("#underlineBtn"); settle(page, 100)
    check("点击关闭：下划线全部消失", not page.evaluate(
        "() => [...document.querySelectorAll('.chunk')].slice(0,50).some(c => getComputedStyle(c).textDecorationLine.includes('underline'))"))
    page.keyboard.press("Control+Shift+U"); settle(page, 100)
    check("Ctrl+Shift+U 重新开启", underlined())
    check("选中文字与下划线无关：没有任何选区时下划线仍在", page.evaluate("() => window.getSelection().toString() === ''") and underlined())

    # R-04 空格启停 >= 5 次
    page.evaluate("document.activeElement && document.activeElement.blur()")
    seq = []
    for _ in range(6):
        page.keyboard.press("Space"); settle(page, 120)
        seq.append(st(page)["playing"])
    check("空格连续 6 次：开/关/开/关/开/关", seq == [True, False, True, False, True, False], str(seq))
    page.focus("#speed")
    page.keyboard.press("Space"); settle(page, 120); a = st(page)["playing"]
    page.keyboard.press("Space"); settle(page, 120); b = st(page)["playing"]
    check("焦点在速度滑块上空格仍然启停", (a, b) == (True, False), f"{a},{b}")
    page.focus("#playBtn")
    page.keyboard.press("Space"); settle(page, 150)
    one = st(page)["playing"]
    check("焦点在按钮上按空格只切换一次（不会双触发）", one is True, str(one))
    page.keyboard.press("Space"); settle(page, 150)
    check("再按一次暂停", st(page)["playing"] is False)

    # R-03 自动滚动 + 速度实时调整
    page.evaluate("document.activeElement && document.activeElement.blur()")
    scroll_to_ratio(page, 0.0)
    page.fill("#speed", "100") if False else page.evaluate(
        "() => { const e = document.getElementById('speed'); e.value = '60'; e.dispatchEvent(new Event('input')); }")
    t0 = st(page)["top"]; page.keyboard.press("Space"); page.wait_for_timeout(2000)
    t1 = st(page)["top"]
    slow = (t1 - t0) / 2.0
    page.evaluate("() => { const e = document.getElementById('speed'); e.value = '180'; e.dispatchEvent(new Event('input')); }")
    page.wait_for_timeout(300); t2 = st(page)["top"]; page.wait_for_timeout(2000); t3 = st(page)["top"]
    fast = (t3 - t2) / 2.0
    page.keyboard.press("Space"); settle(page, 200)
    check("自动滚动速度约等于设定值（60 px/s）", 45 <= slow <= 75, f"{slow:.1f} px/s")
    check("滚动中调快速度立即生效（180 px/s）", 140 <= fast <= 220, f"{fast:.1f} px/s")
    t4 = st(page)["top"]; page.wait_for_timeout(500)
    check("暂停后不再滚动", abs(st(page)["top"] - t4) < 1)
    check("速度显示同步", page.inner_text("#speedValue").strip() == "180 px/s")

    # 低速不被整数像素吞掉
    page.evaluate("() => { const e = document.getElementById('speed'); e.value = '3'; e.dispatchEvent(new Event('input')); }")
    t5 = st(page)["top"]; page.keyboard.press("Space"); page.wait_for_timeout(4000); page.keyboard.press("Space")
    moved = st(page)["top"] - t5
    check("最低档附近（3 px/s）4 秒仍在前进", 6 <= moved <= 18, f"{moved:.1f}px")

    # R-05 字号实时 + 位置保持
    scroll_to_ratio(page, 0.37)
    before = st(page)
    page.evaluate("() => { const e = document.getElementById('fontSize'); e.value = '34'; e.dispatchEvent(new Event('input')); }")
    settle(page, 700)
    fs = page.evaluate("getComputedStyle(document.querySelector('.chunk')).fontSize")
    after = st(page)
    check("字号滑块立即生效", fs == "34px", fs)
    check("字号变化后阅读位置不漂移（按字符偏移）", abs(after["anchor"] - before["anchor"]) < 600,
          f"{before['anchor']} → {after['anchor']} / {before['len']}")
    page.evaluate("() => { const e = document.getElementById('fontSize'); e.value = '20'; e.dispatchEvent(new Event('input')); }")
    settle(page, 700)

    # 窗口宽度变化后位置保持
    scroll_to_ratio(page, 0.5)
    before = st(page)
    page.set_viewport_size({"width": 900, "height": 900}); settle(page, 800)
    mid = st(page)
    page.set_viewport_size({"width": 1700, "height": 900}); settle(page, 800)
    after = st(page)
    check("窗口缩窄后位置保持", abs(mid["anchor"] - before["anchor"]) < 700, f"{before['anchor']} → {mid['anchor']}")
    check("窗口拉宽后位置保持", abs(after["anchor"] - before["anchor"]) < 700, f"{before['anchor']} → {after['anchor']}")
    page.set_viewport_size({"width": 1600, "height": 900}); settle(page, 500)

    # 到结尾自动停止
    scroll_to_ratio(page, 0.0)
    page.evaluate("() => { const a = document.getElementById('readingArea'); a.scrollTop = a.scrollHeight - a.clientHeight - 400; }")
    settle(page, 200)
    page.evaluate("() => { const e = document.getElementById('speed'); e.value = '300'; e.dispatchEvent(new Event('input')); }")
    page.keyboard.press("Space")
    try:
        # 视口外块的真实高度渲染后，终点可能后移，所以等它真正读完（最多 40 秒）
        page.wait_for_function("() => window.__qingdu.reader.playing === false", timeout=40000)
    except Exception:
        pass
    s = st(page)
    check("滚动到结尾自动停止", s["playing"] is False)
    check("结尾提示", "结尾" in page.inner_text("#status"), page.inner_text("#status"))
    check("读完进度 100%", page.inner_text("#progressText").strip() == "100%", page.inner_text("#progressText"))

    # ---- 持久化：甲读到 25%，乙读到 70% ----
    scroll_to_ratio(page, 0.25)
    page.evaluate("window.__qingdu.flushProgress()"); settle(page, 200)
    anchor_a = st(page)["anchor"]
    pick_and_open(page, "/books/乙.txt")
    check("切到乙：书名更新", st(page)["name"] == "乙.txt")
    scroll_to_ratio(page, 0.70)
    page.evaluate("window.__qingdu.flushProgress()"); settle(page, 200)
    anchor_b = st(page)["anchor"]
    check("两本书位置不同", abs(anchor_a - anchor_b) > 10000, f"甲 {anchor_a}, 乙 {anchor_b}")

    # 重启（刷新页面，localStorage 里的假后端保留）
    page.reload(); page.wait_for_function("() => window.__qingdu && window.__qingdu.current !== null"); settle(page, 700)
    s = st(page)
    check("重启后自动打开最近阅读的乙", s["name"] == "乙.txt")
    check("重启后乙回到原位置", abs(s["anchor"] - anchor_b) < 600, f"{anchor_b} → {s['anchor']}")

    # 历史里恢复甲
    page.click("#historyBtn"); settle(page, 300)
    rows = page.locator(".historyItem").count()
    check("历史列表有两本", rows == 2, str(rows))
    page.locator(".historyOpen").filter(has_text="甲.txt").click(); settle(page, 900)
    s = st(page)
    check("从历史恢复甲", s["name"] == "甲.txt")
    check("甲回到自己的位置（不是乙的）", abs(s["anchor"] - anchor_a) < 600, f"{anchor_a} → {s['anchor']}")

    # 删除甲不影响乙
    page.click("#historyBtn"); settle(page, 300)
    page.evaluate("window.__confirmAnswer = true")
    page.locator(".historyItem").filter(has_text="甲.txt").locator(".historyDelete").click(); settle(page, 400)
    rows = page.locator(".historyItem").count()
    check("删除甲后只剩乙", rows == 1 and page.locator(".historyItem").filter(has_text="乙.txt").count() == 1)
    page.keyboard.press("Escape"); settle(page, 100)
    pick_and_open(page, "/books/乙.txt")
    check("乙进度未受影响", abs(st(page)["anchor"] - anchor_b) < 600, f"{anchor_b} → {st(page)['anchor']}")

    # 设置持久化
    ctx2, page2, errors2 = new_page(browser, keep_context=ctx)
    page2.wait_for_function("() => window.__qingdu && window.__qingdu.current !== null"); settle(page2, 500)
    check("字号/速度设置重启后保留",
          page2.input_value("#fontSize") == "20" and page2.input_value("#speed") == "300",
          f"font={page2.input_value('#fontSize')} speed={page2.input_value('#speed')}")

    # 取消确认不删除
    page2.click("#historyBtn"); settle(page2, 300)
    page2.evaluate("window.__confirmAnswer = false")
    page2.locator(".historyDelete").first.click(); settle(page2, 300)
    check("确认框取消时不删除", page2.locator(".historyItem").count() == 1)
    page2.evaluate("window.__confirmAnswer = true")

    # 清理缓存不删历史
    page2.click("#clearCacheBtn"); settle(page2, 400)
    check("清理缓存后历史仍在", page2.locator(".historyItem").count() == 1)
    check("清理缓存后该书标记为需要重新选择", "需要重新选择" in page2.locator(".historyDetail").first.inner_text())

    # 非 TXT / 读取失败的错误提示
    page2.keyboard.press("Escape")
    page2.evaluate("p => { window.__nextPick = p }", "/books/不存在.txt")
    page2.click("#openBtn"); settle(page2, 400)
    check("读取失败有清楚的中文提示", "找不到" in page2.inner_text("#toast"), page2.inner_text("#toast"))

    # 拖入文件
    page2.evaluate("() => window.__dropCb({ payload: { type: 'drop', paths: ['/books/甲.txt'] } })"); settle(page2, 600)
    check("拖入文件能打开", st(page2)["name"] == "甲.txt")

    # ---- CODEX-002B 智能排版 ----
    pick_and_open(page2, "/books/排版样本.txt")
    page2.click("#layoutBtn")
    body_paras = page2.locator(".chunk.smart p:not(.h)").count()
    check("智能排版默认合并六段硬换行样本", page2.input_value("#layoutMode") == "smart" and body_paras == 6,
          f"mode={page2.input_value('#layoutMode')}, {body_paras} 段")
    indent_px = page2.evaluate("parseFloat(getComputedStyle(document.querySelector('.chunk.smart p:not(.h)')).textIndent)")
    check("智能排版段首缩进生效", indent_px > 0, f"{indent_px}px")
    page2.evaluate("() => { const a=document.getElementById('readingArea'); a.scrollTop=(a.scrollHeight-a.clientHeight)*.45 }")
    settle(page2, 300)
    before = st(page2)["originalAnchor"]
    page2.select_option("#layoutMode", "original"); settle(page2, 350)
    check("切原始排版保留源文本锚点", abs(st(page2)["originalAnchor"] - before) < 600,
          f"{before} → {st(page2)['originalAnchor']}")
    page2.select_option("#layoutMode", "smart"); settle(page2, 350)
    check("切回智能排版仍保留源文本锚点", abs(st(page2)["originalAnchor"] - before) < 600,
          f"{before} → {st(page2)['originalAnchor']}")
    page2.evaluate("() => { const e=document.getElementById('lineHeight'); e.value='2.4'; e.dispatchEvent(new Event('input')); const g=document.getElementById('paraGap'); g.value='1.2'; g.dispatchEvent(new Event('input')); }")
    settle(page2, 300)
    line_height = page2.evaluate("getComputedStyle(document.getElementById('content')).lineHeight")
    para_gap = page2.evaluate("getComputedStyle(document.querySelector('.chunk.smart p')).marginBottom")
    check("行距段距即时应用且位置保持", line_height == "48px" and para_gap == "24px"
          and abs(st(page2)["originalAnchor"] - before) < 600, f"line={line_height}, gap={para_gap}")
    page2.locator("#indent").uncheck(); settle(page2, 150)
    check("切换段首缩进后锚点保持", abs(st(page2)["originalAnchor"] - before) < 600,
          f"{before} → {st(page2)['originalAnchor']}")
    if page2.get_attribute("#underlineBtn", "aria-pressed") != "true":
        page2.locator("#underlineBtn").click()
    check("全文下划线作用于智能段落与标题", page2.evaluate("() => [...document.querySelectorAll('.chunk.smart p')].every(p => getComputedStyle(p).textDecorationLine.includes('underline'))"))
    page2.locator("#underlineBtn").click()
    page2.focus("#lineHeight"); page2.keyboard.press("Space")
    check("排版滑块焦点按空格不启停阅读", not st(page2)["playing"])
    page2.evaluate("document.activeElement.blur()")
    page2.evaluate("window.__qingdu.flushProgress()"); settle(page2, 250)
    source_anchor = st(page2)["originalAnchor"]
    page2.click("#closeBookBtn"); settle(page2, 200)
    page2.click("#historyBtn"); settle(page2, 200)
    page2.locator(".historyOpen").filter(has_text="排版样本.txt").click(); settle(page2, 500)
    check("关闭重开保留排版设置并按源锚点恢复", page2.input_value("#layoutMode") == "smart"
          and page2.input_value("#lineHeight") == "2.4" and not page2.locator("#indent").is_checked()
          and abs(st(page2)["originalAnchor"] - source_anchor) < 600,
          f"{source_anchor} → {st(page2)['originalAnchor']}")

    # ---- CODEX-002C 字体、加粗、主题 ----
    if page2.is_hidden("#layoutPanel"):
        page2.click("#layoutBtn")
    page2.click("#appearanceBtn")
    check("排版面板打开时点外观：两面板互斥且 aria-expanded 同步",
          page2.is_hidden("#layoutPanel") and page2.is_visible("#appearancePanel")
          and page2.get_attribute("#layoutBtn", "aria-expanded") == "false"
          and page2.get_attribute("#appearanceBtn", "aria-expanded") == "true")
    page2.click("#layoutBtn")
    check("外观面板打开时点排版：反向互斥且 aria-expanded 同步",
          page2.is_visible("#layoutPanel") and page2.is_hidden("#appearancePanel")
          and page2.get_attribute("#layoutBtn", "aria-expanded") == "true"
          and page2.get_attribute("#appearanceBtn", "aria-expanded") == "false")
    page2.keyboard.press("Escape")
    check("Esc 关闭当前面板但不关闭正在阅读的书",
          page2.is_hidden("#layoutPanel") and page2.is_hidden("#appearancePanel") and st(page2)["name"] == "排版样本.txt")
    page2.click("#appearanceBtn")
    settle(page2, 150)
    print("Mac Chrome canvas font availability: " + json.dumps(page2.evaluate("window.__qingduFontAvailability"), ensure_ascii=False))
    page2.locator("#fontFamily option").evaluate_all("opts => opts.forEach(o => o.disabled = false)")
    appearance_start = st(page2)["anchor"]
    font_families = {}
    for family in ("song", "hei", "kai", "fang"):
        page2.select_option("#fontFamily", family); settle(page2, 400)
        font_families[family] = page2.evaluate("getComputedStyle(document.getElementById('content')).fontFamily")
        check(f"预设字体 {family} 改变正文样式且锚点保持", family in font_families[family] or
              ({"song":"Songti SC", "hei":"PingFang SC", "kai":"Kaiti SC", "fang":"STFangsong"}[family] in font_families[family])
              and abs(st(page2)["anchor"] - appearance_start) < 600,
              f"{font_families[family]}, anchor {appearance_start} → {st(page2)['anchor']}")
    page2.locator("#fontBold").check(); settle(page2, 350)
    weight_bold = page2.evaluate("getComputedStyle(document.getElementById('content')).fontWeight")
    anchor_bold = st(page2)["anchor"]
    page2.locator("#fontBold").uncheck(); settle(page2, 350)
    weight_regular = page2.evaluate("getComputedStyle(document.getElementById('content')).fontWeight")
    check("正文加粗在 400/700 间切换并保留锚点", weight_bold == "700" and weight_regular == "400"
          and abs(anchor_bold - appearance_start) < 600, f"{weight_regular}/{weight_bold}, {appearance_start} → {anchor_bold}")

    page2.emulate_media(color_scheme="dark")
    if page2.get_attribute("#underlineBtn", "aria-pressed") != "true":
        page2.locator("#underlineBtn").click()
    page2.select_option("#theme", "dark"); settle(page2, 100)
    dark = page2.evaluate("({theme:document.documentElement.dataset.theme,bg:getComputedStyle(document.body).backgroundColor,underline:getComputedStyle(document.querySelector('#content p')).textDecorationLine})")
    check("深色主题应用、正文背景与全文下划线保持", dark["theme"] == "dark" and dark["bg"] == "rgb(16, 18, 20)" and "underline" in dark["underline"], str(dark))
    page2.select_option("#theme", "light"); settle(page2, 100)
    check("系统模拟深色时浅色主题仍为浅色", page2.evaluate("getComputedStyle(document.body).backgroundColor") == "rgb(246, 245, 241)")
    page2.select_option("#theme", "system"); settle(page2, 100)
    check("跟随系统主题响应模拟深色", page2.evaluate("!document.documentElement.hasAttribute('data-theme') && getComputedStyle(document.body).backgroundColor === 'rgb(16, 18, 20)'") )
    page2.emulate_media(color_scheme="light"); settle(page2, 100)
    check("跟随系统主题响应模拟浅色", page2.evaluate("!document.documentElement.hasAttribute('data-theme') && getComputedStyle(document.body).backgroundColor === 'rgb(246, 245, 241)'") )
    page2.emulate_media(color_scheme="dark"); page2.select_option("#theme", "dark")

    page2.select_option("#fontFamily", "custom")
    page2.fill("#fontCustom", "测试字体")
    page2.focus("#fontCustom"); page2.keyboard.press("End"); page2.keyboard.press("Space")
    check("自定义字体输入框空格不启动自动滚动", page2.input_value("#fontCustom").endswith(" ") and not st(page2)["playing"])
    page2.select_option("#fontFamily", "custom"); settle(page2, 150)
    check("自定义字体通过变量应用", "测试字体" in page2.evaluate("getComputedStyle(document.getElementById('content')).fontFamily"))

    page2.evaluate("() => { window.__nextPick='/fonts/Synthetic.ttf' }")
    page2.click("#importFontBtn"); settle(page2, 150)
    check("导入字体选中后加载为 QingDuUser 字体", "QingDuUser-0123456789abcdef" in page2.evaluate("getComputedStyle(document.getElementById('content')).fontFamily"))
    page2.evaluate("() => { window.__fontLoadFails=true }")
    page2.evaluate("() => { const s=document.getElementById('fontFamily'); s.value='song'; s.dispatchEvent(new Event('change')); s.value='user:0123456789abcdef'; s.dispatchEvent(new Event('change')); }")
    settle(page2, 200)
    check("导入字体加载失败回落宋体并提示", page2.input_value("#fontFamily") == "song" and "字体加载失败" in page2.inner_text("#toast"))

    # ---- CODEX-006 TaleBook synthetic integration ----
    ctx3,page3,errors3=new_page(browser)
    page3.evaluate("window.__talebookListFailures=1;window.__talebookListFailureMessage='连不上服务器:首次连接失败';window.__listCallsBefore=window.__talebookListCalls||0")
    page3.evaluate("localStorage.setItem('qingdu-library-tab','talebook')")
    page3.click("#libraryBtn");page3.wait_for_function("() => document.querySelector('#libraryBrowseList').children.length === 4")
    check("TaleBook 首次网络错误等待 1.5 秒重试并成功且只额外调用一次",
          page3.evaluate("window.__talebookListCalls-window.__listCallsBefore===2")
          and page3.inner_text("#libraryBrowseStatus")==""
          and "12 本" in page3.inner_text("#libraryServerInfo"),
          f"list calls={page3.evaluate('window.__talebookListCalls-window.__listCallsBefore')}, status={page3.inner_text('#libraryBrowseStatus')!r}")
    page3.click("#libraryBrowseClose")
    for rejected in ["需要登录:请在书库设置里填写账号", "书库请求失败"]:
        page3.evaluate("message => { window.__talebookListError=message;window.__listCallsBefore=window.__talebookListCalls||0 }", rejected)
        page3.click("#libraryBtn");page3.wait_for_function("() => document.querySelector('#libraryServerInfo').textContent.includes('需要登录') || document.querySelector('#libraryServerInfo').textContent.includes('书库请求失败')")
        check(f"TaleBook {rejected} 不重试", page3.evaluate("window.__talebookListCalls-window.__listCallsBefore===1"))
        page3.click("#libraryBrowseClose")
    page3.evaluate("window.__talebookListError=null")
    page3.click("#libraryBtn");page3.wait_for_function("() => document.querySelector('#libraryBrowseList').children.length === 4")
    check("TaleBook 书库浮层显示合成服务器版本和总数", page3.is_visible("#libraryBrowseOverlay") and "v0.0-test" in page3.inner_text("#libraryServerInfo") and "12 本" in page3.inner_text("#libraryServerInfo"))
    check("TaleBook 列表显示可读、需转换、暂不支持标签", "可读" in page3.inner_text("#libraryBrowseList") and "需转换" in page3.inner_text("#libraryBrowseList") and "PDF 暂不支持" in page3.inner_text("#libraryBrowseList"))
    check("不支持的 PDF 行不可点击", page3.locator(".libraryBookRow").filter(has_text="合成 PDF").locator("button.historyOpen").is_disabled())
    page3.fill("#librarySearch","合成")
    page3.focus("#librarySearch");page3.keyboard.press("End");page3.keyboard.press("Space")
    check("书库搜索框中的空格作为文字输入", page3.input_value("#librarySearch").endswith(" ") and not st(page3)["playing"])
    page3.fill("#librarySearch","合成 EPUB");page3.keyboard.press("Enter")
    page3.wait_for_function("() => document.querySelector('#libraryBrowseList').children.length === 1")
    check("书库搜索按输入词筛选", "合成 EPUB" in page3.inner_text("#libraryBrowseList"))
    page3.locator(".libraryBookRow").filter(has_text="合成 EPUB").locator("button.historyOpen").click()
    page3.wait_for_function("() => window.__qingdu.current?.name === '合成 EPUB'")
    check("打开 TaleBook EPUB 使用既有阅读器和滚动控制", page3.is_visible("#content") and not page3.is_disabled("#playBtn") and "TaleBook" in page3.locator("#fileMeta").inner_text())
    page3.keyboard.press("Space");page3.wait_for_function("() => window.__qingdu.reader.playing");page3.keyboard.press("Space")
    check("TaleBook 书籍支持空格滚动和暂停", not st(page3)["playing"])
    page3.click("#libraryBtn");page3.wait_for_function("() => document.querySelector('#libraryBrowseList').children.length === 4")
    page3.locator(".libraryBookRow").filter(has_text="合成 TXT").locator("button.historyOpen").click()
    page3.wait_for_function("() => window.__qingdu.current?.name === '合成 TXT'")
    check("TaleBook TXT 直接打开且不进入转换", "TXT · UTF-8" in page3.inner_text("#fileMeta") and page3.evaluate("window.__convertCount||0") == 0)
    page3.click("#libraryBtn");page3.wait_for_function("() => document.querySelector('#libraryBrowseList').children.length === 4")
    page3.evaluate("window.__confirmAnswer=false");page3.locator(".libraryBookRow").filter(has_text="合成 MOBI").locator("button.historyOpen").click()
    page3.wait_for_function("() => document.querySelector('#libraryBrowseStatus').textContent.includes('已取消转换')")
    check("转换取消不发 convert 请求", page3.evaluate("window.__convertCount||0") == 0)
    page3.evaluate("window.__confirmAnswer=true;window.__pollReadyAfter=1")
    page3.locator(".libraryBookRow").filter(has_text="合成 MOBI").locator("button.historyOpen").click()
    page3.wait_for_function("() => window.__qingdu.current?.name === '合成 MOBI'",timeout=12000)
    check("再次确认后恰好一次 convert 并轮询就绪", page3.evaluate("window.__convertCount") == 1 and page3.evaluate("window.__pollCount") == 1)
    page3.click("#libraryBtn");page3.wait_for_function("() => document.querySelector('#libraryBrowseList').children.length === 4")
    page3.evaluate("window.__converted=false;window.__pollFails=true;window.__pollReadyAfter=undefined;window.__talebookBooks.find(b=>b.id==='103').status='convert'")
    page3.locator(".libraryBookRow").filter(has_text="合成 MOBI").locator("button.historyOpen").click()
    page3.wait_for_function("() => document.querySelector('#libraryBrowseStatus').textContent.includes('网络中断')",timeout=7000)
    settle(page3,3200)
    check("转换轮询网络错误不自动重试", page3.evaluate("window.__convertCount") == 2 and page3.evaluate("window.__pollCount") == 1)
    page3.evaluate("window.__confirmAnswer=false;window.__pollFails=false")
    page3.locator("#libraryBrowseStatus button").click()
    page3.wait_for_function("() => document.querySelector('#libraryBrowseStatus').textContent.includes('已取消转换')")
    check("失败后的稍后重试仍需再次确认", page3.evaluate("window.__convertCount") == 2)
    page3.evaluate("window.__confirmAnswer=true;window.__pollReadyAfter=999")
    page3.locator(".libraryBookRow").filter(has_text="合成 MOBI").locator("button.historyOpen").click()
    page3.wait_for_function("() => document.querySelector('#libraryBrowseStatus').textContent.includes('正在转换')")
    page3.evaluate("window.__realNow=Date.now;Date.now=()=>window.__realNow()+300001")
    page3.wait_for_function("() => document.querySelector('#libraryBrowseStatus').textContent.includes('转换超时(5 分钟)')",timeout=6000)
    page3.evaluate("Date.now=window.__realNow")
    check("转换最长等待 5 分钟后显示超时且不自动重试", page3.evaluate("window.__convertCount") == 3)
    page3.click("#libraryBrowseClose")
    page3.click("#historyBtn");settle(page3,200)
    check("历史记录标明 TaleBook 来源和作者", "TaleBook" in page3.locator(".historyItem").filter(has_text="合成 MOBI").inner_text() and "作者丙" in page3.locator(".historyItem").filter(has_text="合成 MOBI").inner_text())
    page3.keyboard.press("Escape");page3.reload();page3.wait_for_function("() => window.__qingdu?.current?.name === '合成 MOBI'")
    check("已缓存的 TaleBook 书重启后可离线恢复", page3.is_visible("#content"))
    page3.click("#historyBtn");settle(page3,200);page3.evaluate("window.__confirmAnswer=true");page3.click("#clearCacheBtn");settle(page3,300)
    check("清理 TaleBook 正文缓存仍保留历史", page3.locator(".historyItem").filter(has_text="合成 MOBI").count()==1 and "缓存已清理" in page3.locator(".historyItem").filter(has_text="合成 MOBI").inner_text())
    page3.evaluate("window.__remoteDownloadFails=true")
    page3.locator(".historyOpen").filter(has_text="合成 MOBI").click()
    page3.wait_for_function("() => document.querySelector('#libraryServerInfo').textContent.includes('需要连接 TaleBook 才能下载')")
    check("缓存缺失且网络不可用时提示需连接 TaleBook", "需要连接 TaleBook 才能下载" in page3.inner_text("#libraryServerInfo"))
    page3.click("#libraryBrowseClose")
    pick_and_open(page3,"/books/甲.txt")
    check("TaleBook 不可达时本地 TXT 仍可正常打开", st(page3)["name"]=="甲.txt")
    check("TaleBook UI 没有 JavaScript 错误", not errors3, "; ".join(errors3)[:200])
    ctx3.close()

    # A slow poll must not overlap its successor; opening a ready EPUB happens once.
    ctx4, page4, errors4 = new_page(browser)
    page4.evaluate("window.__converted=false;window.__pollFails=false;window.__pollDelayMs=10000;window.__pollReadyAfter=1;window.__talebookBooks.find(b=>b.id==='103').status='convert'")
    page4.click("#libraryBtn")
    page4.wait_for_function("() => document.querySelector('#libraryBrowseList').children.length === 4")
    page4.evaluate("window.__confirmAnswer=true")
    page4.locator(".libraryBookRow").filter(has_text="合成 MOBI").locator("button.historyOpen").click()
    page4.wait_for_function("() => window.__pollActive === 1", timeout=8000)
    settle(page4, 3500)
    check("10 秒转换查询期间没有并发轮询", page4.evaluate("window.__pollCount===1 && window.__pollActive===1 && window.__pollMaxActive===1"),
          f"count={page4.evaluate('window.__pollCount')}, active={page4.evaluate('window.__pollActive')}, max={page4.evaluate('window.__pollMaxActive')}")
    page4.wait_for_function("() => window.__qingdu?.current?.name === '合成 MOBI'", timeout=18000)
    check("慢轮询就绪后 talebookOpen 只调用一次", page4.evaluate("window.__talebookOpenCount===1"),
          f"talebookOpen={page4.evaluate('window.__talebookOpenCount')}")
    check("慢轮询测试无页面错误", not errors4, "; ".join(errors4)[:200])
    ctx4.close()

    page2.evaluate("() => { window.__fontLoadFails=false }")
    page2.select_option("#fontFamily", "hei"); page2.locator("#fontBold").check(); page2.select_option("#theme", "dark")
    page2.evaluate("window.__qingdu.flushProgress()"); settle(page2, 250)
    settle(page2, 400)
    page2.reload(); page2.wait_for_function("() => window.__qingdu && window.__qingdu.current !== null"); settle(page2, 500)
    check("重载后字体、加粗和主题设置恢复", page2.input_value("#fontFamily") == "hei" and page2.locator("#fontBold").is_checked()
          and page2.input_value("#theme") == "dark" and page2.evaluate("document.documentElement.dataset.theme") == "dark")

    all_errors = errors + errors2
    check("页面无 JS 报错", not all_errors, "; ".join(all_errors)[:200])

    # ---- CODEX-002D 智能排版广告过滤 ----
    ctx3, page3, errors3 = new_page(browser)
    pick_and_open(page3, "/books/广告样本.txt")
    page3.click("#layoutBtn")
    check("智能模式过滤广告并显示准确数量",
          page3.locator("#content").inner_text().count("天才一秒") == 0
          and page3.locator("#content").inner_text().count("手机用户请访问") == 0
          and page3.inner_text("#adFilterReviewBtn") == "已过滤 120 行广告",
          page3.inner_text("#adFilterReviewBtn"))
    page3.click("#adFilterReviewBtn")
    check("过滤列表显示原文行号与广告内容",
          page3.locator("#adFilterList .adFilterItem").count() == 120
          and "第 3 行" in page3.locator("#adFilterList").inner_text()
          and "天才一秒记住" in page3.locator("#adFilterList").inner_text(),
          f"rows={page3.locator('#adFilterList .adFilterItem').count()}, text={page3.locator('#adFilterList').inner_text()[:100]!r}")
    page3.evaluate("() => { const a=document.getElementById('readingArea'); a.scrollTop=(a.scrollHeight-a.clientHeight)*.35 }")
    settle(page3, 300)
    before_allow = st(page3)["originalAnchor"]
    page3.locator(".adFilterItem").filter(has_text="天才一秒记住").first.locator("button").click()
    settle(page3, 500)
    after_allow = st(page3)["originalAnchor"]
    check("这不是广告后该行出现、阅读位置不跳且白名单保存",
          "天才一秒记住本站地址" in page3.locator("#content").inner_text()
          and abs(after_allow - before_allow) < 600
          and len(page3.evaluate("() => JSON.parse(localStorage.getItem('fake-lib')).settings.adAllow[window.__qingdu.current.id]")) == 1,
          f"anchor {before_allow} → {after_allow}")
    before_toggle = st(page3)["originalAnchor"]
    page3.locator("#adFilter").uncheck(); settle(page3, 500)
    after_toggle = st(page3)["originalAnchor"]
    check("关闭过滤后广告重新出现且阅读位置不跳",
          "手机用户请访问 m.xxx.net" in page3.locator("#content").inner_text()
          and abs(after_toggle - before_toggle) < 600,
          f"anchor {before_toggle} → {after_toggle}")
    page3.locator("#adFilter").check(); settle(page3, 500)
    page3.fill("#adWords", "xx文学网")
    page3.locator("#saveAdWordsBtn").click(); settle(page3, 500)
    check("自定义屏蔽词立即过滤对应行", "自定义屏蔽词xx文学网" not in page3.locator("#content").inner_text())
    page3.focus("#adWords"); page3.keyboard.press("Space")
    check("屏蔽词输入框内空格不会触发自动滚动", page3.input_value("#adWords").endswith(" ") and not st(page3)["playing"])
    page3.select_option("#layoutMode", "original"); settle(page3, 300)
    original_text = page3.locator("#content").inner_text()
    check("原始排版下广告完整显示且过滤开关禁用",
          "天才一秒记住本站地址:www.biquge.com" in original_text
          and "手机用户请访问 m.xxx.net" in original_text and page3.is_disabled("#adFilter"))
    check("广告过滤测试无页面错误", not errors3, "; ".join(errors3)[:200])
    ctx3.close()

    # ---- CODEX-007L local comic viewer ----
    ctx5, page5, errors5 = new_page(browser)
    page5.evaluate("window.__nextPick='/books/synthetic.cbz'")
    page5.click("#openBtn")
    page5.wait_for_function("() => !document.querySelector('#comicViewer').hidden && document.querySelectorAll('#comicStage img').length === 1")
    check("CBZ 开启时封面单页且显示漫画控制器", page5.is_visible("#comicViewer") and page5.locator("#comicStage img").get_attribute("alt") == "00-cover.jpg"
          and page5.is_visible("#comicControls") and page5.is_hidden("#speed"))
    check("漫画停留时间默认 3 秒/组且范围步长为 1–6 秒、0.5 秒", page5.get_attribute("#comicInterval", "min") == "1"
          and page5.get_attribute("#comicInterval", "max") == "6" and page5.get_attribute("#comicInterval", "step") == "0.5"
          and page5.input_value("#comicInterval") == "3" and page5.inner_text("#comicIntervalValue") == "3 秒/组")
    page5.evaluate("() => { const e=document.getElementById('comicInterval');e.value='3.5';e.dispatchEvent(new Event('input')); }"); settle(page5, 600)
    check("漫画停留时间支持 3.5 秒且毫秒设置已保存", page5.inner_text("#comicIntervalValue") == "3.5 秒/组"
          and page5.evaluate("window.__qingdu.comicController.interval===3.5 && JSON.parse(localStorage.getItem('fake-lib')).settings.comicIntervalMs===3500"))
    page5.evaluate("""() => { window.__comicAnim=0;window.__comicFrames=[];const a=Element.prototype.animate;Element.prototype.animate=function(frames,...args){window.__comicAnim++;window.__comicFrames.push(frames);return a.apply(this,[frames,...args])} }""")
    page5.click("#comicNext")
    page5.wait_for_function("() => document.querySelectorAll('#comicStage img').length === 2 && document.querySelector('#comicStage img').alt === 'page/1.png'")
    check("跨页组以一组动画进入且自然排序为 1、2", page5.evaluate("window.__comicAnim===2")
          and [page5.locator("#comicStage img").nth(i).get_attribute("alt") for i in range(2)] == ["page/1.png", "page/2.jpg"])
    check("LTR 整组向左离场、新组从右进入", page5.evaluate("JSON.stringify(window.__comicFrames[0][1]).includes('-100%') && JSON.stringify(window.__comicFrames[1][0]).includes('100%')"))
    page5.click("#comicDirection")
    check("RTL 显示顺序反转", [page5.locator("#comicStage img").nth(i).get_attribute("alt") for i in range(2)] == ["page/2.jpg", "page/1.png"])
    page5.evaluate("window.__comicAnim=0;window.__comicFrames=[]")
    page5.click("#comicNext")
    page5.wait_for_function("() => document.querySelectorAll('#comicStage img').length === 2 && document.querySelector('#comicStage img').alt === 'page/11.png'")
    check("RTL 下一组整组向右离场、新组从左进入", page5.evaluate("window.__comicAnim===2 && JSON.stringify(window.__comicFrames[0][1]).includes('100%') && JSON.stringify(window.__comicFrames[1][0]).includes('-100%')")
          and [page5.locator("#comicStage img").nth(i).get_attribute("alt") for i in range(2)] == ["page/11.png", "page/10.webp"])
    page5.keyboard.press("Space"); settle(page5, 100)
    check("空格可开始漫画自动翻页", "暂停" in page5.inner_text("#comicPlay"), page5.evaluate("window.__qingdu.comicController.state"))
    page5.keyboard.press("Space")
    page5.uncheck("#comicCover")
    check("封面改为双页后按设置重分组并保存", page5.evaluate("JSON.parse(localStorage.getItem('fake-lib')).books.find(b=>b.kind==='comic').comic.coverSingle===false"))
    check("漫画 UI 没有页面错误", not errors5, "; ".join(errors5)[:200])
    page5.click("#closeBookBtn")
    page5.wait_for_selector("#empty:visible")
    check("关闭漫画后首页出现且历史仍保留漫画页码", page5.evaluate("JSON.parse(localStorage.getItem('fake-lib')).books.some(b=>b.kind==='comic'&&b.comic.pageCount===12)"))
    page5.click("#historyBtn"); page5.locator(".historyItem").filter(has_text="synthetic.cbz").locator("button.historyOpen").click()
    page5.wait_for_function("() => !document.querySelector('#comicViewer').hidden")
    check("从历史重新打开漫画并恢复页码设置", page5.is_visible("#comicViewer") and page5.locator("#comicDirection").get_attribute("aria-pressed")=="true")
    check("漫画验收无 JS 报错", not errors5, "; ".join(errors5)[:200])
    ctx5.close()

    # ---- CODEX-007K Komga REST library and remote comic pages ----
    ctx6, page6, errors6 = new_page(browser)
    page6.evaluate("window.__komgaLibraryFailures=1;window.__komgaSeriesFailures=1;window.__komgaCallsBefore=window.__komgaLibraryCalls||0;window.__komgaSeriesBefore=window.__komgaSeriesCalls||0")
    page6.click("#libraryBtn"); page6.wait_for_selector("#komgaTab:visible"); page6.click("#komgaTab")
    page6.wait_for_function("() => document.querySelector('#komgaLibrarySelect').options.length===1 && document.querySelectorAll('#komgaBrowseList .komgaTile').length===1")
    check("Komga 首次网络失败后只重试一次并加载书库", page6.evaluate("window.__komgaLibraryCalls-window.__komgaCallsBefore===2")
          and "合成漫画库" in page6.locator("#komgaLibrarySelect").inner_text(),
          f"calls={page6.evaluate('window.__komgaLibraryCalls-window.__komgaCallsBefore')}")
    check("Komga 首屏系列网络失败后只重试一次", page6.evaluate("window.__komgaSeriesCalls-window.__komgaSeriesBefore===2"),
          f"series calls={page6.evaluate('window.__komgaSeriesCalls-window.__komgaSeriesBefore')}")
    check("书库来源标签切换到 Komga", page6.get_attribute("#komgaTab", "aria-selected")=="true"
          and page6.is_hidden("#talebookLibraryPane") and page6.is_visible("#komgaLibraryPane"))
    page6.click("#talebookTab")
    check("书库标签可切回 TaleBook", page6.get_attribute("#talebookTab", "aria-selected")=="true"
          and page6.is_visible("#talebookLibraryPane") and page6.is_hidden("#komgaLibraryPane"))
    page6.click("#komgaTab");page6.wait_for_function("() => document.querySelectorAll('#komgaBrowseList .komgaTile').length===1")
    page6.locator("#komgaBrowseList .komgaTile").first.click()
    page6.wait_for_function("() => document.querySelectorAll('#komgaBrowseList .komgaTile').length===3")
    check("系列进入书籍列表且不支持类型置灰", page6.is_visible("#komgaBackBtn")
          and page6.locator("#komgaBrowseList .komgaTile").nth(1).is_disabled()
          and page6.locator("#komgaBrowseList .komgaTile").nth(2).is_disabled())
    page6.click("#komgaBackBtn"); page6.wait_for_function("() => document.querySelectorAll('#komgaBrowseList .komgaTile').length===1")
    page6.locator("#komgaBrowseList .komgaTile").first.click(); page6.wait_for_function("() => document.querySelectorAll('#komgaBrowseList .komgaTile').length===3")
    page6.evaluate("window.__komgaOpenError='Komga 用户名或密码错误(或 API Key 无效)'")
    page6.locator("#komgaBrowseList .komgaTile").first.click(); page6.wait_for_function("() => document.querySelector('#komgaBrowseStatus').textContent.includes('用户名或密码错误')")
    check("Komga 401 在进入阅读器前提示", page6.is_hidden("#comicViewer"))
    page6.evaluate("window.__komgaOpenError='当前账号没有读图权限(需要 PAGE_STREAMING)'")
    page6.locator("#komgaBrowseList .komgaTile").first.click(); page6.wait_for_function("() => document.querySelector('#komgaBrowseStatus').textContent.includes('PAGE_STREAMING')")
    check("Komga 403 在进入阅读器前提示", page6.is_hidden("#comicViewer"))
    page6.evaluate("window.__komgaOpenError=null")
    page6.evaluate("window.__QINGDU_FAKE_TAURI__.comicImage='not-a-valid-base64-image'")
    page6.locator("#komgaBrowseList .komgaTile").first.click()
    page6.wait_for_function("() => !document.querySelector('#comicViewer').hidden")
    page6.click("#comicNext")
    page6.wait_for_function("() => window.__qingdu.comicController.state==='ERROR'")
    check("Komga 页图失败时停留在当前组且可重试", page6.evaluate("window.__qingdu.comicController.index===0"))
    page6.click("#closeBookBtn");page6.wait_for_selector("#empty:visible")
    page6.evaluate("window.__QINGDU_FAKE_TAURI__.comicImage='iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+/0WQAAAAASUVORK5CYII='")
    page6.click("#historyBtn");page6.locator(".historyItem").filter(has_text="合成 Komga 漫画").locator("button.historyOpen").click()
    page6.wait_for_function("() => !document.querySelector('#comicViewer').hidden")
    check("Komga 书籍打开后复用漫画阅读器且封面单页", page6.locator("#comicStage img").count()==1
          and page6.is_visible("#comicControls") and page6.evaluate("window.__qingdu.currentComic.book.format==='komga'"))
    page6.click("#comicNext")
    page6.wait_for_function("() => document.querySelectorAll('#comicStage img').length===2")
    check("Komga 漫画按双页组翻页", page6.locator("#comicStage img").count()==2)
    page6.evaluate("() => {const e=document.querySelector('#comicInterval');e.value='1';e.dispatchEvent(new Event('input'))}")
    page6.click("#comicPlay");page6.wait_for_function("() => window.__qingdu.comicController.index>1",timeout=5000)
    check("Komga 漫画自动翻组沿用 1–6 秒间隔控制", page6.evaluate("window.__qingdu.comicController.index>1"))
    page6.click("#comicPlay")
    constRemote = page6.evaluate("window.__qingdu.currentComic.book.id")
    page6.click("#closeBookBtn"); page6.wait_for_selector("#empty:visible")
    page6.click("#historyBtn")
    remoteRow=page6.locator(".historyItem").filter(has_text="合成 Komga 漫画")
    check("历史显示 Komga 来源和页码", "Komga 漫画 · 第" in remoteRow.inner_text())
    page6.evaluate("window.__komgaOffline=true")
    remoteRow.locator("button.historyOpen").click()
    page6.wait_for_function("() => document.querySelector('#libraryServerInfo').textContent.includes('需要连接 Komga')")
    check("离线时历史提示需要连接 Komga 且记录保留", "需要连接 Komga" in page6.inner_text("#libraryServerInfo")
          and page6.evaluate("JSON.parse(localStorage.getItem('fake-lib')).books.some(b=>b.source==='komga')"))
    unexpected_errors6=[e for e in errors6 if "Failed to load resource: net::ERR_INVALID_URL" not in e]
    check("Komga UI 没有页面错误(排除用例故意触发的坏图片资源错误)", not unexpected_errors6, "; ".join(unexpected_errors6)[:200])
    ctx6.close()

    # ---- CODEX-007N local chapter progression and controls ----
    ctx7, page7, errors7 = new_page(browser)
    page7.evaluate("() => {window.__chapterFixture=true;window.__nextPick='/series/海贼王 第01话.cbz'}")
    page7.click("#openBtn")
    page7.wait_for_function("() => !document.querySelector('#comicViewer').hidden && !document.querySelector('#comicNextChapter').disabled")
    check("自动播放下一话默认开启且本地首话导航按钮状态正确",
          page7.is_checked("#comicAutoNext") and page7.is_disabled("#comicPrevChapter") and not page7.is_disabled("#comicNextChapter"))
    page7.click("#comicDirection")
    page7.uncheck("#comicCover")
    page7.evaluate("() => {const e=document.querySelector('#comicInterval');e.value='1';e.dispatchEvent(new Event('input'))}")
    page7.click("#comicNextChapter")
    page7.wait_for_function("() => window.__qingdu.currentComic.book.name.includes('第02话')")
    check("手动下一话打开目标漫画且方向/封面设置保持",
          page7.locator("#comicDirection").inner_text()=="日漫" and not page7.is_checked("#comicCover")
          and page7.is_enabled("#comicPrevChapter"), page7.locator("#comicDirection").inner_text())
    page7.keyboard.press("Shift+ArrowLeft")
    page7.wait_for_function("() => window.__qingdu.currentComic.book.name.includes('第03话')")
    check("日漫方向下 Shift+← 切换下一话", page7.locator("#fileName").inner_text().endswith("第03话"))
    page7.wait_for_function("() => !document.querySelector('#comicPrevChapter').disabled && document.querySelector('#comicNextChapter').disabled")
    check("本地末话上一话启用且下一话禁用", page7.is_enabled("#comicPrevChapter") and page7.is_disabled("#comicNextChapter"))
    page7.click("#comicPrevChapter")
    page7.wait_for_function("() => window.__qingdu.currentComic.book.name.includes('第02话')")
    page7.wait_for_function("() => !document.querySelector('#comicPrevChapter').disabled && !document.querySelector('#comicNextChapter').disabled")
    check("上一话按钮回到中间话且前后话按钮均可用", page7.is_enabled("#comicPrevChapter") and page7.is_enabled("#comicNextChapter"))
    page7.uncheck("#comicAutoNext")
    page7.click("#comicPlay")
    page7.wait_for_function("() => window.__qingdu.comicController.state==='ENDED'", timeout=8000)
    check("关闭自动播放后到末组停在本话且不自动切换", page7.locator("#fileName").inner_text().endswith("第02话")
          and page7.evaluate("window.__qingdu.comicController.state==='ENDED'"))
    check("本地漫画章节导航没有页面错误", not errors7, "; ".join(errors7)[:200])
    ctx7.close()

    # ---- CODEX-007N automatic next episode and cancellation ----
    ctx8, page8, errors8 = new_page(browser)
    page8.evaluate("() => {window.__chapterFixture=true;window.__nextPick='/series/海贼王 第01话.cbz'}")
    page8.click("#openBtn");page8.wait_for_function("() => !document.querySelector('#comicNextChapter').disabled")
    page8.evaluate("() => {const e=document.querySelector('#comicInterval');e.value='1';e.dispatchEvent(new Event('input'))}")
    page8.click("#comicPlay")
    page8.wait_for_function("() => document.querySelector('#comicChapterText').textContent.includes('即将播放下一话')",timeout=10000)
    check("本地漫画自动到末组后显示下一话提示", "《海贼王 第02话》" in page8.locator("#comicChapterText").inner_text())
    page8.wait_for_function("() => window.__qingdu.currentComic.book.name.includes('第02话')",timeout=10000)
    check("等待一个停留时间后自动进入下一话并继续自动翻组",
          page8.evaluate("window.__qingdu.currentComic.book.name.includes('第02话') && window.__qingdu.comicController.state==='WAITING'"))
    ctx8.close()

    ctx9, page9, errors9 = new_page(browser)
    page9.evaluate("() => {window.__chapterFixture=true;window.__nextPick='/series/海贼王 第01话.cbz'}")
    page9.click("#openBtn");page9.wait_for_function("() => !document.querySelector('#comicNextChapter').disabled")
    page9.evaluate("() => {const e=document.querySelector('#comicInterval');e.value='1';e.dispatchEvent(new Event('input'))}")
    page9.click("#comicPlay")
    page9.wait_for_function("() => document.querySelector('#comicChapterText').textContent.includes('即将播放下一话')",timeout=10000)
    page9.keyboard.press("Space")
    check("空格取消自动下一话并停在本话末尾",
          page9.evaluate("window.__qingdu.currentComic.book.name.includes('第01话') && window.__qingdu.comicController.state==='PAUSED'")
          and "已读完" in page9.locator("#comicChapterText").inner_text())
    page9.click("#comicChapterPlay")
    page9.wait_for_function("() => window.__qingdu.currentComic.book.name.includes('第02话')")
    check("末尾提示中的播放按钮可手动进入下一话", page9.locator("#fileName").inner_text().endswith("第02话"))
    check("本地自动下一话与取消没有页面错误", not errors9, "; ".join(errors9)[:200])
    ctx9.close()

    # ---- CODEX-007N Komga progression and failed next chapter ----
    ctx10, page10, errors10 = new_page(browser)
    page10.evaluate("window.__chapterFixture=true")
    page10.click("#libraryBtn");page10.wait_for_selector("#komgaTab:visible");page10.click("#komgaTab")
    page10.wait_for_function("() => document.querySelectorAll('#komgaBrowseList .komgaTile').length===1")
    page10.locator("#komgaBrowseList .komgaTile").first.click()
    page10.wait_for_function("() => document.querySelectorAll('#komgaBrowseList .komgaTile').length===3")
    page10.locator("#komgaBrowseList .komgaTile").first.click()
    page10.wait_for_function("() => !document.querySelector('#comicNextChapter').disabled")
    page10.evaluate("() => {const e=document.querySelector('#comicInterval');e.value='1';e.dispatchEvent(new Event('input'))}")
    page10.click("#comicPlay")
    page10.wait_for_function("() => document.querySelector('#comicChapterText').textContent.includes('即将播放下一话')",timeout=10000)
    check("Komga 末组提示下一册名称", "合成 Komga 第2话" in page10.locator("#comicChapterText").inner_text())
    page10.wait_for_function("() => window.__qingdu.currentComic.book.name.includes('第2话')",timeout=10000)
    check("Komga 自动播放进入下一册并继续翻组",
          page10.evaluate("window.__qingdu.currentComic.book.name.includes('第2话') && window.__qingdu.comicController.state==='WAITING'"))
    check("Komga 章节切换没有页面错误", not errors10, "; ".join(errors10)[:200])
    ctx10.close()

    ctx11, page11, errors11 = new_page(browser)
    page11.evaluate("() => {window.__chapterFixture=true;window.__failEpisodeOpen=true}")
    page11.click("#libraryBtn");page11.wait_for_selector("#komgaTab:visible");page11.click("#komgaTab")
    page11.wait_for_function("() => document.querySelectorAll('#komgaBrowseList .komgaTile').length===1")
    page11.locator("#komgaBrowseList .komgaTile").first.click()
    page11.wait_for_function("() => document.querySelectorAll('#komgaBrowseList .komgaTile').length===3")
    page11.locator("#komgaBrowseList .komgaTile").first.click()
    page11.wait_for_function("() => !document.querySelector('#comicNextChapter').disabled")
    page11.evaluate("() => {const e=document.querySelector('#comicInterval');e.value='1';e.dispatchEvent(new Event('input'))}")
    page11.click("#comicPlay")
    page11.wait_for_function("() => document.querySelector('#comicChapterText').textContent.includes('下一话无法打开')",timeout=10000)
    calls_after_failure=page11.evaluate("window.__komgaOpenCalls")
    settle(page11,1500)
    check("下一话打开失败后停在末组并显示原因且不重复重试",
          page11.evaluate("window.__qingdu.currentComic.book.name==='合成 Komga 第1话' && window.__qingdu.comicController.state==='ENDED'")
          and page11.evaluate("window.__komgaOpenCalls") == calls_after_failure
          and "合成下一话打开失败" in page11.locator("#comicChapterText").inner_text(),
          f"book={page11.evaluate('window.__qingdu.currentComic.book.name')}, state={page11.evaluate('window.__qingdu.comicController.state')}, calls={calls_after_failure}->{page11.evaluate('window.__komgaOpenCalls')}, prompt={page11.locator('#comicChapterText').inner_text()!r}")
    check("Komga 下一话打开失败没有页面错误", not errors11, "; ".join(errors11)[:200])
    ctx11.close()

    # ---- CODEX-014 library scroll containment and automatic first-page fill ----
    ctx12, page12, errors12 = new_page(browser, init_flags={"__libraryPaginationFixture": "scroll", "__talebookPaginationFixture": "scroll"})
    page12.click("#libraryBtn"); page12.wait_for_selector("#komgaTab:visible"); page12.click("#komgaTab")
    page12.wait_for_function("() => document.querySelectorAll('#komgaBrowseList .komgaTile').length===40")
    check("Komga 系列列表有受约束的纵向滚动区域", page12.evaluate("""() => {const e=document.querySelector('#komgaBrowseList');return e.scrollHeight>e.clientHeight&&getComputedStyle(e).overflowY==='auto'}"""))
    check("Komga 加载更多按钮位于面板可见范围", page12.evaluate("""() => {const p=document.querySelector('#komgaLibraryPane'),b=document.querySelector('#komgaLoadMore'),a=p.getBoundingClientRect(),r=b.getBoundingClientRect();return !b.hidden&&r.top>=a.top&&r.bottom<=a.bottom}"""))
    page12.evaluate("""() => {const e=document.querySelector('#komgaBrowseList');e.scrollTop=e.scrollHeight;e.dispatchEvent(new Event('scroll'))}""")
    page12.wait_for_function("() => document.querySelectorAll('#komgaBrowseList .komgaTile').length===80")
    page12.click("#talebookTab")
    page12.wait_for_function("() => document.querySelectorAll('#libraryBrowseList .libraryBookRow').length===40")
    check("切换书库来源时只有一个面板可见", page12.is_visible("#talebookLibraryPane") and page12.is_hidden("#komgaLibraryPane"))
    check("TaleBook 书籍列表可滚动且加载更多在可视面板内", page12.evaluate("""() => {const p=document.querySelector('#talebookLibraryPane'),e=document.querySelector('#libraryBrowseList'),b=document.querySelector('#libraryLoadMore'),a=p.getBoundingClientRect(),r=b.getBoundingClientRect();return e.scrollHeight>e.clientHeight&&getComputedStyle(e).overflowY==='auto'&&!b.hidden&&r.top>=a.top&&r.bottom<=a.bottom}"""))
    page12.evaluate("""() => {const e=document.querySelector('#libraryBrowseList');e.scrollTop=e.scrollHeight;e.dispatchEvent(new Event('scroll'))}""")
    page12.wait_for_function("() => document.querySelectorAll('#libraryBrowseList .libraryBookRow').length===80")
    page12.click("#komgaTab")
    check("切回 Komga 后只有 Komga 面板可见", page12.is_visible("#komgaLibraryPane") and page12.is_hidden("#talebookLibraryPane"))
    check("分页滚动验收没有页面错误", not errors12, "; ".join(errors12)[:200])
    ctx12.close()

    ctx13, page13, errors13 = new_page(browser, width=700, height=800, init_flags={"__libraryPaginationFixture": "scroll"})
    page13.click("#libraryBtn"); page13.wait_for_selector("#komgaTab:visible"); page13.click("#komgaTab")
    page13.wait_for_function("() => document.querySelectorAll('#komgaBrowseList .komgaTile').length===40")
    check("Komga 720px 以下窄窗口仍可纵向滚动", page13.evaluate("""() => {const e=document.querySelector('#komgaBrowseList');return e.scrollHeight>e.clientHeight&&getComputedStyle(e).overflowY==='auto'}"""))
    ctx13.close()

    ctx14, page14, errors14 = new_page(browser, width=1400, height=900, init_flags={"__libraryPaginationFixture": "small", "__talebookPaginationFixture": "small"})
    page14.click("#libraryBtn")
    page14.wait_for_function("() => window.__talebookListCalls>=2 && document.querySelectorAll('#libraryBrowseList .libraryBookRow').length>2")
    check("1400×900 TaleBook 首屏不足以滚动时自动补载", page14.evaluate("window.__talebookListCalls>=2"))
    page14.click("#komgaTab")
    page14.wait_for_function("() => window.__komgaSeriesCalls>=2 && document.querySelectorAll('#komgaBrowseList .komgaTile').length>2")
    check("1400×900 Komga 首屏不足以滚动时自动补载", page14.evaluate("window.__komgaSeriesCalls>=2"))
    check("大窗口自动补载后只有当前标签面板可见", page14.is_visible("#komgaLibraryPane") and page14.is_hidden("#talebookLibraryPane"))
    ctx14.close()

    def comic_images_inside_stage(page):
        return page.evaluate("""() => {const s=document.querySelector('#comicStage').getBoundingClientRect();const imgs=[...document.querySelectorAll('#comicStage .comicSpread img:not([hidden])')];return imgs.length>0&&imgs.every(i=>{const r=i.getBoundingClientRect();return r.left>=s.left-1&&r.top>=s.top-1&&r.right<=s.right+1&&r.bottom<=s.bottom+1})}""")

    ctx15, page15, errors15 = new_page(browser, width=1280, height=800, init_flags={"__comicLargeFixture": True})
    page15.evaluate("window.__nextPick='/synthetic/large-local.cbz'")
    page15.click("#openBtn"); page15.wait_for_function("() => !document.querySelector('#comicViewer').hidden && document.querySelector('#comicStage img')?.complete")
    check("本地 4000×5800 封面在 1280×800 舞台内完整显示", comic_images_inside_stage(page15))
    page15.click("#comicNext"); page15.wait_for_function("() => window.__qingdu.comicController.index===1 && document.querySelectorAll('#comicStage .comicSpread[data-group=\"1\"] img').length===2")
    check("本地 2800×4059 双页组在 1280×800 舞台内完整显示", comic_images_inside_stage(page15))
    page15.set_viewport_size({"width": 1440, "height": 900}); settle(page15, 250)
    check("本地漫画窗口缩放后双页组重新适配 1440×900", comic_images_inside_stage(page15))
    page15.click("#comicNext"); page15.wait_for_function("() => window.__qingdu.comicController.index===2")
    check("本地 2560×1707 宽图组在 1440×900 舞台内完整显示", comic_images_inside_stage(page15))
    page15.set_viewport_size({"width": 1280, "height": 800}); settle(page15, 250)
    check("本地漫画窗口缩放后宽图组重新适配 1280×800", comic_images_inside_stage(page15))
    check("本地大图漫画验收没有页面错误", not errors15, "; ".join(errors15)[:200])
    ctx15.close()

    ctx16, page16, errors16 = new_page(browser, width=1280, height=800, init_flags={"__comicLargeFixture": True})
    page16.click("#libraryBtn"); page16.wait_for_selector("#komgaTab:visible"); page16.click("#komgaTab")
    page16.wait_for_function("() => document.querySelectorAll('#komgaBrowseList .komgaTile').length===1")
    page16.locator("#komgaBrowseList .komgaTile").first.click()
    page16.wait_for_function("() => document.querySelectorAll('#komgaBrowseList .komgaTile').length===3")
    page16.locator("#komgaBrowseList .komgaTile").first.click()
    page16.wait_for_function("() => !document.querySelector('#comicViewer').hidden && document.querySelector('#comicStage img')?.complete")
    check("Komga 4000×5800 封面在 1280×800 舞台内完整显示", comic_images_inside_stage(page16))
    page16.click("#comicNext"); page16.wait_for_function("() => window.__qingdu.comicController.index===1 && document.querySelectorAll('#comicStage .comicSpread[data-group=\"1\"] img').length===2")
    check("Komga 2800×4059 双页组在 1280×800 舞台内完整显示", comic_images_inside_stage(page16))
    page16.set_viewport_size({"width": 1440, "height": 900}); settle(page16, 250)
    check("Komga 漫画窗口缩放后双页组重新适配 1440×900", comic_images_inside_stage(page16))
    page16.click("#comicNext"); page16.wait_for_function("() => window.__qingdu.comicController.index===2")
    check("Komga 2560×1707 宽图组在 1440×900 舞台内完整显示", comic_images_inside_stage(page16))
    page16.set_viewport_size({"width": 1280, "height": 800}); settle(page16, 250)
    check("Komga 漫画窗口缩放后宽图组重新适配 1280×800", comic_images_inside_stage(page16))
    check("Komga 大图漫画验收没有页面错误", not errors16, "; ".join(errors16)[:200])
    ctx16.close()


if __name__ == "__main__":
    main()
