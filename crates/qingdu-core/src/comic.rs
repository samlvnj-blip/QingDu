//! Local comic archive inspection and page metadata.
//! The module is independent from the novel reader and does not decode images.
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    cmp::Ordering,
    fs,
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ComicNeighbor {
    pub path: String,
    pub name: String,
}

// unrar_sys calls Windows CryptoAPI functions but does not link advapi32 itself.
#[cfg(target_os = "windows")]
#[link(name = "advapi32")]
extern "system" {}

pub const MAX_PAGE_BYTES: u64 = 100 * 1024 * 1024;
pub const MAX_PAGES: usize = 5000;
pub const MAX_RAR_MEMORY: usize = 512 * 1024 * 1024;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PageInfo {
    pub index: usize,
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub broken: bool,
}
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ComicBook {
    pub id: String,
    pub name: String,
    pub format: String,
    pub pages: Vec<PageInfo>,
}
pub enum ComicPageSource {
    Zip {
        path: PathBuf,
        names: Vec<String>,
    },
    Memory(Vec<Vec<u8>>),
    Disk(Vec<PathBuf>),
    Komga {
        server_id: String,
        book_id: String,
        page_count: usize,
    },
}
impl ComicPageSource {
    pub fn read_page(&self, index: usize) -> Result<Vec<u8>, String> {
        match self {
            Self::Memory(pages) => pages
                .get(index)
                .cloned()
                .ok_or_else(|| "漫画页不存在".into()),
            Self::Komga { .. } => Err("远程漫画页需要异步读取".into()),
            Self::Disk(paths) => {
                let path = paths.get(index).ok_or_else(|| "漫画页不存在".to_string())?;
                let file = File::open(path).map_err(|_| "漫画页无法读取".to_string())?;
                let mut bytes = Vec::new();
                file.take(MAX_PAGE_BYTES + 1)
                    .read_to_end(&mut bytes)
                    .map_err(|_| "漫画页无法读取".to_string())?;
                if bytes.len() as u64 > MAX_PAGE_BYTES {
                    return Err("单张漫画图片超过 100 MB".into());
                }
                Ok(bytes)
            }
            Self::Zip { path, names } => {
                let name = names.get(index).ok_or_else(|| "漫画页不存在".to_string())?;
                let mut archive =
                    zip::ZipArchive::new(File::open(path).map_err(|e| e.to_string())?)
                        .map_err(|e| e.to_string())?;
                let entry = archive
                    .by_name(name)
                    .map_err(|_| "漫画页无法读取".to_string())?;
                let mut bytes = Vec::new();
                entry
                    .take(MAX_PAGE_BYTES + 1)
                    .read_to_end(&mut bytes)
                    .map_err(|_| "漫画页无法读取".to_string())?;
                if bytes.len() as u64 > MAX_PAGE_BYTES {
                    return Err("单张漫画图片超过 100 MB".into());
                }
                Ok(bytes)
            }
        }
    }
}

pub fn is_image_bytes(b: &[u8]) -> bool {
    b.starts_with(&[0xff, 0xd8, 0xff])
        || b.starts_with(b"\x89PNG\r\n\x1a\n")
        || b.starts_with(b"GIF87a")
        || b.starts_with(b"GIF89a")
        || (b.starts_with(b"RIFF") && b.get(8..12) == Some(b"WEBP"))
        || b.starts_with(b"BM")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveKind {
    Zip,
    Rar,
}
pub fn detect_magic(b: &[u8]) -> Result<ArchiveKind, &'static str> {
    if b.starts_with(b"PK\x03\x04") || b.starts_with(b"PK\x05\x06") {
        Ok(ArchiveKind::Zip)
    } else if b.starts_with(b"Rar!\x1a\x07") {
        Ok(ArchiveKind::Rar)
    } else {
        Err("不是支持的漫画压缩包")
    }
}
pub fn is_image_name(name: &str) -> bool {
    let p = name.replace('\\', "/");
    if p.split('/')
        .any(|x| x.starts_with('.') || x.eq_ignore_ascii_case("__MACOSX"))
    {
        return false;
    }
    let base = p.rsplit('/').next().unwrap_or("");
    if base.eq_ignore_ascii_case("thumbs.db") || base.eq_ignore_ascii_case("desktop.ini") {
        return false;
    }
    Path::new(base)
        .extension()
        .and_then(|x| x.to_str())
        .is_some_and(|x| {
            matches!(
                x.to_ascii_lowercase().as_str(),
                "jpg" | "jpeg" | "png" | "webp" | "gif" | "bmp"
            )
        })
}
fn natural_cmp(a: &str, b: &str) -> Ordering {
    let aa: Vec<char> = a.to_lowercase().chars().collect();
    let bb: Vec<char> = b.to_lowercase().chars().collect();
    let (mut i, mut j) = (0, 0);
    while i < aa.len() && j < bb.len() {
        if aa[i].is_ascii_digit() && bb[j].is_ascii_digit() {
            let (si, sj) = (i, j);
            while i < aa.len() && aa[i].is_ascii_digit() {
                i += 1
            }
            while j < bb.len() && bb[j].is_ascii_digit() {
                j += 1
            }
            let x: String = aa[si..i].iter().collect();
            let y: String = bb[sj..j].iter().collect();
            let ord = x
                .trim_start_matches('0')
                .len()
                .cmp(&y.trim_start_matches('0').len())
                .then_with(|| x.trim_start_matches('0').cmp(y.trim_start_matches('0')));
            if ord != Ordering::Equal {
                return ord;
            }
        } else {
            let c = aa[i].cmp(&bb[j]);
            if c != Ordering::Equal {
                return c;
            }
            i += 1;
            j += 1;
        }
    }
    aa.len().cmp(&bb.len())
}
pub fn sort_natural(names: &mut [String]) {
    names.sort_by(|a, b| natural_cmp(a, b));
}

fn series_key(stem: &str) -> String {
    let mut name = stem.to_lowercase();
    for marker in ["chapter", "vol", "ch", "ep", "第", "话", "話", "回", "卷", "集", "章", "#"] {
        name = name.replace(marker, "");
    }
    name.chars()
        .filter(|c| {
            !c.is_numeric()
                && !c.is_whitespace()
                && !c.is_ascii_punctuation()
                && !matches!(*c as u32, 0x2000..=0x206f | 0x3000..=0x303f)
        })
        .collect()
}

/// Finds a same-directory neighbor using the filename's series key and natural order.
/// Directory read errors, unsupported paths, and missing neighbors are all represented by `None`.
pub fn comic_neighbor(path: &Path, direction: &str) -> Option<ComicNeighbor> {
    if !matches!(direction, "next" | "prev") {
        return None;
    }
    let parent = path.parent()?;
    let current_name = path.file_name()?.to_string_lossy().into_owned();
    let current_stem = path.file_stem()?.to_string_lossy();
    let key = series_key(&current_stem);
    let mut candidates = fs::read_dir(parent)
        .ok()?
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let file_type = entry.file_type().ok()?;
            if !file_type.is_file() {
                return None;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                return None;
            }
            let ext = Path::new(&name).extension()?.to_string_lossy().to_ascii_lowercase();
            if !matches!(ext.as_str(), "cbz" | "zip" | "cbr" | "rar") {
                return None;
            }
            let stem = Path::new(&name).file_stem()?.to_string_lossy();
            (series_key(&stem) == key).then(|| (name, entry.path()))
        })
        .collect::<Vec<_>>();
    if candidates.len() < 2 {
        return None;
    }
    candidates.sort_by(|a, b| natural_cmp(&a.0, &b.0));
    let index = candidates.iter().position(|(name, _)| name == &current_name)?;
    let neighbor_index = if direction == "next" {
        index.checked_add(1).filter(|next| *next < candidates.len())?
    } else {
        index.checked_sub(1)?
    };
    let (name, path) = &candidates[neighbor_index];
    Some(ComicNeighbor {
        path: path.to_string_lossy().into_owned(),
        name: Path::new(name)
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
    })
}

pub fn dimensions(b: &[u8]) -> Option<(u32, u32)> {
    if b.starts_with(b"\x89PNG\r\n\x1a\n") && b.len() >= 24 {
        return Some((
            u32::from_be_bytes(b[16..20].try_into().ok()?),
            u32::from_be_bytes(b[20..24].try_into().ok()?),
        ));
    }
    if b.starts_with(b"GIF87a") || b.starts_with(b"GIF89a") {
        if b.len() >= 10 {
            return Some((
                u16::from_le_bytes([b[6], b[7]]) as u32,
                u16::from_le_bytes([b[8], b[9]]) as u32,
            ));
        }
    }
    if b.starts_with(b"BM") && b.len() >= 26 {
        let w = i32::from_le_bytes(b[18..22].try_into().ok()?).unsigned_abs();
        let h = i32::from_le_bytes(b[22..26].try_into().ok()?).unsigned_abs();
        return Some((w, h));
    }
    if b.starts_with(b"RIFF") && b.len() >= 16 && &b[8..12] == b"WEBP" {
        match &b[12..16] {
            b"VP8X" if b.len() >= 30 => {
                return Some((1 + u24le(&b[24..27]), 1 + u24le(&b[27..30])))
            }
            b"VP8L" if b.len() >= 25 => {
                let x = u32::from_le_bytes([b[21], b[22], b[23], b[24]]);
                return Some(((x & 0x3fff) + 1, ((x >> 14) & 0x3fff) + 1));
            }
            b"VP8 " if b.len() >= 30 => {
                let mut p = 12;
                while p + 10 <= b.len() {
                    if b[p + 3..p + 6] == [0x9d, 1, 0x2a] {
                        return Some((
                            (u16::from_le_bytes([b[p + 6], b[p + 7]]) & 0x3fff) as u32,
                            (u16::from_le_bytes([b[p + 8], b[p + 9]]) & 0x3fff) as u32,
                        ));
                    }
                    p += 1
                }
            }
            _ => {}
        }
    }
    if b.starts_with(&[0xff, 0xd8]) {
        let mut i = 2;
        while i + 4 <= b.len() {
            if b[i] != 0xff {
                i += 1;
                continue;
            }
            let marker = b[i + 1];
            i += 2;
            if marker == 0xd8 || marker == 0xd9 || marker == 0x01 || (0xd0..=0xd7).contains(&marker)
            {
                continue;
            }
            let len = u16::from_be_bytes([b[i], b[i + 1]]) as usize;
            if len < 2 || i + len > b.len() {
                break;
            }
            if matches!(marker,0xc0..=0xc3|0xc5..=0xc7|0xc9..=0xcb|0xcd..=0xcf) && len >= 7 {
                return Some((
                    u16::from_be_bytes([b[i + 5], b[i + 6]]) as u32,
                    u16::from_be_bytes([b[i + 3], b[i + 4]]) as u32,
                ));
            }
            i += len;
        }
    }
    None
}
fn u24le(b: &[u8]) -> u32 {
    b[0] as u32 | ((b[1] as u32) << 8) | ((b[2] as u32) << 16)
}

pub fn open_comic_archive(path: &Path) -> Result<(ComicBook, ComicPageSource), String> {
    let session = format!("session-{}", std::process::id());
    open_comic_archive_with_cache(
        path,
        &std::env::temp_dir().join("qingdu-comic-tmp"),
        &session,
    )
}
pub fn open_comic_archive_with_cache(
    path: &Path,
    cache_root: &Path,
    session: &str,
) -> Result<(ComicBook, ComicPageSource), String> {
    let mut f = File::open(path).map_err(|e| e.to_string())?;
    let mut magic = [0; 8];
    let n = f.read(&mut magic).map_err(|e| e.to_string())?;
    let kind = detect_magic(&magic[..n])?;
    let id = archive_id(path)?;
    let cache_dir = cache_root.join(&id).join(session);
    let name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("漫画")
        .to_owned();
    let mut entries: Vec<(String, Vec<u8>, bool, Option<PathBuf>)> = Vec::new();
    let mut rar_total = 0u64;
    let mut rar_spilled = false;
    match kind {
        ArchiveKind::Zip => {
            let mut z = zip::ZipArchive::new(File::open(path).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
            for i in 0..z.len() {
                let item = match z.by_index(i) {
                    Ok(x) => x,
                    Err(_) => continue,
                };
                if item.is_dir() || !is_image_name(item.name()) {
                    continue;
                }
                let nm = item.name().to_string();
                if item.encrypted() {
                    return Err("压缩包有密码,暂不支持".into());
                }
                if item.size() > MAX_PAGE_BYTES {
                    entries.push((nm, vec![], true, None));
                    continue;
                }
                let mut reader = item.take(MAX_PAGE_BYTES + 1);
                let mut sample = Vec::with_capacity(64 * 1024);
                let mut buf = [0u8; 16 * 1024];
                let mut total = 0u64;
                let mut failed = false;
                loop {
                    match reader.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            total += n as u64;
                            if sample.len() < 64 * 1024 {
                                let keep = (64 * 1024 - sample.len()).min(n);
                                sample.extend_from_slice(&buf[..keep]);
                            }
                            if total > MAX_PAGE_BYTES {
                                failed = true;
                                break;
                            }
                        }
                        Err(_) => {
                            failed = true;
                            break;
                        }
                    }
                }
                entries.push((nm, sample, failed, None));
                if entries.len() > MAX_PAGES {
                    return Err("漫画页数超过 5000 页".into());
                }
            }
        }
        ArchiveKind::Rar => {
            let mut ar = unrar::Archive::new(path)
                .open_for_processing()
                .map_err(|e| rar_message(e.code))?;
            loop {
                let h = match ar.read_header().map_err(|e| rar_message(e.code))? {
                    Some(h) => h,
                    None => break,
                };
                let entry = h.entry();
                let nm = entry.filename.to_string_lossy().replace('\\', "/");
                if entry.is_directory() || !is_image_name(&nm) {
                    ar = h.skip().map_err(|e| rar_message(e.code))?;
                    continue;
                }
                if entry.is_encrypted() {
                    return Err("压缩包有密码,暂不支持".into());
                }
                if entry.unpacked_size > MAX_PAGE_BYTES {
                    return Err("单张漫画图片超过 100 MB".into());
                }
                if !rar_spilled
                    && rar_total.saturating_add(entry.unpacked_size) > MAX_RAR_MEMORY as u64
                {
                    fs::create_dir_all(&cache_dir).map_err(|e| e.to_string())?;
                    for (i, old) in entries.iter_mut().enumerate() {
                        if !old.2 && !old.1.is_empty() {
                            let target = cache_dir.join(format!("page-{i}.bin"));
                            fs::write(&target, &old.1).map_err(|e| e.to_string())?;
                            old.1.truncate(64 * 1024);
                            old.3 = Some(target);
                        }
                    }
                    rar_spilled = true;
                }
                rar_total = rar_total.saturating_add(entry.unpacked_size);
                match h.read() {
                    Ok((b, rest)) => {
                        ar = rest;
                        if rar_spilled {
                            let target = cache_dir.join(format!("page-{}.bin", entries.len()));
                            fs::write(&target, &b).map_err(|e| e.to_string())?;
                            entries.push((
                                nm,
                                b[..b.len().min(64 * 1024)].to_vec(),
                                false,
                                Some(target),
                            ));
                        } else {
                            entries.push((nm, b, false, None))
                        }
                    }
                    Err(e)
                        if matches!(
                            e.code,
                            unrar::error::Code::MissingPassword | unrar::error::Code::BadPassword
                        ) =>
                    {
                        return Err(rar_message(e.code))
                    }
                    Err(_) => {
                        entries.push((nm, vec![], true, None));
                        break;
                    }
                }
                if entries.len() > MAX_PAGES {
                    return Err("漫画页数超过 5000 页".into());
                }
            }
        }
    }
    if entries.is_empty() {
        return Err("压缩包里没有可读取的漫画图片".into());
    }
    entries.sort_by(|a, b| natural_cmp(&a.0, &b.0));
    let mut pages = Vec::new();
    let mut bytes = Vec::new();
    let mut disk_paths = Vec::new();
    for (index, (nm, b, broken, disk_path)) in entries.into_iter().enumerate() {
        let dim = dimensions(&b[..b.len().min(64 * 1024)]);
        let valid = dim.is_some() && is_image_magic(&b);
        let (w, h) = dim.unwrap_or((1, 2));
        let too_large = w > 30000 || h > 30000;
        pages.push(PageInfo {
            index,
            name: nm,
            width: w.min(30000),
            height: h.min(30000),
            broken: broken || !valid || too_large,
        });
        bytes.push(b);
        disk_paths.push(disk_path);
    }
    let source = if kind == ArchiveKind::Zip {
        ComicPageSource::Zip {
            path: path.to_path_buf(),
            names: pages.iter().map(|p| p.name.clone()).collect(),
        }
    } else if rar_spilled {
        ComicPageSource::Disk(
            disk_paths
                .into_iter()
                .enumerate()
                .map(|(i, path)| path.unwrap_or_else(|| cache_dir.join(format!("page-{i}.bin"))))
                .collect(),
        )
    } else {
        ComicPageSource::Memory(bytes)
    };
    Ok((
        ComicBook {
            id,
            name,
            format: if kind == ArchiveKind::Zip {
                "zip"
            } else {
                "rar"
            }
            .into(),
            pages,
        },
        source,
    ))
}
pub fn open_manifest(path: &Path) -> Result<(ComicBook, Vec<Vec<u8>>), String> {
    let (book, source) = open_comic_archive(path)?;
    let pages = (0..book.pages.len())
        .map(|i| source.read_page(i).unwrap_or_default())
        .collect();
    Ok((book, pages))
}
fn is_image_magic(b: &[u8]) -> bool {
    b.starts_with(b"\x89PNG\r\n\x1a\n")
        || b.starts_with(&[0xff, 0xd8])
        || b.starts_with(b"GIF87a")
        || b.starts_with(b"GIF89a")
        || b.starts_with(b"RIFF") && b.get(8..12) == Some(b"WEBP")
        || b.starts_with(b"BM")
}
fn rar_message(code: unrar::error::Code) -> String {
    if matches!(
        code,
        unrar::error::Code::MissingPassword | unrar::error::Code::BadPassword
    ) {
        "压缩包有密码,暂不支持".into()
    } else {
        "RAR 压缩包损坏或无法读取".into()
    }
}
fn archive_id(path: &Path) -> Result<String, String> {
    let mut f = File::open(path).map_err(|e| e.to_string())?;
    let mut h = Sha256::new();
    let mut buf = [0; 65536];
    loop {
        let n = f.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(format!("local:{}", &format!("{:x}", h.finalize())[..32]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};

    fn temp_dir() -> PathBuf {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let path = std::env::temp_dir().join(format!(
            "qingdu-comic-neighbor-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, AtomicOrdering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        path
    }

    fn touch(root: &Path, name: &str) -> PathBuf {
        let path = root.join(name);
        fs::write(&path, []).unwrap();
        path
    }

    fn neighbor_name(path: &Path, direction: &str) -> Option<String> {
        comic_neighbor(path, direction).map(|n| n.name)
    }

    #[test]
    fn finds_neighbors_by_chapter_volume_numeric_and_author_names() {
        let root = temp_dir();
        let names = [
            "海贼王 第1话.cbz", "海贼王 第2话.cbz", "海贼王 第10话.cbz",
            "Vol.01.zip", "Vol.02.zip", "Vol.10.zip", "001.cbz", "002.cbz",
            "[作者] 某漫画 01.rar", "[作者] 某漫画 02.rar",
        ];
        let paths = names.iter().map(|name| touch(&root, name)).collect::<Vec<_>>();
        assert_eq!(neighbor_name(&paths[0], "next").as_deref(), Some("海贼王 第2话"));
        assert_eq!(neighbor_name(&paths[2], "prev").as_deref(), Some("海贼王 第2话"));
        assert_eq!(neighbor_name(&paths[3], "next").as_deref(), Some("Vol.02"));
        assert_eq!(neighbor_name(&paths[5], "prev").as_deref(), Some("Vol.02"));
        assert_eq!(neighbor_name(&paths[6], "next").as_deref(), Some("002"));
        assert_eq!(neighbor_name(&paths[8], "next").as_deref(), Some("[作者] 某漫画 02"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn comic_neighbors_do_not_cross_series_and_respect_edges() {
        let root = temp_dir();
        let a1 = touch(&root, "A 01.cbz");
        touch(&root, "B 01.cbz");
        let a2 = touch(&root, "A 02.cbz");
        assert_eq!(neighbor_name(&a1, "next").as_deref(), Some("A 02"));
        assert_eq!(neighbor_name(&a1, "prev"), None);
        assert_eq!(neighbor_name(&a2, "next"), None);
        assert_eq!(neighbor_name(&a2, "sideways"), None);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn comic_neighbors_ignore_hidden_directories_and_unsupported_extensions() {
        let root = temp_dir();
        let a1 = touch(&root, "Series 01.CBZ");
        touch(&root, "Series 02.cbz");
        touch(&root, "Series 03.pdf");
        touch(&root, ".Series 04.cbz");
        fs::create_dir(root.join("Series 05.cbz")).unwrap();
        assert_eq!(neighbor_name(&a1, "next").as_deref(), Some("Series 02"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn no_neighbor_for_singleton_or_unreadable_directory() {
        let root = temp_dir();
        let only = touch(&root, "Only.cbz");
        assert_eq!(neighbor_name(&only, "next"), None);
        assert_eq!(comic_neighbor(&root.join("missing.cbz"), "next"), None);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn magic_checks_format() {
        assert_eq!(detect_magic(b"PK\x03\x04abc"), Ok(ArchiveKind::Zip));
        assert_eq!(detect_magic(b"Rar!\x1a\x07\x00"), Ok(ArchiveKind::Rar));
        assert!(detect_magic(b"not zip").is_err());
    }
    #[test]
    fn remote_image_magic_rejects_non_images() {
        assert!(is_image_bytes(b"\x89PNG\r\n\x1a\nrest"));
        assert!(is_image_bytes(&[0xff, 0xd8, 0xff, 0xe0]));
        assert!(!is_image_bytes(b"{\"error\":\"not an image\"}"));
    }
    #[test]
    fn natural_sort_and_noise_filter() {
        let mut n = vec!["10.jpg".into(), "2.jpg".into(), "1.jpg".into()];
        sort_natural(&mut n);
        assert_eq!(n, vec!["1.jpg", "2.jpg", "10.jpg"]);
        assert!(!is_image_name("__MACOSX/x.jpg"));
        assert!(!is_image_name(".hidden/a.png"));
        assert!(!is_image_name("Thumbs.db"));
        assert!(is_image_name("chapter/3.WEBP"));
    }
    #[test]
    fn image_dimensions() {
        let mut p = vec![0; 24];
        p[..8].copy_from_slice(b"\x89PNG\r\n\x1a\n");
        p[16..20].copy_from_slice(&800u32.to_be_bytes());
        p[20..24].copy_from_slice(&1200u32.to_be_bytes());
        assert_eq!(dimensions(&p), Some((800, 1200)));
        let mut g = b"GIF89a".to_vec();
        g.extend([40, 1, 80, 2]);
        assert_eq!(dimensions(&g), Some((296, 592)));
        let mut bmp = vec![0; 26];
        bmp[..2].copy_from_slice(b"BM");
        bmp[18..22].copy_from_slice(&640i32.to_le_bytes());
        bmp[22..26].copy_from_slice(&960i32.to_le_bytes());
        assert_eq!(dimensions(&bmp), Some((640, 960)));
        let mut webp = vec![0; 30];
        webp[..4].copy_from_slice(b"RIFF");
        webp[8..12].copy_from_slice(b"WEBP");
        webp[12..16].copy_from_slice(b"VP8X");
        webp[24..27].copy_from_slice(&799u32.to_le_bytes()[..3]);
        webp[27..30].copy_from_slice(&1199u32.to_le_bytes()[..3]);
        assert_eq!(dimensions(&webp), Some((800, 1200)));
        let mut lossless = vec![0; 25];
        lossless[..4].copy_from_slice(b"RIFF");
        lossless[8..12].copy_from_slice(b"WEBP");
        lossless[12..16].copy_from_slice(b"VP8L");
        lossless[20] = 0x2f;
        let packed = (599u32) | ((899u32) << 14);
        lossless[21..25].copy_from_slice(&packed.to_le_bytes());
        assert_eq!(dimensions(&lossless), Some((600, 900)));
        let mut lossy = vec![0; 30];
        lossy[..4].copy_from_slice(b"RIFF");
        lossy[8..12].copy_from_slice(b"WEBP");
        lossy[12..16].copy_from_slice(b"VP8 ");
        lossy[23..26].copy_from_slice(&[0x9d, 1, 0x2a]);
        lossy[26..28].copy_from_slice(&600u16.to_le_bytes());
        lossy[28..30].copy_from_slice(&900u16.to_le_bytes());
        assert_eq!(dimensions(&lossy), Some((600, 900)));
        let mut jpg = vec![0xff, 0xd8, 0xff, 0xe1];
        jpg.extend_from_slice(&60000u16.to_be_bytes());
        jpg.extend(std::iter::repeat(0x55).take(59998));
        jpg.extend([0xff, 0xc0, 0, 7, 8, 3, 0x84, 2, 0x58]);
        assert_eq!(dimensions(&jpg), Some((600, 900)));
    }
    #[test]
    fn zip_manifest_filters_and_marks_bad_images() {
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/comic/synthetic.cbz");
        let (book, bytes) = open_manifest(&path).unwrap();
        assert_eq!(book.pages.len(), 12);
        assert_eq!(bytes.len(), 12);
        assert_eq!(book.pages[0].name, "00-cover.jpg");
        assert_eq!(book.pages[1].name, "page/1.png");
        assert_eq!(book.pages[3].name, "page/10.webp");
        assert!(book
            .pages
            .iter()
            .any(|p| p.name == "page/15.png" && p.broken));
        assert!(book
            .pages
            .iter()
            .any(|p| p.name == "page/16.gif" && !p.broken));
        assert!(book.pages.iter().any(|p| p.name == "卷1/3.png"));
        assert_eq!((book.pages[0].width, book.pages[0].height), (1200, 800));
    }
    #[test]
    fn zip_page_source_reads_requested_entry_by_index() {
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/comic/synthetic.cbz");
        let (book, source) = open_comic_archive(&path).unwrap();
        assert!(matches!(source, ComicPageSource::Zip { .. }));
        let page = source.read_page(3).unwrap();
        assert!(page.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert_eq!(book.pages[3].name, "page/10.webp");
    }
    #[test]
    fn empty_and_fake_zip_are_rejected() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/comic");
        assert_eq!(
            open_manifest(&root.join("empty.cbz")).unwrap_err(),
            "压缩包里没有可读取的漫画图片"
        );
        assert_eq!(
            open_manifest(&root.join("fake.cbz")).unwrap_err(),
            "不是支持的漫画压缩包"
        );
    }
}
