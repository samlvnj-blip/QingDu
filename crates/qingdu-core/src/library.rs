//! 阅读历史、每本书独立进度、设置与正文缓存的持久化。
//!
//! 存储布局（位于应用数据目录下的 `library/`）：
//! - `library.json`   书籍元数据 + 进度
//! - `settings.json`  全局阅读偏好
//! - `texts/*.txt`    已解码、已统一换行的正文缓存（可单独清理，不影响历史记录）
//!
//! 所有写入都是「写临时文件 → fsync → 原子 rename」，进程崩溃不会留下半截文件。
//! 历史与缓存解耦：清缓存只删 `texts/`，历史和进度保留。

use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{de::Deserializer, Deserialize, Serialize};

use crate::decode::{self, DecodeError};

/// 历史最多保留的书数，超出后丢弃最久未读的（连同缓存）。
pub const MAX_HISTORY: usize = 100;
/// 单个文件大小上限。
pub const MAX_FILE_BYTES: u64 = 200 * 1024 * 1024;

#[derive(Debug)]
pub enum LibraryError {
    Io(String),
    NotFound,
    /// 缓存已被清理且原文件找不到：需要用户重新选择文件
    NeedRelocate(String),
    RemoteCacheMissing(String),
    NotText,
    TooLarge,
    UnsupportedFormat,
}

impl fmt::Display for LibraryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LibraryError::Io(m) => write!(f, "读写失败：{m}"),
            LibraryError::NotFound => write!(f, "没有找到这条阅读记录"),
            LibraryError::NeedRelocate(name) => write!(
                f,
                "「{name}」的缓存已清理，原文件也找不到了，请重新选择这本书的 TXT 文件"
            ),
            LibraryError::RemoteCacheMissing(name) => {
                write!(f, "TaleBook 书籍「{name}」的离线缓存已清理")
            }
            LibraryError::NotText => write!(f, "这个文件看起来不是文本文件"),
            LibraryError::TooLarge => write!(f, "文件超过 200 MB，暂不支持"),
            LibraryError::UnsupportedFormat => write!(f, "目前只支持 TXT 文件"),
        }
    }
}

impl std::error::Error for LibraryError {}

impl From<std::io::Error> for LibraryError {
    fn from(e: std::io::Error) -> Self {
        LibraryError::Io(e.to_string())
    }
}

impl From<DecodeError> for LibraryError {
    fn from(_: DecodeError) -> Self {
        LibraryError::NotText
    }
}

pub type Result<T> = std::result::Result<T, LibraryError>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BookMeta {
    /// 稳定身份。本地书为 `local:<内容哈希>`；后续书库来源会带各自前缀。
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default)]
    pub remote: Option<RemoteRef>,
    /// 来源类型，目前只有 "local"
    #[serde(default = "default_source")]
    pub source: String,
    /// 本地文件路径（用于缓存被清理后重新读取）
    #[serde(default)]
    pub path: Option<String>,
    pub encoding: String,
    #[serde(default)]
    pub size_bytes: u64,
    /// 最近阅读时间，毫秒时间戳
    #[serde(default)]
    pub last_opened: u64,
    /// 0..=1，仅用于历史列表展示
    #[serde(default)]
    pub progress: f64,
    /// 阅读位置锚点：已统一换行的显示文本里的 UTF-16 码元偏移。
    /// 字号、窗口宽度变化后据此重新定位，而不是依赖像素。
    #[serde(default)]
    pub anchor: u64,
    #[serde(default = "default_book_kind")]
    pub kind: String,
    #[serde(default)]
    pub comic: Option<ComicProgress>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComicProgress {
    pub page: u32,
    pub direction: String,
    pub cover_single: bool,
    pub page_count: u32,
}
fn default_book_kind() -> String {
    "novel".into()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteRef {
    pub server_id: String,
    pub book_id: String,
    pub format: String,
}

fn default_source() -> String {
    "local".to_string()
}

/// 前端看到的历史条目：元数据 + 当前是否还能打开
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BookEntry {
    #[serde(flatten)]
    pub meta: BookMeta,
    /// 正文缓存是否存在
    pub cached: bool,
    /// 能否直接打开（有缓存，或原文件仍在原路径）
    pub available: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenedBook {
    pub book: BookEntry,
    pub text: String,
    /// 解码时是否有无法识别的字节
    pub lossy: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    /// 自动滚动速度，像素/秒
    pub speed: u32,
    pub font_size: u32,
    /// 全文下划线，默认开启
    pub underline: bool,
    /// 启动时恢复最近阅读的书
    pub reopen_last: bool,
    /// 正文排版模式：smart 或 original
    pub layout_mode: String,
    pub line_height: f32,
    pub para_gap: f32,
    pub indent: bool,
    pub font_family: String,
    pub font_custom: String,
    pub font_bold: bool,
    pub theme: String,
    pub ad_filter: bool,
    pub ad_words: Vec<String>,
    pub ad_allow: BTreeMap<String, Vec<String>>,
    pub comic_interval_ms: u32,
    /// 自动翻组到结尾后播放同系列下一话。
    pub comic_auto_next: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct SettingsWire {
    speed: u32,
    font_size: u32,
    underline: bool,
    reopen_last: bool,
    layout_mode: String,
    line_height: f32,
    para_gap: f32,
    indent: bool,
    font_family: String,
    font_custom: String,
    font_bold: bool,
    theme: String,
    ad_filter: bool,
    ad_words: Vec<String>,
    ad_allow: BTreeMap<String, Vec<String>>,
    comic_interval_ms: Option<u32>,
    comic_interval_secs: Option<u32>,
    comic_auto_next: bool,
}

impl Default for SettingsWire {
    fn default() -> Self {
        let defaults = Settings::default();
        Self {
            speed: defaults.speed,
            font_size: defaults.font_size,
            underline: defaults.underline,
            reopen_last: defaults.reopen_last,
            layout_mode: defaults.layout_mode,
            line_height: defaults.line_height,
            para_gap: defaults.para_gap,
            indent: defaults.indent,
            font_family: defaults.font_family,
            font_custom: defaults.font_custom,
            font_bold: defaults.font_bold,
            theme: defaults.theme,
            ad_filter: defaults.ad_filter,
            ad_words: defaults.ad_words,
            ad_allow: defaults.ad_allow,
            comic_interval_ms: None,
            comic_interval_secs: None,
            comic_auto_next: defaults.comic_auto_next,
        }
    }
}

impl<'de> Deserialize<'de> for Settings {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let wire = SettingsWire::deserialize(deserializer)?;
        let comic_interval_ms = wire
            .comic_interval_ms
            .or_else(|| {
                wire.comic_interval_secs
                    .map(|secs| secs.saturating_mul(1000))
            })
            .unwrap_or(3000);
        Ok(Self {
            speed: wire.speed,
            font_size: wire.font_size,
            underline: wire.underline,
            reopen_last: wire.reopen_last,
            layout_mode: wire.layout_mode,
            line_height: wire.line_height,
            para_gap: wire.para_gap,
            indent: wire.indent,
            font_family: wire.font_family,
            font_custom: wire.font_custom,
            font_bold: wire.font_bold,
            theme: wire.theme,
            ad_filter: wire.ad_filter,
            ad_words: wire.ad_words,
            ad_allow: wire.ad_allow,
            comic_interval_ms,
            comic_auto_next: wire.comic_auto_next,
        })
    }
}

fn default_font_family() -> String {
    "song".into()
}
fn default_theme() -> String {
    "system".into()
}
fn default_ad_filter() -> bool {
    true
}
impl Default for Settings {
    fn default() -> Self {
        Settings {
            speed: 30,
            font_size: 20,
            underline: true,
            reopen_last: true,
            layout_mode: "smart".into(),
            line_height: 2.0,
            para_gap: 0.6,
            indent: true,
            font_family: default_font_family(),
            font_custom: String::new(),
            font_bold: false,
            theme: default_theme(),
            ad_filter: default_ad_filter(),
            ad_words: Vec::new(),
            ad_allow: BTreeMap::new(),
            comic_interval_ms: 3000,
            comic_auto_next: true,
        }
    }
}

impl Settings {
    pub const SPEED_RANGE: (u32, u32) = (1, 300);
    pub const FONT_RANGE: (u32, u32) = (12, 60);

    pub fn sanitized(mut self) -> Self {
        self.speed = self.speed.clamp(Self::SPEED_RANGE.0, Self::SPEED_RANGE.1);
        self.comic_interval_ms =
            ((self.comic_interval_ms.saturating_add(250) / 500) * 500).clamp(1000, 6000);
        self.font_size = self.font_size.clamp(Self::FONT_RANGE.0, Self::FONT_RANGE.1);
        if self.layout_mode != "original" {
            self.layout_mode = "smart".into();
        }
        if !["song", "hei", "kai", "fang", "custom"].contains(&self.font_family.as_str())
            && !self.font_family.strip_prefix("user:").is_some_and(|id| {
                id.len() == 16
                    && id
                        .bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            })
        {
            self.font_family = default_font_family();
        }
        self.font_custom = self
            .font_custom
            .chars()
            .filter(|c| !matches!(c, '\n' | '\r'))
            .take(60)
            .collect();
        if !["system", "light", "dark"].contains(&self.theme.as_str()) {
            self.theme = default_theme();
        }
        let mut seen_words = HashSet::new();
        self.ad_words = self
            .ad_words
            .into_iter()
            .filter_map(|word| {
                let word = word.trim().to_string();
                let len = word.chars().count();
                (len > 0 && len <= 30 && seen_words.insert(word.clone())).then_some(word)
            })
            .take(50)
            .collect();
        for words in self.ad_allow.values_mut() {
            let mut seen_lines = HashSet::new();
            words.retain(|line| seen_lines.insert(line.clone()));
            words.truncate(200);
        }
        self.ad_allow.retain(|_, lines| !lines.is_empty());
        self.line_height = if self.line_height.is_finite() {
            self.line_height.clamp(1.4, 2.6)
        } else {
            2.0
        };
        self.para_gap = if self.para_gap.is_finite() {
            self.para_gap.clamp(0.0, 1.6)
        } else {
            0.6
        };
        self
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct LibraryFile {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    books: Vec<BookMeta>,
}

pub struct Library {
    dir: PathBuf,
}

impl Library {
    pub fn open(dir: impl Into<PathBuf>) -> Result<Library> {
        let dir = dir.into();
        fs::create_dir_all(dir.join("texts"))?;
        Ok(Library { dir })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    // ---------- 设置 ----------

    pub fn settings(&self) -> Settings {
        fs::read(self.dir.join("settings.json"))
            .ok()
            .and_then(|b| serde_json::from_slice::<Settings>(&b).ok())
            .unwrap_or_default()
            .sanitized()
    }

    pub fn save_settings(&self, s: Settings) -> Result<Settings> {
        let s = s.sanitized();
        let data = serde_json::to_vec_pretty(&s).map_err(|e| LibraryError::Io(e.to_string()))?;
        atomic_write(&self.dir.join("settings.json"), &data)?;
        Ok(s)
    }

    // ---------- 历史 ----------

    /// 最近阅读在前
    pub fn list(&self) -> Vec<BookEntry> {
        let mut books = self.load_books();
        books.sort_by(|a, b| b.last_opened.cmp(&a.last_opened));
        books.into_iter().map(|m| self.entry(m)).collect()
    }

    pub fn get(&self, id: &str) -> Option<BookEntry> {
        self.load_books()
            .into_iter()
            .find(|b| b.id == id)
            .map(|m| self.entry(m))
    }

    pub fn remove(&self, id: &str) -> Result<()> {
        let mut books = self.load_books();
        books.retain(|b| b.id != id);
        self.store_books(&books)?;
        let _ = fs::remove_file(self.text_path(id));
        Ok(())
    }

    /// 清空全部历史（含缓存）
    pub fn clear(&self) -> Result<()> {
        self.store_books(&[])?;
        self.remove_all_texts();
        Ok(())
    }

    /// 只清理正文缓存，历史和进度保留。返回释放的字节数。
    pub fn clear_text_cache(&self) -> u64 {
        let freed = self.cache_bytes();
        self.remove_all_texts();
        freed
    }

    pub fn cache_bytes(&self) -> u64 {
        fs::read_dir(self.dir.join("texts"))
            .map(|rd| {
                rd.filter_map(|e| e.ok())
                    .filter_map(|e| e.metadata().ok())
                    .map(|m| m.len())
                    .sum()
            })
            .unwrap_or(0)
    }

    // ---------- 打开 ----------

    /// 读取用户选择的本地 TXT：解码 → 计算身份 → 写缓存与历史。
    pub fn read_and_import(&self, path: &str, now_ms: u64) -> Result<OpenedBook> {
        let p = Path::new(path);
        let ext_ok = p
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| matches!(e.to_ascii_lowercase().as_str(), "txt" | "text"))
            .unwrap_or(false);
        if !ext_ok {
            return Err(LibraryError::UnsupportedFormat);
        }
        if fs::metadata(p)?.len() > MAX_FILE_BYTES {
            return Err(LibraryError::TooLarge);
        }
        let bytes = fs::read(p)?;
        let name = p
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "未命名.txt".to_string());
        self.import_bytes(&name, Some(path), &bytes, now_ms)
    }

    pub fn import_bytes(
        &self,
        name: &str,
        path: Option<&str>,
        bytes: &[u8],
        now_ms: u64,
    ) -> Result<OpenedBook> {
        let decoded = decode::decode_text(bytes)?;
        let id = decode::book_id_for_local_bytes(bytes);
        let existing = self.load_books().into_iter().find(|b| b.id == id);

        let encoding = if decoded.lossy {
            format!("{}（含无法识别字符）", decoded.encoding)
        } else {
            decoded.encoding.to_string()
        };
        let meta = BookMeta {
            id: id.clone(),
            name: name.to_string(),
            author: None,
            remote: None,
            source: "local".to_string(),
            path: path
                .map(str::to_string)
                .or_else(|| existing.as_ref().and_then(|e| e.path.clone())),
            encoding,
            size_bytes: bytes.len() as u64,
            last_opened: now_ms,
            progress: existing.as_ref().map(|e| e.progress).unwrap_or(0.0),
            anchor: existing.as_ref().map(|e| e.anchor).unwrap_or(0),
            kind: "novel".into(),
            comic: None,
        };

        atomic_write(&self.text_path(&id), decoded.text.as_bytes())?;
        self.upsert(meta.clone())?;
        Ok(OpenedBook {
            book: self.entry(meta),
            text: decoded.text,
            lossy: decoded.lossy,
        })
    }

    pub fn import_remote_text(
        &self,
        id: String,
        name: String,
        author: Option<String>,
        format_label: String,
        text: String,
        remote: RemoteRef,
        now_ms: u64,
    ) -> Result<OpenedBook> {
        let existing = self.load_books().into_iter().find(|b| b.id == id);
        let meta = BookMeta {
            id: id.clone(),
            name,
            author,
            remote: Some(remote),
            source: "talebook".into(),
            path: None,
            encoding: format_label,
            size_bytes: text.len() as u64,
            last_opened: now_ms,
            progress: existing.as_ref().map(|b| b.progress).unwrap_or(0.0),
            anchor: existing.as_ref().map(|b| b.anchor).unwrap_or(0),
            kind: "novel".into(),
            comic: None,
        };
        atomic_write(&self.text_path(&id), text.as_bytes())?;
        self.upsert(meta.clone())?;
        Ok(OpenedBook {
            book: self.entry(meta),
            text,
            lossy: false,
        })
    }

    /// 从历史恢复：优先用缓存；缓存没了就从原路径重新读取；都不行则要求用户重新定位。
    pub fn open_cached(&self, id: &str, now_ms: u64) -> Result<OpenedBook> {
        let entry = self.get(id).ok_or(LibraryError::NotFound)?;
        if let Ok(text) = fs::read_to_string(self.text_path(id)) {
            let mut meta = entry.meta;
            meta.last_opened = now_ms;
            self.upsert(meta.clone())?;
            return Ok(OpenedBook {
                book: self.entry(meta),
                text,
                lossy: false,
            });
        }
        if entry.meta.source == "talebook" {
            return Err(LibraryError::RemoteCacheMissing(entry.meta.name));
        }
        if let Some(p) = entry.meta.path.as_deref() {
            if Path::new(p).is_file() {
                return self.read_and_import(p, now_ms);
            }
        }
        Err(LibraryError::NeedRelocate(entry.meta.name))
    }

    /// 保存阅读位置。`anchor` 是显示文本的 UTF-16 码元偏移。
    pub fn save_progress(&self, id: &str, progress: f64, anchor: u64, now_ms: u64) -> Result<()> {
        let mut books = self.load_books();
        let book = books
            .iter_mut()
            .find(|b| b.id == id)
            .ok_or(LibraryError::NotFound)?;
        book.progress = if progress.is_finite() {
            progress.clamp(0.0, 1.0)
        } else {
            0.0
        };
        book.anchor = anchor;
        book.last_opened = now_ms;
        self.store_books(&books)
    }

    pub fn register_comic(
        &self,
        id: String,
        name: String,
        path: String,
        page_count: u32,
        now_ms: u64,
    ) -> Result<BookEntry> {
        let old = self.load_books().into_iter().find(|b| b.id == id);
        let mut meta = old.unwrap_or(BookMeta {
            id: id.clone(),
            name: name.clone(),
            author: None,
            remote: None,
            source: "local".into(),
            path: Some(path.clone()),
            encoding: "漫画压缩包".into(),
            size_bytes: fs::metadata(&path).map(|m| m.len()).unwrap_or(0),
            last_opened: now_ms,
            progress: 0.0,
            anchor: 0,
            kind: "comic".into(),
            comic: None,
        });
        meta.name = name;
        meta.path = Some(path);
        meta.last_opened = now_ms;
        meta.kind = "comic".into();
        meta.encoding = "漫画压缩包".into();
        let oldcomic = meta.comic.take();
        meta.comic = Some(ComicProgress {
            page: oldcomic
                .as_ref()
                .map(|c| c.page)
                .unwrap_or(0)
                .min(page_count.saturating_sub(1)),
            direction: oldcomic
                .as_ref()
                .map(|c| c.direction.clone())
                .unwrap_or_else(|| "ltr".into()),
            cover_single: oldcomic.as_ref().map(|c| c.cover_single).unwrap_or(true),
            page_count,
        });
        self.upsert(meta.clone())?;
        Ok(self.entry(meta))
    }
    pub fn register_remote_comic(
        &self,
        id: String,
        name: String,
        server_id: String,
        book_id: String,
        page_count: u32,
        now_ms: u64,
    ) -> Result<BookEntry> {
        let old = self.load_books().into_iter().find(|b| b.id == id);
        let mut meta = old.unwrap_or(BookMeta {
            id: id.clone(),
            name: name.clone(),
            author: None,
            remote: Some(RemoteRef {
                server_id: server_id.clone(),
                book_id: book_id.clone(),
                format: "komga".into(),
            }),
            source: "komga".into(),
            path: None,
            encoding: "Komga 漫画".into(),
            size_bytes: 0,
            last_opened: now_ms,
            progress: 0.0,
            anchor: 0,
            kind: "comic".into(),
            comic: None,
        });
        meta.name = name;
        meta.remote = Some(RemoteRef {
            server_id,
            book_id,
            format: "komga".into(),
        });
        meta.source = "komga".into();
        meta.path = None;
        meta.kind = "comic".into();
        meta.encoding = "Komga 漫画".into();
        meta.last_opened = now_ms;
        let oldcomic = meta.comic.take();
        meta.comic = Some(ComicProgress {
            page: oldcomic
                .as_ref()
                .map(|x| x.page)
                .unwrap_or(0)
                .min(page_count.saturating_sub(1)),
            direction: oldcomic
                .as_ref()
                .map(|x| x.direction.clone())
                .unwrap_or_else(|| "ltr".into()),
            cover_single: oldcomic.as_ref().map(|x| x.cover_single).unwrap_or(true),
            page_count,
        });
        self.upsert(meta.clone())?;
        Ok(self.entry(meta))
    }
    pub fn save_comic_progress(
        &self,
        id: &str,
        page: u32,
        direction: &str,
        cover_single: bool,
        now_ms: u64,
    ) -> Result<()> {
        let mut books = self.load_books();
        let book = books
            .iter_mut()
            .find(|b| b.id == id)
            .ok_or(LibraryError::NotFound)?;
        if book.kind != "comic" {
            return Err(LibraryError::NotFound);
        }
        let page_count = book.comic.as_ref().map(|c| c.page_count).unwrap_or(0);
        let page = page.min(page_count.saturating_sub(1));
        book.comic = Some(ComicProgress {
            page,
            direction: if direction == "rtl" { "rtl" } else { "ltr" }.into(),
            cover_single,
            page_count,
        });
        book.progress = if page_count == 0 {
            0.0
        } else {
            page as f64 / page_count as f64
        };
        book.last_opened = now_ms;
        self.store_books(&books)
    }

    // ---------- 内部 ----------

    fn entry(&self, meta: BookMeta) -> BookEntry {
        let cached = self.text_path(&meta.id).is_file();
        let available = cached
            || meta
                .path
                .as_deref()
                .map(|p| Path::new(p).is_file())
                .unwrap_or(false);
        BookEntry {
            meta,
            cached,
            available,
        }
    }

    fn upsert(&self, meta: BookMeta) -> Result<()> {
        let mut books = self.load_books();
        books.retain(|b| b.id != meta.id);
        books.push(meta);
        books.sort_by(|a, b| b.last_opened.cmp(&a.last_opened));
        if books.len() > MAX_HISTORY {
            for dropped in books.split_off(MAX_HISTORY) {
                let _ = fs::remove_file(self.text_path(&dropped.id));
            }
        }
        self.store_books(&books)
    }

    fn library_path(&self) -> PathBuf {
        self.dir.join("library.json")
    }

    fn load_books(&self) -> Vec<BookMeta> {
        let path = self.library_path();
        let Ok(bytes) = fs::read(&path) else {
            return Vec::new();
        };
        match serde_json::from_slice::<LibraryFile>(&bytes) {
            Ok(f) => f.books,
            Err(_) => {
                // 文件损坏：保留现场供排查，从空历史重新开始，不让应用无法启动。
                let backup = self.dir.join(format!(
                    "library.json.corrupt-{}",
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_millis())
                        .unwrap_or(0)
                ));
                let _ = fs::rename(&path, backup);
                Vec::new()
            }
        }
    }

    fn store_books(&self, books: &[BookMeta]) -> Result<()> {
        let file = LibraryFile {
            version: 1,
            books: books.to_vec(),
        };
        let data = serde_json::to_vec_pretty(&file).map_err(|e| LibraryError::Io(e.to_string()))?;
        atomic_write(&self.library_path(), &data)?;
        Ok(())
    }

    fn text_path(&self, id: &str) -> PathBuf {
        // id 来自前端，文件名里只允许字母数字和 _ -，避免路径穿越与 Windows 非法字符（如 ':'）。
        let safe: String = id
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        self.dir.join("texts").join(format!("{safe}.txt"))
    }

    fn remove_all_texts(&self) {
        if let Ok(rd) = fs::read_dir(self.dir.join("texts")) {
            for e in rd.flatten() {
                let _ = fs::remove_file(e.path());
            }
        }
    }
}

fn atomic_write(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
    }
    fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn lib() -> (TempDir, Library) {
        let dir = tempfile::tempdir().unwrap();
        let lib = Library::open(dir.path().join("library")).unwrap();
        (dir, lib)
    }

    const A: &str = "第一章\n甲书的内容。\n";
    const B: &str = "第一章\n乙书的内容，完全不同。\n";

    #[test]
    fn comic_metadata_defaults_and_progress_roundtrip() {
        let (dir, lib) = lib();
        let path = dir.path().join("book.cbz");
        fs::write(&path, b"synthetic").unwrap();
        let entry = lib
            .register_comic(
                "local:0123456789abcdef0123456789abcdef".into(),
                "漫画".into(),
                path.to_string_lossy().into_owned(),
                9,
                1,
            )
            .unwrap();
        assert_eq!(entry.meta.kind, "comic");
        assert_eq!(entry.meta.comic.as_ref().unwrap().cover_single, true);
        lib.save_comic_progress(&entry.meta.id, 4, "rtl", false, 2)
            .unwrap();
        let restored = lib.get(&entry.meta.id).unwrap();
        let c = restored.meta.comic.unwrap();
        assert_eq!(c.page, 4);
        assert_eq!(c.direction, "rtl");
        assert!(!c.cover_single);
        assert_eq!(c.page_count, 9);
        let old: BookMeta =
            serde_json::from_str(r#"{"id":"local:old","name":"old","encoding":"UTF-8"}"#).unwrap();
        assert_eq!(old.kind, "novel");
        assert!(old.comic.is_none());
    }

    #[test]
    fn comic_interval_defaults_clamps_and_rounds() {
        assert_eq!(Settings::default().comic_interval_ms, 3000);
        let low = Settings {
            comic_interval_ms: 0,
            ..Settings::default()
        }
        .sanitized();
        let high = Settings {
            comic_interval_ms: 9000,
            ..Settings::default()
        }
        .sanitized();
        let rounded_down = Settings {
            comic_interval_ms: 3249,
            ..Settings::default()
        }
        .sanitized();
        let rounded_up = Settings {
            comic_interval_ms: 3250,
            ..Settings::default()
        }
        .sanitized();
        assert_eq!(low.comic_interval_ms, 1000);
        assert_eq!(high.comic_interval_ms, 6000);
        assert_eq!(rounded_down.comic_interval_ms, 3000);
        assert_eq!(rounded_up.comic_interval_ms, 3500);
    }

    #[test]
    fn old_comic_interval_seconds_migrate_to_clamped_milliseconds() {
        let missing: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(missing.sanitized().comic_interval_ms, 3000);
        let old: Settings = serde_json::from_str(r#"{"comicIntervalSecs":8}"#).unwrap();
        assert_eq!(old.sanitized().comic_interval_ms, 6000);
        let lower: Settings = serde_json::from_str(r#"{"comicIntervalSecs":0}"#).unwrap();
        assert_eq!(lower.sanitized().comic_interval_ms, 1000);
        let current: Settings =
            serde_json::from_str(r#"{"comicIntervalMs":4500,"comicIntervalSecs":2}"#).unwrap();
        assert_eq!(current.sanitized().comic_interval_ms, 4500);
    }

    #[test]
    fn saved_settings_write_only_comic_interval_milliseconds() {
        let (_dir, lib) = lib();
        lib.save_settings(Settings {
            comic_interval_ms: 4500,
            ..Settings::default()
        })
        .unwrap();
        let saved = fs::read_to_string(lib.dir().join("settings.json")).unwrap();
        let json: serde_json::Value = serde_json::from_str(&saved).unwrap();
        assert_eq!(json["comicIntervalMs"], 4500);
        assert!(json.get("comicIntervalSecs").is_none());
    }

    #[test]
    fn comic_auto_next_defaults_on_and_roundtrips() {
        let defaults = Settings::default();
        assert!(defaults.comic_auto_next);
        let mut settings = defaults;
        settings.comic_auto_next = false;
        let encoded = serde_json::to_value(&settings).unwrap();
        assert_eq!(encoded["comicAutoNext"], false);
        let decoded: Settings = serde_json::from_value(encoded).unwrap();
        assert!(!decoded.comic_auto_next);
        let old: Settings = serde_json::from_str(r#"{"speed":30}"#).unwrap();
        assert!(old.comic_auto_next);
    }

    #[test]
    fn settings_default_roundtrip_and_clamp() {
        let (_d, lib) = lib();
        assert_eq!(lib.settings(), Settings::default());
        assert!(lib.settings().underline, "全文下划线默认开启");

        let saved = lib
            .save_settings(Settings {
                speed: 9999,
                font_size: 1,
                underline: false,
                reopen_last: true,
                ..Settings::default()
            })
            .unwrap();
        assert_eq!(saved.speed, 300);
        assert_eq!(saved.font_size, 12);
        let reloaded = lib.settings();
        assert_eq!(reloaded, saved);
        assert!(!reloaded.underline);
        assert!(reloaded.reopen_last);
        assert_eq!(reloaded.layout_mode, "smart");
        assert_eq!(reloaded.line_height, 2.0);
    }

    #[test]
    fn old_settings_without_reopen_last_default_to_true() {
        let (_d, lib) = lib();
        fs::write(
            lib.dir().join("settings.json"),
            br#"{"speed":30,"fontSize":20,"underline":true}"#,
        )
        .unwrap();
        assert!(lib.settings().reopen_last);
        assert_eq!(lib.settings().layout_mode, "smart");
        assert_eq!(lib.settings().line_height, 2.0);
        assert_eq!(lib.settings().para_gap, 0.6);
        assert!(lib.settings().indent);
    }

    #[test]
    fn reopen_last_false_is_persisted() {
        let (dir, lib) = lib();
        let mut settings = lib.settings();
        settings.reopen_last = false;
        lib.save_settings(settings).unwrap();

        let reopened = Library::open(dir.path().join("library")).unwrap();
        assert!(!reopened.settings().reopen_last);
    }

    #[test]
    fn layout_settings_clamp_and_unknown_mode_defaults_smart() {
        let settings = Settings {
            layout_mode: "unknown".into(),
            line_height: 9.0,
            para_gap: -2.0,
            ..Settings::default()
        }
        .sanitized();
        assert_eq!(settings.layout_mode, "smart");
        assert_eq!(settings.line_height, 2.6);
        assert_eq!(settings.para_gap, 0.0);
    }

    #[test]
    fn appearance_settings_default_sanitize_and_old_json_compatibility() {
        let old: Settings =
            serde_json::from_str(r#"{"speed":30,"fontSize":20,"underline":true}"#).unwrap();
        assert_eq!(old.font_family, "song");
        assert_eq!(old.font_custom, "");
        assert!(!old.font_bold);
        assert_eq!(old.theme, "system");
        assert!(old.ad_filter);
        assert!(old.ad_words.is_empty());
        assert!(old.ad_allow.is_empty());
        let custom = "字".repeat(70);
        let s = Settings {
            theme: "sepia".into(),
            font_family: "invalid".into(),
            font_custom: custom.clone(),
            ..Settings::default()
        }
        .sanitized();
        assert_eq!(s.theme, "system");
        assert_eq!(s.font_family, "song");
        assert_eq!(s.font_custom.chars().count(), 60);
        let user = Settings {
            font_family: format!("user:{}", "a".repeat(16)),
            ..Settings::default()
        }
        .sanitized();
        assert_eq!(user.font_family, format!("user:{}", "a".repeat(16)));
        let bad_user = Settings {
            font_family: "user:../../etc/passwd".into(),
            ..Settings::default()
        }
        .sanitized();
        assert_eq!(bad_user.font_family, "song");
    }

    #[test]
    fn ad_settings_apply_limits_trim_and_deduplicate() {
        let mut words = vec![" xx ".into(), "xx".into(), "".into(), "x".repeat(31)];
        words.extend((0..55).map(|i| format!("word{i}")));
        let mut allow = BTreeMap::new();
        allow.insert(
            "local:book".into(),
            (0..205).map(|i| format!("line{i}")).collect(),
        );
        let settings = Settings {
            ad_words: words,
            ad_allow: allow,
            ..Settings::default()
        }
        .sanitized();
        assert_eq!(settings.ad_words.len(), 50);
        assert_eq!(settings.ad_words[0], "xx");
        assert_eq!(
            settings
                .ad_words
                .iter()
                .filter(|w| w.as_str() == "xx")
                .count(),
            1
        );
        assert!(!settings
            .ad_words
            .iter()
            .any(|w| w.is_empty() || w.chars().count() > 30));
        assert_eq!(settings.ad_allow["local:book"].len(), 200);
    }

    #[test]
    fn corrupt_settings_fall_back_to_defaults() {
        let (_d, lib) = lib();
        fs::write(lib.dir().join("settings.json"), b"{not json").unwrap();
        assert_eq!(lib.settings(), Settings::default());
    }

    #[test]
    fn import_creates_history_and_cache() {
        let (_d, lib) = lib();
        let opened = lib
            .import_bytes("甲.txt", Some("/x/甲.txt"), A.as_bytes(), 1000)
            .unwrap();
        assert_eq!(opened.text, A);
        assert!(opened.book.cached);
        assert_eq!(opened.book.meta.name, "甲.txt");
        assert_eq!(opened.book.meta.source, "local");
        assert_eq!(lib.list().len(), 1);
    }

    #[test]
    fn old_library_meta_reads_optional_remote_fields_and_remote_import_preserves_progress() {
        let (dir, lib) = lib();
        let old=br#"{"version":1,"books":[{"id":"local:old","name":"old.txt","source":"local","path":null,"encoding":"UTF-8","sizeBytes":1,"lastOpened":1,"progress":0.3,"anchor":77}]}"#;
        fs::write(lib.library_path(), old).unwrap();
        assert_eq!(lib.list()[0].meta.author, None);
        assert_eq!(lib.list()[0].meta.remote, None);
        let id = "talebook:server:42".to_string();
        lib.import_remote_text(
            id.clone(),
            "合成书".into(),
            Some("合成作者".into()),
            "EPUB 文字模式".into(),
            "合成正文".into(),
            RemoteRef {
                server_id: "server".into(),
                book_id: "42".into(),
                format: "epub".into(),
            },
            2,
        )
        .unwrap();
        lib.save_progress(&id, 0.7, 900, 3).unwrap();
        let reopened = Library::open(dir.path().join("library"))
            .unwrap()
            .open_cached(&id, 4)
            .unwrap();
        assert_eq!(reopened.book.meta.anchor, 900);
        assert_eq!(reopened.book.meta.progress, 0.7);
        assert_eq!(reopened.book.meta.author.as_deref(), Some("合成作者"));
        assert_eq!(reopened.text, "合成正文");
    }

    #[test]
    fn missing_remote_cache_has_distinct_error_and_keeps_history() {
        let (_d, lib) = lib();
        let id = "talebook:s:2".to_string();
        lib.import_remote_text(
            id.clone(),
            "合成书".into(),
            None,
            "TXT · UTF-8".into(),
            "文本".into(),
            RemoteRef {
                server_id: "s".into(),
                book_id: "2".into(),
                format: "txt".into(),
            },
            1,
        )
        .unwrap();
        lib.clear_text_cache();
        assert!(
            matches!(lib.open_cached(&id,2),Err(LibraryError::RemoteCacheMissing(name)) if name=="合成书")
        );
        assert!(lib.get(&id).is_some());
    }

    #[test]
    fn two_books_keep_independent_progress_across_restart() {
        let (dir, lib) = lib();
        let a = lib
            .import_bytes("甲.txt", None, A.as_bytes(), 1000)
            .unwrap()
            .book
            .meta
            .id;
        let b = lib
            .import_bytes("乙.txt", None, B.as_bytes(), 2000)
            .unwrap()
            .book
            .meta
            .id;
        assert_ne!(a, b);

        lib.save_progress(&a, 0.25, 1234, 3000).unwrap();
        lib.save_progress(&b, 0.80, 98765, 4000).unwrap();

        // 模拟重启：用同一目录重新打开
        let lib2 = Library::open(dir.path().join("library")).unwrap();
        let ra = lib2.open_cached(&a, 5000).unwrap();
        assert_eq!(ra.book.meta.anchor, 1234);
        assert!((ra.book.meta.progress - 0.25).abs() < 1e-9);
        assert_eq!(ra.text, A);
        let rb = lib2.open_cached(&b, 6000).unwrap();
        assert_eq!(rb.book.meta.anchor, 98765);
        assert!((rb.book.meta.progress - 0.80).abs() < 1e-9);
        assert_eq!(rb.text, B);
    }

    #[test]
    fn reopening_same_content_keeps_progress_even_if_renamed() {
        let (_d, lib) = lib();
        let id = lib
            .import_bytes("旧名.txt", Some("/a/旧名.txt"), A.as_bytes(), 1)
            .unwrap()
            .book
            .meta
            .id;
        lib.save_progress(&id, 0.5, 777, 2).unwrap();
        let again = lib
            .import_bytes("新名.txt", Some("/b/新名.txt"), A.as_bytes(), 3)
            .unwrap();
        assert_eq!(again.book.meta.id, id);
        assert_eq!(again.book.meta.anchor, 777);
        assert_eq!(again.book.meta.name, "新名.txt");
        assert_eq!(lib.list().len(), 1, "不应产生重复历史");
    }

    #[test]
    fn same_name_different_content_are_different_books() {
        let (_d, lib) = lib();
        let x = lib
            .import_bytes("书.txt", None, A.as_bytes(), 1)
            .unwrap()
            .book
            .meta
            .id;
        let y = lib
            .import_bytes("书.txt", None, B.as_bytes(), 2)
            .unwrap()
            .book
            .meta
            .id;
        assert_ne!(x, y);
        assert_eq!(lib.list().len(), 2);
    }

    #[test]
    fn history_is_ordered_by_recent_read() {
        let (_d, lib) = lib();
        let a = lib
            .import_bytes("甲.txt", None, A.as_bytes(), 1000)
            .unwrap()
            .book
            .meta
            .id;
        let _b = lib
            .import_bytes("乙.txt", None, B.as_bytes(), 2000)
            .unwrap();
        assert_eq!(lib.list()[0].meta.name, "乙.txt");
        lib.save_progress(&a, 0.1, 5, 9000).unwrap();
        assert_eq!(lib.list()[0].meta.name, "甲.txt");
    }

    #[test]
    fn removing_one_book_does_not_affect_the_other() {
        let (_d, lib) = lib();
        let a = lib
            .import_bytes("甲.txt", None, A.as_bytes(), 1)
            .unwrap()
            .book
            .meta
            .id;
        let b = lib
            .import_bytes("乙.txt", None, B.as_bytes(), 2)
            .unwrap()
            .book
            .meta
            .id;
        lib.save_progress(&b, 0.6, 321, 3).unwrap();
        lib.remove(&a).unwrap();
        assert!(lib.get(&a).is_none());
        let kept = lib.get(&b).unwrap();
        assert_eq!(kept.meta.anchor, 321);
        assert!(kept.cached);
        assert_eq!(lib.open_cached(&b, 4).unwrap().text, B);
    }

    #[test]
    fn clearing_cache_keeps_history_and_reloads_from_path() {
        let (dir, lib) = lib();
        let file = dir.path().join("novel.txt");
        fs::write(&file, A).unwrap();
        let opened = lib.read_and_import(file.to_str().unwrap(), 1).unwrap();
        let id = opened.book.meta.id.clone();
        lib.save_progress(&id, 0.4, 42, 2).unwrap();

        let freed = lib.clear_text_cache();
        assert!(freed > 0);
        let entry = lib.get(&id).unwrap();
        assert!(!entry.cached);
        assert!(entry.available, "原文件还在，所以仍可打开");
        assert_eq!(entry.meta.anchor, 42, "清缓存不应丢进度");

        let reopened = lib.open_cached(&id, 3).unwrap();
        assert_eq!(reopened.text, A);
        assert_eq!(reopened.book.meta.anchor, 42);
        assert!(reopened.book.cached, "重新读取后缓存恢复");
    }

    #[test]
    fn cache_cleared_and_file_gone_requires_relocate_without_losing_record() {
        let (dir, lib) = lib();
        let file = dir.path().join("gone.txt");
        fs::write(&file, A).unwrap();
        let id = lib
            .read_and_import(file.to_str().unwrap(), 1)
            .unwrap()
            .book
            .meta
            .id;
        lib.save_progress(&id, 0.9, 999, 2).unwrap();
        lib.clear_text_cache();
        fs::remove_file(&file).unwrap();

        let entry = lib.get(&id).unwrap();
        assert!(!entry.available);
        match lib.open_cached(&id, 3) {
            Err(LibraryError::NeedRelocate(name)) => assert_eq!(name, "gone.txt"),
            other => panic!("expected NeedRelocate, got {other:?}"),
        }

        // 用户重新选择同一内容的文件（可以在别的位置）：进度自动接上
        let moved = dir.path().join("moved.txt");
        fs::write(&moved, A).unwrap();
        let again = lib.read_and_import(moved.to_str().unwrap(), 4).unwrap();
        assert_eq!(again.book.meta.id, id);
        assert_eq!(again.book.meta.anchor, 999);
    }

    #[test]
    fn clear_removes_everything() {
        let (_d, lib) = lib();
        lib.import_bytes("甲.txt", None, A.as_bytes(), 1).unwrap();
        lib.import_bytes("乙.txt", None, B.as_bytes(), 2).unwrap();
        lib.clear().unwrap();
        assert!(lib.list().is_empty());
        assert_eq!(lib.cache_bytes(), 0);
    }

    #[test]
    fn corrupt_library_file_starts_fresh_and_keeps_backup() {
        let (_d, lib) = lib();
        lib.import_bytes("甲.txt", None, A.as_bytes(), 1).unwrap();
        fs::write(lib.dir().join("library.json"), b"\x00garbage").unwrap();
        assert!(lib.list().is_empty());
        let backups = fs::read_dir(lib.dir())
            .unwrap()
            .flatten()
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with("library.json.corrupt-")
            })
            .count();
        assert_eq!(backups, 1);
        // 仍然可以继续使用
        lib.import_bytes("乙.txt", None, B.as_bytes(), 2).unwrap();
        assert_eq!(lib.list().len(), 1);
    }

    #[test]
    fn rejects_non_txt_extension_binary_and_oversize_inputs() {
        let (dir, lib) = lib();
        let epub = dir.path().join("a.epub");
        fs::write(&epub, A).unwrap();
        assert!(matches!(
            lib.read_and_import(epub.to_str().unwrap(), 1),
            Err(LibraryError::UnsupportedFormat)
        ));

        let bin = dir.path().join("bin.txt");
        fs::write(&bin, [0u8; 128]).unwrap();
        assert!(matches!(
            lib.read_and_import(bin.to_str().unwrap(), 1),
            Err(LibraryError::NotText)
        ));

        assert!(matches!(
            lib.read_and_import(dir.path().join("missing.txt").to_str().unwrap(), 1),
            Err(LibraryError::Io(_))
        ));
    }

    #[test]
    fn paths_with_chinese_spaces_and_symbols_work() {
        let (dir, lib) = lib();
        let sub = dir.path().join("我的 小说 (第2版)");
        fs::create_dir_all(&sub).unwrap();
        let file = sub.join("极寒末世：十米之内，皆我所有 #1.TXT");
        fs::write(&file, A).unwrap();
        let opened = lib.read_and_import(file.to_str().unwrap(), 1).unwrap();
        assert_eq!(opened.book.meta.name, "极寒末世：十米之内，皆我所有 #1.TXT");
        assert_eq!(opened.text, A);
    }

    #[test]
    fn gbk_file_roundtrips_through_import() {
        let (dir, lib) = lib();
        let (bytes, _, _) = encoding_rs::GB18030.encode(A);
        let file = dir.path().join("gbk.txt");
        fs::write(&file, &bytes).unwrap();
        let opened = lib.read_and_import(file.to_str().unwrap(), 1).unwrap();
        assert_eq!(opened.text, A);
        assert_eq!(opened.book.meta.encoding, "GB18030/GBK");
        // 缓存里存的是解码后的 UTF-8，重启后不会再乱码
        assert_eq!(lib.open_cached(&opened.book.meta.id, 2).unwrap().text, A);
    }

    #[test]
    fn malicious_id_cannot_escape_cache_dir() {
        let (_d, lib) = lib();
        let p = lib.text_path("../../etc/passwd");
        assert!(p.starts_with(lib.dir().join("texts")));
        assert!(!p.to_string_lossy().contains(".."));
    }

    #[test]
    fn history_is_capped() {
        let (_d, lib) = lib();
        for i in 0..(MAX_HISTORY + 5) {
            let text = format!("第{i}本书\n内容");
            lib.import_bytes(&format!("{i}.txt"), None, text.as_bytes(), i as u64)
                .unwrap();
        }
        let list = lib.list();
        assert_eq!(list.len(), MAX_HISTORY);
        assert_eq!(list[0].meta.name, format!("{}.txt", MAX_HISTORY + 4));
    }

    #[test]
    fn progress_values_are_clamped() {
        let (_d, lib) = lib();
        let id = lib
            .import_bytes("甲.txt", None, A.as_bytes(), 1)
            .unwrap()
            .book
            .meta
            .id;
        lib.save_progress(&id, 7.0, 1, 2).unwrap();
        assert_eq!(lib.get(&id).unwrap().meta.progress, 1.0);
        lib.save_progress(&id, f64::NAN, 1, 3).unwrap();
        assert_eq!(lib.get(&id).unwrap().meta.progress, 0.0);
        assert!(matches!(
            lib.save_progress("nope", 0.1, 1, 4),
            Err(LibraryError::NotFound)
        ));
    }
}
