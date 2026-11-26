//! Pure JSON parsing for Komga's REST API.
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryInfo {
    pub id: String,
    pub name: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SeriesInfo {
    pub id: String,
    pub name: String,
    pub books_count: u32,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BookInfo {
    pub id: String,
    pub name: String,
    pub number: String,
    pub number_sort: String,
    pub pages_count: u32,
    pub status: String,
    pub profile: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BookDetail {
    pub id: String,
    pub name: String,
    pub series_id: String,
    pub number: String,
    pub number_sort: String,
    pub pages_count: u32,
    pub status: String,
    pub profile: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PageInfo {
    pub index: usize,
    pub name: String,
    pub width: u32,
    pub height: u32,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Page<T> {
    pub items: Vec<T>,
    pub page: u32,
    pub total_pages: u32,
}

fn arr(v: &Value) -> Result<&[Value], String> {
    v.as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| "Komga 返回的数据无法识别".into())
}
fn strf(v: &Value, key: &str) -> Result<String, String> {
    v.get(key)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| "Komga 返回的数据无法识别".into())
}
fn u32f(v: &Value, key: &str) -> u32 {
    v.get(key)
        .and_then(Value::as_u64)
        .unwrap_or(0)
        .min(u32::MAX as u64) as u32
}
fn media(v: &Value) -> (&str, &str, u32) {
    (
        v.pointer("/media/status")
            .and_then(Value::as_str)
            .unwrap_or("UNKNOWN"),
        v.pointer("/media/mediaProfile")
            .and_then(Value::as_str)
            .unwrap_or("UNKNOWN"),
        v.pointer("/media/pagesCount")
            .and_then(Value::as_u64)
            .unwrap_or(0) as u32,
    )
}
pub fn parse_libraries(v: &Value) -> Result<Vec<LibraryInfo>, String> {
    arr(v)?
        .iter()
        .map(|x| {
            Ok(LibraryInfo {
                id: strf(x, "id")?,
                name: strf(x, "name")?,
            })
        })
        .collect()
}
pub fn parse_series(v: &Value) -> Result<Page<SeriesInfo>, String> {
    parse_page(v, |x| {
        Ok(SeriesInfo {
            id: strf(x, "id")?,
            name: strf(x, "name")?,
            books_count: u32f(x, "booksCount"),
        })
    })
}
pub fn parse_books(v: &Value) -> Result<Page<BookInfo>, String> {
    parse_page(v, |x| {
        let (status, profile, pages_count) = media(x);
        let number = x
            .get("number")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .or_else(|| x.get("number").map(ToString::to_string))
            .unwrap_or_default();
        let number_sort = number_sort(x);
        Ok(BookInfo {
            id: strf(x, "id")?,
            name: strf(x, "name")?,
            number,
            number_sort,
            pages_count,
            status: status.into(),
            profile: profile.into(),
        })
    })
}
fn parse_page<T>(
    v: &Value,
    mut f: impl FnMut(&Value) -> Result<T, String>,
) -> Result<Page<T>, String> {
    let content = v
        .get("content")
        .or_else(|| v.get("items"))
        .unwrap_or(&Value::Null);
    let items = arr(content)?
        .iter()
        .map(&mut f)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Page {
        items,
        page: u32f(v, "number"),
        total_pages: u32f(v, "totalPages"),
    })
}
pub fn parse_book(v: &Value) -> Result<BookDetail, String> {
    let (status, profile, pages_count) = media(v);
    let number = v
        .get("number")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .or_else(|| v.get("number").map(ToString::to_string))
        .unwrap_or_default();
    Ok(BookDetail {
        id: strf(v, "id")?,
        name: strf(v, "name")?,
        series_id: v
            .get("seriesId")
            .and_then(Value::as_str)
            .or_else(|| v.pointer("/series/id").and_then(Value::as_str))
            .unwrap_or("")
            .into(),
        number,
        number_sort: number_sort(v),
        pages_count,
        status: status.into(),
        profile: profile.into(),
    })
}

fn number_sort(v: &Value) -> String {
    v.pointer("/metadata/numberSort")
        .or_else(|| v.get("numberSort"))
        .or_else(|| v.get("number"))
        .map(|value| match value {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        })
        .unwrap_or_default()
}

/// Returns the first supported neighboring book after sorting by Komga's `numberSort`.
/// Up to five unsupported books may be skipped.
pub fn neighbor_by_number_sort(
    books: &[BookInfo],
    current_id: &str,
    direction: &str,
) -> Option<BookInfo> {
    if !matches!(direction, "next" | "previous") {
        return None;
    }
    let mut sorted = books.to_vec();
    sorted.sort_by(|a, b| compare_number_sort(&a.number_sort, &b.number_sort).then(a.id.cmp(&b.id)));
    let index = sorted.iter().position(|book| book.id == current_id)?;
    let candidate_indexes: Box<dyn Iterator<Item = usize>> = if direction == "next" {
        Box::new(index + 1..sorted.len())
    } else {
        Box::new((0..index).rev())
    };
    let mut skipped = 0;
    for candidate_index in candidate_indexes {
        let candidate = &sorted[candidate_index];
        if candidate.status == "READY" && candidate.profile == "DIVINA" {
            return Some(candidate.clone());
        }
        if skipped == 5 {
            break;
        }
        skipped += 1;
    }
    None
}

fn compare_number_sort(a: &str, b: &str) -> std::cmp::Ordering {
    match (a.parse::<f64>(), b.parse::<f64>()) {
        (Ok(a), Ok(b)) => a.total_cmp(&b),
        _ => a.cmp(b),
    }
}
pub fn parse_pages(v: &Value) -> Result<Vec<PageInfo>, String> {
    arr(v)?
        .iter()
        .map(|x| {
            let n = x
                .get("number")
                .and_then(Value::as_u64)
                .ok_or("Komga 页码无效")?;
            let w = x.get("width").and_then(Value::as_u64).unwrap_or(0) as u32;
            let h = x.get("height").and_then(Value::as_u64).unwrap_or(0) as u32;
            let (width, height) = if w == 0 || h == 0 { (1, 2) } else { (w, h) };
            Ok(PageInfo {
                index: n.saturating_sub(1) as usize,
                name: x
                    .get("fileName")
                    .and_then(Value::as_str)
                    .unwrap_or("漫画页")
                    .to_string(),
                width,
                height,
            })
        })
        .collect()
}
pub fn error_for_status(status: u16) -> String {
    match status {
        401 => "Komga 用户名或密码错误(或 API Key 无效)".into(),
        403 => "当前账号没有读图权限(需要 PAGE_STREAMING)".into(),
        404 => "书或页面不存在".into(),
        n => format!("服务器返回 HTTP {n}"),
    }
}
pub fn has_page_streaming(v: &Value) -> bool {
    v.get("roles")
        .and_then(Value::as_array)
        .is_some_and(|roles| roles.iter().any(|r| r.as_str() == Some("PAGE_STREAMING")))
}
pub fn is_admin(v: &Value) -> bool {
    v.get("roles")
        .and_then(Value::as_array)
        .is_some_and(|roles| roles.iter().any(|r| r.as_str() == Some("ADMIN")))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_gate_fixtures_and_page_index() {
        let v: Value = serde_json::json!([{"number":1,"fileName":"01.jpg","width":2800,"height":4059,"mediaType":"image/jpeg"}]);
        let p = parse_pages(&v).unwrap();
        assert_eq!(p[0].index, 0);
        assert_eq!(p[0].name, "01.jpg");
    }
    #[test]
    fn parses_library_series_books_and_detail() {
        let libs = parse_libraries(&serde_json::json!([{"id":"l1","name":"Library"}])).unwrap();
        assert_eq!(libs[0].id, "l1");
        let s=parse_series(&serde_json::json!({"content":[{"id":"s1","name":"Series","booksCount":4}],"number":0,"totalPages":2})).unwrap();
        assert_eq!(s.items[0].books_count, 4);
        let b=parse_books(&serde_json::json!({"content":[{"id":"b1","name":"Book","number":"1","media":{"status":"READY","mediaProfile":"DIVINA","pagesCount":40}}],"number":0,"totalPages":1})).unwrap();
        assert_eq!(b.items[0].status, "READY");
        assert_eq!(b.items[0].profile, "DIVINA");
        assert_eq!(b.items[0].number_sort, "1");
        let d=parse_book(&serde_json::json!({"id":"b1","name":"Book","seriesId":"s1","media":{"status":"PROCESSING","mediaProfile":"EPUB","pagesCount":2}})).unwrap();
        assert_eq!(d.status, "PROCESSING");
        assert_eq!(d.profile, "EPUB");
    }

    fn book(id: &str, number_sort: &str, status: &str, profile: &str) -> BookInfo {
        BookInfo {
            id: id.into(), name: id.into(), number: number_sort.into(),
            number_sort: number_sort.into(), pages_count: 10,
            status: status.into(), profile: profile.into(),
        }
    }

    #[test]
    fn number_sort_neighbor_orders_and_skips_unsupported_books() {
        let books = vec![
            book("b10", "10", "READY", "DIVINA"),
            book("b4-pdf", "4", "READY", "PDF"),
            book("b2", "2", "READY", "DIVINA"),
            book("b1", "1", "READY", "DIVINA"),
            book("b3-processing", "3", "PROCESSING", "DIVINA"),
        ];
        assert_eq!(neighbor_by_number_sort(&books, "b1", "next").unwrap().id, "b2");
        assert_eq!(neighbor_by_number_sort(&books, "b2", "next").unwrap().id, "b10");
        assert_eq!(neighbor_by_number_sort(&books, "b10", "previous").unwrap().id, "b2");
        assert_eq!(neighbor_by_number_sort(&books, "missing", "next"), None);
        assert_eq!(neighbor_by_number_sort(&books, "b1", "sideways"), None);
    }

    #[test]
    fn number_sort_neighbor_skips_at_most_five_unsupported_books() {
        let mut books = vec![book("current", "0", "READY", "DIVINA")];
        for i in 1..=6 {
            books.push(book(&format!("bad-{i}"), &i.to_string(), "PROCESSING", "DIVINA"));
        }
        books.push(book("good-7", "7", "READY", "DIVINA"));
        assert_eq!(neighbor_by_number_sort(&books, "current", "next"), None);
        books.retain(|book| book.id != "bad-6");
        books.retain(|book| book.id != "good-7");
        books.push(book("good-6", "6", "READY", "DIVINA"));
        assert_eq!(neighbor_by_number_sort(&books, "current", "next").unwrap().id, "good-6");
    }
    #[test]
    fn status_errors_and_missing_dimensions() {
        assert_eq!(
            error_for_status(401),
            "Komga 用户名或密码错误(或 API Key 无效)"
        );
        assert_eq!(
            error_for_status(403),
            "当前账号没有读图权限(需要 PAGE_STREAMING)"
        );
        assert_eq!(error_for_status(404), "书或页面不存在");
        assert_eq!(error_for_status(429), "服务器返回 HTTP 429");
        let p =
            parse_pages(&serde_json::json!([{"number":2,"fileName":"p.jpg","width":0}])).unwrap();
        assert_eq!((p[0].width, p[0].height), (1, 2));
    }
    #[test]
    fn accepts_gate_fixtures() {
        let l: Value = serde_json::from_str(include_str!(
            "../../../tests/fixtures/komga/libraries-excerpt.json"
        ))
        .unwrap();
        assert_eq!(parse_libraries(&l).unwrap()[0].name, "Synthetic Library");
        let s: Value = serde_json::from_str(include_str!(
            "../../../tests/fixtures/komga/series-excerpt.json"
        ))
        .unwrap();
        assert_eq!(parse_series(&s).unwrap().items[0].books_count, 3);
        let b: Value = serde_json::from_str(include_str!(
            "../../../tests/fixtures/komga/books-excerpt.json"
        ))
        .unwrap();
        assert_eq!(parse_books(&b).unwrap().items[0].status, "READY");
        let p: Value = serde_json::from_str(include_str!(
            "../../../tests/fixtures/komga/pages-first-two.json"
        ))
        .unwrap();
        assert_eq!(parse_pages(&p).unwrap()[0].index, 0);
        let d: Value = serde_json::from_str(include_str!(
            "../../../tests/fixtures/komga/book-detail-sample.json"
        ))
        .unwrap();
        assert_eq!(
            d.pointer("/media/mediaProfile").and_then(Value::as_str),
            Some("SYNTHETIC")
        );
        let user: Value =
            serde_json::from_str(include_str!("../../../tests/fixtures/komga/user-me.json"))
                .unwrap();
        assert!(has_page_streaming(&user));
        assert!(is_admin(&user));
    }
}
