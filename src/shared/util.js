export const FONT_PRESETS = {
  song: '"Songti SC", "STSong", "SimSun", "Noto Serif CJK SC", serif',
  hei: '"PingFang SC", "Hiragino Sans GB", "Microsoft YaHei", "Noto Sans CJK SC", sans-serif',
  kai: '"Kaiti SC", "STKaiti", "KaiTi", "BiauKai", serif',
  fang: '"STFangsong", "FangSong", "FangSong_GB2312", serif',
};

/** Return a safely quoted CSS font-family value; never treat user text as stylesheet source. */
export function fontFamilyCss(id, custom = "") {
  if (FONT_PRESETS[id]) return FONT_PRESETS[id];
  if (id === "custom") {
    const name = String(custom).replace(/[;{}\r\n]/g, "").slice(0, 60).trim();
    if (!name) return FONT_PRESETS.song;
    return `"${name.replace(/\\/g, "\\\\").replace(/\"/g, "\\\"")}", serif`;
  }
  if (/^user:[0-9a-f]{16}$/.test(id)) return `"QingDuUser-${id.slice(5)}", serif`;
  return FONT_PRESETS.song;
}

export const clamp = (v, min, max) => Math.min(max, Math.max(min, v));

/** 正在文字输入的元素不应被空格快捷键劫持。滑块、按钮不算。 */
export function isTextEntry(el) {
  if (!el || !el.tagName) return false;
  const tag = el.tagName.toUpperCase();
  if (tag === "TEXTAREA" || tag === "SELECT") return true;
  if (el.isContentEditable) return true;
  if (tag === "INPUT") {
    const type = (el.getAttribute("type") || "text").toLowerCase();
    return !["range", "button", "checkbox", "radio", "submit", "reset", "file", "color"].includes(type);
  }
  return false;
}

export function formatBytes(n) {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
  return `${(n / (1024 * 1024)).toFixed(2)} MB`;
}
