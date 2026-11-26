#!/usr/bin/env python3
"""Generate synthetic TXT decoder fixtures for CODEX-001 (no copyrighted text)."""

from __future__ import annotations

import argparse
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile
import struct
import zlib
import shutil
import subprocess

ROOT = Path(__file__).resolve().parents[1]
FIXTURES = ROOT / "tests" / "fixtures"
RELEASE = ROOT / "release"
TEXT = "轻读合成测试文本。中文编码与换行测试。\nUnicode 辅助平面字符：𠮷。\n"


def write_fixtures() -> None:
    FIXTURES.mkdir(parents=True, exist_ok=True)
    (FIXTURES / "utf8.txt").write_bytes(TEXT.encode("utf-8"))
    (FIXTURES / "utf8-bom.txt").write_bytes(b"\xef\xbb\xbf" + TEXT.encode("utf-8"))
    (FIXTURES / "gbk.txt").write_bytes("轻读合成测试文本。GBK 编码。\n".encode("gbk"))
    (FIXTURES / "gb18030.txt").write_bytes(TEXT.encode("gb18030"))
    (FIXTURES / "utf16le.txt").write_bytes(b"\xff\xfe" + TEXT.encode("utf-16le"))
    (FIXTURES / "utf16be.txt").write_bytes(b"\xfe\xff" + TEXT.encode("utf-16be"))
    (FIXTURES / "crlf.txt").write_bytes("第一行\r\n第二行\r\n".encode("utf-8"))
    (FIXTURES / "empty.txt").write_bytes(b"")
    (FIXTURES / "binary-pseudo.txt").write_bytes(b"TXT\x00\x01\x02\xff\x10synthetic binary fixture")
    epub_dir = FIXTURES / "epub"
    epub_dir.mkdir(parents=True, exist_ok=True)
    def epub(name: str, chapters: list[tuple[str, bytes]], *, spine: list[str] | None = None,
             title: str = "轻读合成 EPUB", non_linear: set[str] | None = None,
             encryption: str | None = None) -> None:
        manifest = "".join(f'<item id="{key}" href="{key}.xhtml" media-type="application/xhtml+xml"/>' for key, _ in chapters)
        refs = spine or [key for key, _ in chapters]
        spine_xml = "".join(f'<itemref idref="{key}"' + (' linear="no"' if non_linear and key in non_linear else '') + '/>' for key in refs)
        opf = f'''<?xml version="1.0" encoding="UTF-8"?><package><metadata><dc:title>{title}</dc:title></metadata><manifest>{manifest}</manifest><spine>{spine_xml}</spine></package>'''
        with ZipFile(epub_dir / name, "w", ZIP_DEFLATED) as z:
            z.writestr("mimetype", "application/epub+zip", compress_type=0)
            z.writestr("META-INF/container.xml", '<container><rootfiles><rootfile full-path="OEBPS/content.opf"/></rootfiles></container>')
            z.writestr("OEBPS/content.opf", opf)
            for key, content in chapters:
                z.writestr(f"OEBPS/{key}.xhtml", content)
            if encryption:
                z.writestr("META-INF/encryption.xml", f'<encryption><EncryptedData><CipherData><CipherReference URI="OEBPS/{encryption}.xhtml"/></CipherData></EncryptedData></encryption>')
    c1='<html><head><title>skip</title></head><body><h1>第一章</h1><p>合成内容 &amp;安全</p><div>段落二</div></body></html>'.encode()
    c2='<html><body><p>第二章内容</p></body></html>'.encode()
    epub("01-normal.epub", [("ch1", c1), ("ch2", c2)])
    epub("02-reversed.epub", [("z-last", c1), ("a-first", c2)], spine=["a-first", "z-last"])
    epub("03-malformed.xhtml.epub", [("ch1", '<html><body><p>甲&nbsp;乙 &amp; &#x4e2d;</p><p>未闭合'.encode())])
    epub("04-nonlinear.epub", [("main", c1), ("extra", '<html><body><p>不得出现</p></body></html>'.encode())], non_linear={"extra"})
    epub("05-empty.epub", [("empty", b'<html><body></body></html>'), ("text", c1)])
    gbk = '<?xml version="1.0" encoding="GBK"?><html><body><p>中文章节合成文本</p></body></html>'.encode("gbk")
    epub("06-gbk.epub", [("ch1", gbk)])
    epub("07-damaged-chapter.epub", [("bad", b'<html><body><![CDATA[broken'), ("good", c1)])
    epub("08-drm.epub", [("secret", c1)], encryption="secret")
    (epub_dir / "09-json.epub").write_text('{"err":"fake epub"}', encoding="utf-8")
    epub("10-zip-bomb.epub", [("huge", b"A" * 1024)])
    # Keep the test archive tiny while declaring one entry over the 50 MiB guard.
    bomb_path = epub_dir / "10-zip-bomb.epub"
    archive = bytearray(bomb_path.read_bytes())
    for signature, name_offset, name_len_offset, size_offset in (
        (b"PK\x03\x04", 30, 26, 22), (b"PK\x01\x02", 46, 28, 24)
    ):
        cursor = 0
        while True:
            cursor = archive.find(signature, cursor)
            if cursor < 0:
                break
            name_len = struct.unpack_from("<H", archive, cursor + name_len_offset)[0]
            extra_offset = cursor + (28 if signature == b"PK\x03\x04" else 30)
            extra_len = struct.unpack_from("<H", archive, extra_offset)[0]
            name = bytes(archive[cursor + name_offset:cursor + name_offset + name_len]).decode("utf-8")
            if name == "OEBPS/huge.xhtml":
                struct.pack_into("<I", archive, cursor + size_offset, 51 * 1024 * 1024)
            cursor += 4
    bomb_path.write_bytes(archive)
    print(f"Wrote 10 synthetic EPUB fixtures to {epub_dir}")
    print(f"Wrote 9 synthetic fixtures to {FIXTURES}")

    comic_dir = FIXTURES / "comic"
    comic_dir.mkdir(parents=True, exist_ok=True)
    def png(width: int, height: int, color: tuple[int, int, int]) -> bytes:
        def chunk(kind: bytes, data: bytes) -> bytes:
            return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data) & 0xffffffff)
        scanline = b"\0" + bytes(color) * width
        raw = scanline * height
        return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b"")
    with ZipFile(comic_dir / "synthetic.cbz", "w", ZIP_DEFLATED) as z:
        z.writestr("00-cover.jpg", png(1200, 800, (220, 40, 40)))
        z.writestr("page/1.png", png(600, 900, (30, 80, 170)))
        z.writestr("page/2.jpg", png(600, 900, (40, 170, 80)))
        z.writestr("page/10.webp", png(600, 900, (40, 150, 170)))
        z.writestr("page/11.png", png(600, 900, (170, 80, 40)))
        z.writestr("page/12-wide.png", png(1200, 800, (90, 70, 180)))
        z.writestr("page/13-wide.png", png(1200, 800, (180, 100, 40)))
        z.writestr("page/14.png", png(600, 900, (100, 120, 70)))
        z.writestr(".hidden/hidden.png", png(10, 10, (1, 1, 1)))
        z.writestr("__MACOSX/._noise.png", b"junk")
        z.writestr("Thumbs.db", b"junk")
        z.writestr("page/15.png", b"damaged synthetic image")
        z.writestr("卷1/3.png", png(600, 900, (70, 120, 150)))
        z.writestr("卷2/4.png", png(600, 900, (120, 70, 150)))
        z.writestr("page/16.gif", b"GIF89a" + struct.pack("<HH", 320, 480))
        z.writestr(".DS_Store", b"synthetic metadata")
        z.writestr("desktop.ini", b"synthetic metadata")
        z.writestr("notes.txt", b"synthetic note")
    with ZipFile(comic_dir / "empty.cbz", "w") as z:
        z.writestr("readme.txt", "no images")
    (comic_dir / "fake.cbz").write_text("not an archive", encoding="utf-8")
    rar = shutil.which("rar")
    if rar:
        rar_page = comic_dir / "rar-page.png"
        rar_page.write_bytes(png(600, 900, (30, 80, 170)))
        subprocess.run([rar, "a", str(comic_dir / "synthetic.cbr"), str(rar_page)], check=True, stdout=subprocess.DEVNULL)
        rar_page.unlink()
    print(f"Wrote synthetic comic fixtures to {comic_dir}" + (" (RAR included)" if rar else " (RAR skipped: rar command unavailable)"))


def write_large(size_mb: int) -> None:
    if size_mb not in (20, 50):
        raise ValueError("--large-size must be 20 or 50")
    RELEASE.mkdir(parents=True, exist_ok=True)
    path = RELEASE / f"synthetic-{size_mb}mb.txt"
    line = "轻读长文件性能测试合成内容。\n".encode("utf-8")
    block = line * max(1, 1024 * 1024 // len(line))
    remaining = size_mb * 1024 * 1024
    with path.open("wb") as output:
        while remaining:
            chunk = block[:remaining]
            output.write(chunk)
            remaining -= len(chunk)
    print(f"Wrote {path.stat().st_size} bytes to {path} (release/ is ignored)")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--large-size", type=int, choices=(20, 50), help="also write a large synthetic file to release/")
    args = parser.parse_args()
    write_fixtures()
    if args.large_size:
        write_large(args.large_size)


if __name__ == "__main__":
    main()
