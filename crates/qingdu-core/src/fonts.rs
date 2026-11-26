//! Import and storage for user-selected fonts. Font files stay inside app data;
//! they are never installed system-wide or included in application bundles.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const MAX_FONT_BYTES: u64 = 50 * 1024 * 1024;
const ALLOWED_EXTENSIONS: [&str; 4] = ["ttf", "otf", "woff", "woff2"];

pub type FontResult<T> = std::result::Result<T, String>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FontEntry {
    pub id: String,
    pub name: String,
    pub ext: String,
    pub bytes: u64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FontIndex {
    #[serde(default)]
    fonts: Vec<FontEntry>,
}

#[derive(Debug, Clone)]
pub struct FontStore {
    dir: PathBuf,
}

impl FontStore {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    pub fn import_font(&self, source: impl AsRef<Path>) -> FontResult<FontEntry> {
        let source = source.as_ref();
        let ext = source
            .extension()
            .and_then(|x| x.to_str())
            .map(str::to_ascii_lowercase)
            .ok_or_else(|| "字体文件必须使用 .ttf、.otf、.woff 或 .woff2 扩展名".to_string())?;
        let metadata = fs::metadata(source).map_err(|e| format!("无法读取字体文件：{e}"))?;
        if metadata.len() > MAX_FONT_BYTES {
            return Err("字体文件超过 50 MB，无法导入".into());
        }
        let bytes = fs::read(source).map_err(|e| format!("无法读取字体文件：{e}"))?;
        if bytes.len() as u64 > MAX_FONT_BYTES {
            return Err("字体文件超过 50 MB，无法导入".into());
        }
        let actual = validate_font_magic(&bytes)?;
        if !ALLOWED_EXTENSIONS.contains(&ext.as_str()) {
            return Err("字体文件必须使用 .ttf、.otf、.woff 或 .woff2 扩展名".into());
        }
        if actual != ext && !(actual == "ttf" && ext == "ttf") {
            return Err("字体文件扩展名与文件头格式不匹配".into());
        }

        let digest = Sha256::digest(&bytes);
        let id: String = digest[..8].iter().map(|b| format!("{b:02x}")).collect();
        let mut index = self.read_index()?;
        if let Some(existing) = index.fonts.iter().find(|f| f.id == id) {
            return Ok(existing.clone());
        }

        fs::create_dir_all(&self.dir).map_err(|e| format!("无法创建字体目录：{e}"))?;
        let path = self.font_path(&id, &ext)?;
        atomic_write(&path, &bytes).map_err(|e| format!("无法保存字体文件：{e}"))?;
        let name = source
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .chars()
            .take(40)
            .collect();
        let entry = FontEntry { id, name, ext, bytes: bytes.len() as u64 };
        index.fonts.push(entry.clone());
        if let Err(e) = self.write_index(&index) {
            let _ = fs::remove_file(path);
            return Err(e);
        }
        Ok(entry)
    }

    pub fn list_fonts(&self) -> FontResult<Vec<FontEntry>> {
        Ok(self.read_index()?.fonts)
    }

    pub fn load_font(&self, id: &str) -> FontResult<Vec<u8>> {
        validate_id(id)?;
        let entry = self.read_index()?.fonts.into_iter().find(|f| f.id == id)
            .ok_or_else(|| "没有找到这款已导入字体".to_string())?;
        fs::read(self.font_path(id, &entry.ext)?).map_err(|e| format!("读取字体失败：{e}"))
    }

    pub fn remove_font(&self, id: &str) -> FontResult<FontEntry> {
        validate_id(id)?;
        let mut index = self.read_index()?;
        let pos = index.fonts.iter().position(|f| f.id == id)
            .ok_or_else(|| "没有找到这款已导入字体".to_string())?;
        let entry = index.fonts.remove(pos);
        self.write_index(&index)?;
        match fs::remove_file(self.font_path(id, &entry.ext)?) {
            Ok(()) => Ok(entry),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(entry),
            Err(e) => Err(format!("无法删除字体文件：{e}")),
        }
    }

    fn read_index(&self) -> FontResult<FontIndex> {
        let path = self.index_path();
        match fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| format!("字体索引损坏：{e}")),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(FontIndex::default()),
            Err(e) => Err(format!("读取字体索引失败：{e}")),
        }
    }

    fn write_index(&self, index: &FontIndex) -> FontResult<()> {
        fs::create_dir_all(&self.dir).map_err(|e| format!("无法创建字体目录：{e}"))?;
        let bytes = serde_json::to_vec_pretty(index).map_err(|e| format!("编码字体索引失败：{e}"))?;
        atomic_write(&self.index_path(), &bytes).map_err(|e| format!("保存字体索引失败：{e}"))
    }

    fn index_path(&self) -> PathBuf {
        self.dir.join("index.json")
    }

    fn font_path(&self, id: &str, ext: &str) -> FontResult<PathBuf> {
        validate_id(id)?;
        if !ALLOWED_EXTENSIONS.contains(&ext) {
            return Err("字体索引包含非法扩展名".into());
        }
        Ok(self.dir.join(format!("{id}.{ext}")))
    }
}

pub fn validate_font_magic(bytes: &[u8]) -> FontResult<&'static str> {
    if bytes.starts_with(b"ttcf") {
        return Err("这是字体合集(.ttc)，请改用 .ttf 或 .otf 文件".into());
    }
    if bytes.starts_with(&[0x00, 0x01, 0x00, 0x00]) || bytes.starts_with(b"true") {
        return Ok("ttf");
    }
    if bytes.starts_with(b"OTTO") { return Ok("otf"); }
    if bytes.starts_with(b"wOFF") { return Ok("woff"); }
    if bytes.starts_with(b"wOF2") { return Ok("woff2"); }
    Err("文件头不是支持的字体格式".into())
}

fn validate_id(id: &str) -> FontResult<()> {
    if id.len() == 16 && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
        Ok(())
    } else {
        Err("字体 ID 格式无效".into())
    }
}

fn atomic_write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    {
        let mut file = fs::File::create(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
    }
    fs::rename(tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;

    fn store() -> (tempfile::TempDir, FontStore) {
        let temp = tempfile::tempdir().unwrap();
        let store = FontStore::new(temp.path().join("fonts"));
        (temp, store)
    }

    #[test]
    fn validates_supported_font_headers_and_rejects_ttc_and_garbage() {
        for (bytes, ext) in [
            (&[0x00, 0x01, 0x00, 0x00][..], "ttf"),
            (b"true".as_slice(), "ttf"),
            (b"OTTO".as_slice(), "otf"),
            (b"wOFF".as_slice(), "woff"),
            (b"wOF2".as_slice(), "woff2"),
        ] {
            assert_eq!(validate_font_magic(bytes).unwrap(), ext);
        }
        assert!(validate_font_magic(b"ttcf").unwrap_err().contains("字体合集(.ttc)"));
        assert!(validate_font_magic(b"nope").unwrap_err().contains("文件头"));
    }

    #[test]
    fn import_deduplicates_loads_and_removes_font_and_index_item() {
        let (temp, store) = store();
        let source = temp.path().join("测试字体.ttf");
        fs::write(&source, [0x00, 0x01, 0x00, 0x00, 1, 2]).unwrap();
        let imported = store.import_font(&source).unwrap();
        assert_eq!(imported.name, "测试字体");
        assert_eq!(store.load_font(&imported.id).unwrap(), [0x00, 0x01, 0x00, 0x00, 1, 2]);
        let duplicate = temp.path().join("另一个名字.ttf");
        fs::write(&duplicate, [0x00, 0x01, 0x00, 0x00, 1, 2]).unwrap();
        assert_eq!(store.import_font(&duplicate).unwrap(), imported);
        assert_eq!(store.list_fonts().unwrap(), vec![imported.clone()]);
        store.remove_font(&imported.id).unwrap();
        assert!(store.list_fonts().unwrap().is_empty());
        assert!(!store.dir.join(format!("{}.ttf", imported.id)).exists());
        let index: FontIndex = serde_json::from_slice(&fs::read(store.index_path()).unwrap()).unwrap();
        assert!(index.fonts.is_empty());
    }

    #[test]
    fn rejects_invalid_ids_and_oversized_font_files() {
        let (temp, store) = store();
        assert!(store.load_font("../../etc/passwd").unwrap_err().contains("ID"));
        assert!(store.remove_font("ABCDEF0123456789").unwrap_err().contains("ID"));
        let oversized = temp.path().join("large.ttf");
        File::create(&oversized).unwrap().set_len(MAX_FONT_BYTES + 1).unwrap();
        assert!(store.import_font(&oversized).unwrap_err().contains("50 MB"));
    }

    #[test]
    fn rejects_bad_magic_and_unsupported_extensions() {
        let (temp, store) = store();
        let bad = temp.path().join("bad.ttf");
        fs::write(&bad, b"not a font").unwrap();
        assert!(store.import_font(&bad).unwrap_err().contains("文件头"));
        let ext = temp.path().join("font.ttc");
        fs::write(&ext, b"ttcf").unwrap();
        assert!(store.import_font(&ext).unwrap_err().contains("字体合集(.ttc)"));
    }
}
