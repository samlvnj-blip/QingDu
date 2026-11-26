//! TXT 字节 → 文本。原始文件从不被修改，这里只产生用于显示的字符串。

use encoding_rs::{GB18030, UTF_16BE, UTF_16LE};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decoded {
    /// 已统一为 `\n` 换行的显示文本
    pub text: String,
    /// 给用户看的编码名称
    pub encoding: &'static str,
    /// 解码过程中是否出现了无法识别的字节（已用 U+FFFD 替代）
    pub lossy: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodeError {
    /// 内容含大量二进制特征（如 NUL 字节），不像文本文件
    NotText,
}

/// 识别并解码 TXT 字节。顺序：BOM（UTF-8/UTF-16）→ 严格 UTF-8 → GB18030（兼容 GBK/GB2312）。
pub fn decode_text(bytes: &[u8]) -> Result<Decoded, DecodeError> {
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        let (text, lossy) = utf8_lossy_flag(rest);
        return Ok(finish(text, "UTF-8 (BOM)", lossy));
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        let (cow, had_errors) = UTF_16LE.decode_without_bom_handling(rest);
        return Ok(finish(cow.into_owned(), "UTF-16 LE", had_errors));
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        let (cow, had_errors) = UTF_16BE.decode_without_bom_handling(rest);
        return Ok(finish(cow.into_owned(), "UTF-16 BE", had_errors));
    }

    // 没有 BOM 的 UTF-16 之外，文本里出现 NUL 基本可判定为二进制文件。
    if bytes.iter().take(8192).any(|&b| b == 0) {
        return Err(DecodeError::NotText);
    }

    match std::str::from_utf8(bytes) {
        Ok(s) => Ok(finish(s.to_owned(), "UTF-8", false)),
        Err(e) => {
            // 文件末尾被截断的半个字符：仍按 UTF-8 处理，不误判成 GBK。
            if e.error_len().is_none() && bytes.len() - e.valid_up_to() < 4 {
                let (text, _) = utf8_lossy_flag(bytes);
                return Ok(finish(text, "UTF-8", true));
            }
            let (cow, had_errors) = GB18030.decode_without_bom_handling(bytes);
            Ok(finish(cow.into_owned(), "GB18030/GBK", had_errors))
        }
    }
}

fn utf8_lossy_flag(bytes: &[u8]) -> (String, bool) {
    match std::str::from_utf8(bytes) {
        Ok(s) => (s.to_owned(), false),
        Err(_) => (String::from_utf8_lossy(bytes).into_owned(), true),
    }
}

fn finish(text: String, encoding: &'static str, lossy: bool) -> Decoded {
    Decoded {
        text: normalize_newlines(&text),
        encoding,
        lossy,
    }
}

/// `\r\n` 和单独的 `\r` 统一成 `\n`。只影响显示文本。
pub fn normalize_newlines(s: &str) -> String {
    if !s.contains('\r') {
        return s.to_owned();
    }
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            out.push('\n');
        } else {
            out.push(c);
        }
    }
    out
}

/// 书籍稳定身份：基于**原始文件字节**的 SHA-256 前 128 位。
/// 同名不同内容 → 不同 id；文件被移动/改名 → 同一 id，进度保留。
pub fn book_id_for_local_bytes(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut id = String::from("local:");
    for b in &digest[..16] {
        id.push_str(&format!("{b:02x}"));
    }
    id
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gb(s: &str) -> Vec<u8> {
        let (bytes, _, errors) = GB18030.encode(s);
        assert!(!errors);
        bytes.into_owned()
    }

    const SAMPLE: &str = "第一章 极寒降临\n气温骤降到零下五十度，“十米之内，皆我所有”。\n";

    #[test]
    fn utf8_plain() {
        let d = decode_text(SAMPLE.as_bytes()).unwrap();
        assert_eq!(d.text, SAMPLE);
        assert_eq!(d.encoding, "UTF-8");
        assert!(!d.lossy);
    }

    #[test]
    fn utf8_with_bom_strips_bom() {
        let mut b = vec![0xEF, 0xBB, 0xBF];
        b.extend_from_slice(SAMPLE.as_bytes());
        let d = decode_text(&b).unwrap();
        assert_eq!(d.text, SAMPLE);
        assert_eq!(d.encoding, "UTF-8 (BOM)");
        assert!(!d.text.starts_with('\u{FEFF}'));
    }

    #[test]
    fn gbk_chinese_is_decoded_not_garbled() {
        let d = decode_text(&gb(SAMPLE)).unwrap();
        assert_eq!(d.text, SAMPLE);
        assert_eq!(d.encoding, "GB18030/GBK");
        assert!(!d.lossy);
    }

    #[test]
    fn gb18030_four_byte_characters() {
        // 𠮷 (U+20BB7) 在 GB18030 中是四字节字符，GBK 无法表示
        let s = "𠮷野家 测试";
        let d = decode_text(&gb(s)).unwrap();
        assert_eq!(d.text, s);
    }

    #[test]
    fn utf16_le_and_be_with_bom() {
        let mut le = vec![0xFF, 0xFE];
        for u in SAMPLE.encode_utf16() {
            le.extend_from_slice(&u.to_le_bytes());
        }
        assert_eq!(decode_text(&le).unwrap().text, SAMPLE);

        let mut be = vec![0xFE, 0xFF];
        for u in SAMPLE.encode_utf16() {
            be.extend_from_slice(&u.to_be_bytes());
        }
        let d = decode_text(&be).unwrap();
        assert_eq!(d.text, SAMPLE);
        assert_eq!(d.encoding, "UTF-16 BE");
    }

    #[test]
    fn crlf_and_cr_become_lf() {
        let d = decode_text("甲\r\n乙\r丙\n丁".as_bytes()).unwrap();
        assert_eq!(d.text, "甲\n乙\n丙\n丁");
    }

    #[test]
    fn lone_cr_pairs_not_merged_with_following_lf_incorrectly() {
        assert_eq!(normalize_newlines("a\r\r\nb"), "a\n\nb");
    }

    #[test]
    fn utf8_truncated_at_end_stays_utf8() {
        let mut b = "你好世界".as_bytes().to_vec();
        b.pop(); // 截断最后一个字符
        let d = decode_text(&b).unwrap();
        assert_eq!(d.encoding, "UTF-8");
        assert!(d.lossy);
        assert!(d.text.starts_with("你好世"));
    }

    #[test]
    fn invalid_bytes_in_gbk_are_flagged_lossy() {
        let mut b = gb("正常文本");
        b.extend_from_slice(&[0xFF, 0xFF, 0xFF]);
        let d = decode_text(&b).unwrap();
        assert!(d.lossy);
        assert!(d.text.starts_with("正常文本"));
    }

    #[test]
    fn binary_is_rejected() {
        let mut b = b"PK\x03\x04".to_vec();
        b.extend_from_slice(&[0u8; 64]);
        assert_eq!(decode_text(&b), Err(DecodeError::NotText));
    }

    #[test]
    fn empty_file_is_empty_utf8() {
        let d = decode_text(b"").unwrap();
        assert_eq!(d.text, "");
        assert_eq!(d.encoding, "UTF-8");
    }

    #[test]
    fn book_id_is_content_based() {
        let a = book_id_for_local_bytes(b"abc");
        assert_eq!(a, book_id_for_local_bytes(b"abc"));
        assert_ne!(a, book_id_for_local_bytes(b"abd"));
        assert!(a.starts_with("local:") && a.len() == 6 + 32);
    }
}
