//! Extracts plain text from EPUB archives without writing their contents to disk.
use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read};
use zip::ZipArchive;

const ENTRY_LIMIT: u64 = 50 * 1024 * 1024;
const TOTAL_LIMIT: u64 = 300 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chapter {
    pub title: String,
    pub start: usize,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EpubText {
    pub text: String,
    pub title_from_opf: Option<String>,
    pub chapters: Vec<Chapter>,
}

fn damaged() -> String {
    "文件过大或已损坏".into()
}
fn local_name(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}
fn decode_xml(bytes: &[u8]) -> String {
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(256)]).to_ascii_lowercase();
    let label = head.find("encoding").and_then(|i| {
        let tail = &head[i + 8..];
        let q = tail.find(['\'', '"'])?;
        let rest = &tail[q + 1..];
        Some(rest[..rest.find(['\'', '"'])?].to_string())
    });
    if let Some(label) = label {
        if let Some(enc) = encoding_rs::Encoding::for_label(label.as_bytes()) {
            return enc.decode(bytes).0.into_owned();
        }
    }
    String::from_utf8_lossy(bytes).into_owned()
}
fn attrs(e: &quick_xml::events::BytesStart<'_>) -> HashMap<String, String> {
    e.attributes()
        .flatten()
        .filter_map(|a| {
            let k = a.key.as_ref().to_string();
            a.normalized_value(quick_xml::XmlVersion::Implicit1_0)
                .ok()
                .map(|v| (k, v.into_owned()))
        })
        .collect()
}
fn read_entry<R: Read + std::io::Seek>(
    zip: &mut ZipArchive<R>,
    name: &str,
    total: &mut u64,
) -> Result<Vec<u8>, String> {
    let f = zip.by_name(name).map_err(|_| damaged())?;
    if f.size() > ENTRY_LIMIT || total.saturating_add(f.size()) > TOTAL_LIMIT {
        return Err(damaged());
    }
    let cap = f.size() as usize;
    let mut data = Vec::with_capacity(cap);
    f.take(ENTRY_LIMIT + 1)
        .read_to_end(&mut data)
        .map_err(|_| damaged())?;
    if data.len() as u64 > ENTRY_LIMIT {
        return Err(damaged());
    }
    if total.saturating_add(data.len() as u64) > TOTAL_LIMIT {
        return Err(damaged());
    }
    *total += data.len() as u64;
    Ok(data)
}
fn clean_path(base: &str, href: &str) -> String {
    let h = href
        .split('#')
        .next()
        .unwrap_or(href)
        .split('?')
        .next()
        .unwrap_or("");
    let joined = if h.starts_with('/') {
        h.trim_start_matches('/').to_string()
    } else if base.is_empty() {
        h.to_string()
    } else {
        format!("{base}/{h}")
    };
    let mut parts: Vec<&str> = Vec::new();
    for p in joined.split('/') {
        match p {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            _ => parts.push(p),
        }
    }
    parts.join("/")
}
fn html_unescape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i + 1..];
        let Some(j) = rest.find(';') else {
            out.push('&');
            continue;
        };
        let entity = &rest[..j];
        let value = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            _ => entity
                .strip_prefix("#x")
                .or_else(|| entity.strip_prefix("#X"))
                .and_then(|n| u32::from_str_radix(n, 16).ok())
                .or_else(|| entity.strip_prefix('#').and_then(|n| n.parse().ok()))
                .and_then(char::from_u32),
        };
        if let Some(c) = value {
            out.push(c);
        } else {
            out.push('&');
            out.push_str(entity);
            out.push(';');
        }
        rest = &rest[j + 1..];
    }
    out.push_str(rest);
    out
}
fn ensure_newlines(out: &mut String, count: usize) {
    let trailing = out.chars().rev().take_while(|c| *c == '\n').count();
    for _ in trailing..count {
        out.push('\n');
    }
}
fn xml_events(text: &str) -> Result<Vec<quick_xml::events::Event<'static>>, String> {
    let mut r = quick_xml::Reader::from_str(text);
    r.config_mut().check_end_names = false;
    let mut out = Vec::new();
    loop {
        match r.read_event() {
            Ok(quick_xml::events::Event::Eof) => break,
            Ok(e) => out.push(e.into_owned()),
            Err(_) => return Err(damaged()),
        }
    }
    Ok(out)
}
fn parse_container(xml: &str) -> Result<String, String> {
    let events = xml_events(xml)?;
    for e in events {
        if let quick_xml::events::Event::Start(s) | quick_xml::events::Event::Empty(s) = e {
            if local_name(s.name().as_ref()) == "rootfile" {
                if let Some(p) = attrs(&s).get("full-path") {
                    return Ok(p.clone());
                }
            }
        }
    }
    Err(damaged())
}
fn parse_opf(
    xml: &str,
) -> Result<(Option<String>, HashMap<String, String>, Vec<(String, bool)>), String> {
    use quick_xml::events::Event;
    let events = xml_events(xml)?;
    let mut title = None;
    let mut title_text = String::new();
    let mut manifest = HashMap::new();
    let mut spine = Vec::new();
    let mut in_title = false;
    let mut in_spine = false;
    for e in events {
        match e {
            Event::Start(s) | Event::Empty(s) => {
                let name = s.name();
                let n = local_name(name.as_ref());
                let a = attrs(&s);
                if n == "item" {
                    if let (Some(id), Some(href)) = (a.get("id"), a.get("href")) {
                        manifest.insert(id.clone(), href.clone());
                    }
                } else if n == "itemref" && in_spine {
                    if let Some(id) = a.get("idref") {
                        spine.push((
                            id.clone(),
                            a.get("linear").map(|s| s.as_str()) != Some("no"),
                        ));
                    }
                } else if n == "spine" {
                    in_spine = true;
                } else if n == "title" {
                    in_title = true;
                }
            }
            Event::End(e) => {
                let name = e.name();
                let n = local_name(name.as_ref());
                if n == "spine" {
                    in_spine = false;
                }
                if n == "title" {
                    in_title = false;
                    if title.is_none() {
                        title = Some(title_text.trim().to_string());
                    }
                }
            }
            Event::Text(t) if in_title => title_text.push_str(t.as_ref()),
            Event::GeneralRef(r) if in_title => {
                title_text.push_str(&html_unescape(&format!("&{};", r.as_ref())))
            }
            _ => {}
        }
    }
    if spine.is_empty() {
        return Err(damaged());
    }
    Ok((title, manifest, spine))
}
fn xhtml_text(xml: &str) -> Result<String, String> {
    use quick_xml::events::Event;
    let events = xml_events(xml)?;
    let blocks: [&str; 13] = [
        "p",
        "div",
        "h1",
        "h2",
        "h3",
        "h4",
        "h5",
        "h6",
        "li",
        "br",
        "tr",
        "blockquote",
        "section",
    ];
    let mut out = String::new();
    let mut skip: Vec<String> = Vec::new();
    for e in events {
        match e {
            Event::Start(s) => {
                let n = local_name(s.name().as_ref()).to_ascii_lowercase();
                if matches!(n.as_str(), "script" | "style" | "head") {
                    skip.push(n.clone());
                }
                if skip.is_empty()
                    && n.len() == 2
                    && n.starts_with('h')
                    && n.as_bytes()[1].is_ascii_digit()
                {
                    ensure_newlines(&mut out, 2);
                }
            }
            Event::End(e) => {
                let n = local_name(e.name().as_ref()).to_ascii_lowercase();
                if skip.last() == Some(&n) {
                    skip.pop();
                }
                if skip.is_empty() && blocks.contains(&n.as_str()) {
                    if n.starts_with('h') && n.len() == 2 {
                        ensure_newlines(&mut out, 2);
                    } else {
                        out.push('\n');
                    }
                }
            }
            Event::Empty(s) => {
                let name = s.name();
                let n = local_name(name.as_ref());
                if skip.is_empty() && blocks.contains(&n) {
                    out.push('\n');
                }
            }
            Event::Text(t) if skip.is_empty() => {
                let decoded = html_unescape(t.as_ref());
                out.push_str(&decoded.replace('\u{a0}', " "));
            }
            Event::GeneralRef(r) if skip.is_empty() => {
                out.push_str(&html_unescape(&format!("&{};", r.as_ref())).replace('\u{a0}', " "))
            }
            Event::CData(t) if skip.is_empty() => out.push_str(t.as_ref()),
            _ => {}
        }
    }
    let mut lines = Vec::new();
    let mut blank = 0;
    for line in out.split('\n') {
        let line = line.trim();
        if line.is_empty() {
            blank += 1;
            if blank <= 2 {
                lines.push("");
            }
        } else {
            blank = 0;
            lines.push(line);
        }
    }
    Ok(lines.join("\n").trim().to_string())
}

pub fn extract(bytes: &[u8]) -> Result<EpubText, String> {
    if bytes.len() < 4 || &bytes[..2] != b"PK" {
        return Err(damaged());
    }
    let mut zip = ZipArchive::new(Cursor::new(bytes)).map_err(|_| damaged())?;
    let mut total = 0;
    let container = read_entry(&mut zip, "META-INF/container.xml", &mut total)?;
    let opf_path = parse_container(&decode_xml(&container))?;
    let opf = read_entry(&mut zip, &opf_path, &mut total)?;
    let opf_string = decode_xml(&opf);
    let (title, manifest, spine) = parse_opf(&opf_string)?;
    let base = opf_path.rsplit_once('/').map(|x| x.0).unwrap_or("");
    let encrypted = if zip.file_names().any(|n| n == "META-INF/encryption.xml") {
        let b = read_entry(&mut zip, "META-INF/encryption.xml", &mut total)?;
        let ev = xml_events(&decode_xml(&b))?;
        let mut set = HashSet::new();
        for e in ev {
            match e {
                quick_xml::events::Event::Start(s) | quick_xml::events::Event::Empty(s)
                    if s.name().as_ref() == "CipherReference" =>
                {
                    if let Some(v) = attrs(&s).get("URI") {
                        set.insert(clean_path("", v));
                    }
                }
                _ => {}
            }
        }
        set
    } else {
        HashSet::new()
    };
    let mut chunks = Vec::new();
    let mut chapters = Vec::new();
    let mut text_offset = 0usize;
    for (id, linear) in spine {
        if !linear {
            continue;
        }
        let Some(href) = manifest.get(&id) else {
            continue;
        };
        let path = clean_path(base, href);
        if encrypted.contains(&path) {
            return Err("此书受版权保护,无法打开".into());
        }
        if let Ok(entry) = zip.by_name(&path) {
            if entry.size() > ENTRY_LIMIT || total.saturating_add(entry.size()) > TOTAL_LIMIT {
                return Err(damaged());
            }
        }
        let content = match read_entry(&mut zip, &path, &mut total) {
            Ok(b) => xhtml_text(&decode_xml(&b)).unwrap_or_else(|_| "(本章无法解析)".into()),
            Err(_) => "(本章无法解析)".into(),
        };
        if content.is_empty() {
            continue;
        }
        if !chunks.is_empty() {
            chunks.push("\n\n".to_string());
            text_offset += 2;
        }
        let start = text_offset;
        text_offset += content.encode_utf16().count();
        chapters.push(Chapter { title: id, start });
        chunks.push(content);
    }
    let text = chunks.concat();
    if text.is_empty() {
        return Err(damaged());
    }
    Ok(EpubText {
        text,
        title_from_opf: title,
        chapters,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture(name: &str) -> Vec<u8> {
        std::fs::read(format!("../../tests/fixtures/epub/{name}")).unwrap()
    }
    #[test]
    fn extracts_normal_spine_order_and_entities() {
        let e = extract(&fixture("01-normal.epub")).unwrap();
        assert!(e.text.find("第一章").unwrap() < e.text.find("第二章内容").unwrap());
        assert!(e.text.contains("合成内容 &安全"));
        assert!(!e.text.contains("<p>"));
        assert_eq!(e.title_from_opf.as_deref(), Some("轻读合成 EPUB"));
    }
    #[test]
    fn follows_spine_not_filename_order() {
        let e = extract(&fixture("02-reversed.epub")).unwrap();
        assert!(e.text.find("第二章内容").unwrap() < e.text.find("第一章").unwrap());
    }
    #[test]
    fn tolerates_html_entities_and_malformed_markup() {
        let e = extract(&fixture("03-malformed.xhtml.epub")).unwrap();
        assert!(e.text.contains("甲 乙 & 中"), "{}", e.text);
    }
    #[test]
    fn skips_non_linear_and_empty_chapters() {
        let e = extract(&fixture("04-nonlinear.epub")).unwrap();
        assert!(!e.text.contains("不得出现"));
        let empty = extract(&fixture("05-empty.epub")).unwrap();
        assert!(empty.text.contains("第一章"));
    }
    #[test]
    fn honors_gbk_xml_declaration() {
        let e = extract(&fixture("06-gbk.epub")).unwrap();
        assert!(e.text.contains("中文章节合成文本"));
    }
    #[test]
    fn damaged_chapter_does_not_fail_the_book() {
        let e = extract(&fixture("07-damaged-chapter.epub")).unwrap();
        assert!(e.text.contains("(本章无法解析)"));
        assert!(e.text.contains("第一章"));
    }
    #[test]
    fn encrypted_spine_entry_is_rejected() {
        assert_eq!(
            extract(&fixture("08-drm.epub")).unwrap_err(),
            "此书受版权保护,无法打开"
        );
    }
    #[test]
    fn rejects_json_pseudo_epub_and_zip_bomb() {
        assert_eq!(
            extract(&fixture("09-json.epub")).unwrap_err(),
            "文件过大或已损坏"
        );
        assert_eq!(
            extract(&fixture("10-zip-bomb.epub")).unwrap_err(),
            "文件过大或已损坏"
        );
    }
}
