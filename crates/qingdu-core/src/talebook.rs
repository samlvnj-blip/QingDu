use serde::Serialize;
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteBook {
    pub id: String,
    pub title: String,
    pub author: Option<String>,
    pub formats: Vec<String>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice {
    Txt,
    Epub,
    Convert { source: String },
    Unsupported(String),
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BookDetail {
    pub id: String,
    pub title: String,
    pub author: Option<String>,
    pub files: Vec<(String, u64)>,
}

pub fn choose_format(files: &[(String, u64)]) -> Choice {
    let has = |f: &str| files.iter().any(|(x, _)| x.eq_ignore_ascii_case(f));
    if has("txt") {
        Choice::Txt
    } else if has("epub") {
        Choice::Epub
    } else if has("azw3") {
        Choice::Convert {
            source: "AZW3".into(),
        }
    } else if has("mobi") {
        Choice::Convert {
            source: "MOBI".into(),
        }
    } else if has("pdf") {
        Choice::Unsupported("PDF 暂不支持".into())
    } else {
        Choice::Unsupported("暂不支持此格式".into())
    }
}
pub fn parse_books(value: &Value) -> Result<(u64, Vec<RemoteBook>), String> {
    if let Some(err) = value["err"].as_str().filter(|e| *e != "ok") {
        return Err(map_err(Some(err), value["msg"].as_str()));
    }
    let total = value["total"].as_u64().unwrap_or(0);
    let arr = value["books"].as_array().ok_or("书库返回格式无法识别")?;
    let books = arr
        .iter()
        .map(|b| {
            let formats = b["files"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|f| f["format"].as_str().map(str::to_lowercase))
                .collect();
            RemoteBook {
                id: b["id"]
                    .as_i64()
                    .map(|n| n.to_string())
                    .or_else(|| b["id"].as_str().map(str::to_owned))
                    .unwrap_or_default(),
                title: b["title"].as_str().unwrap_or("未命名").to_string(),
                author: b["author"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned),
                formats,
            }
        })
        .collect();
    Ok((total, books))
}
pub fn parse_detail(value: &Value) -> Result<BookDetail, String> {
    if let Some(err) = value["err"].as_str().filter(|e| *e != "ok") {
        return Err(map_err(Some(err), value["msg"].as_str()));
    }
    let b = &value["book"];
    if b.is_null() {
        return Err("服务器没有返回这本书的详情".into());
    }
    let id = b["id"]
        .as_i64()
        .map(|n| n.to_string())
        .or_else(|| b["id"].as_str().map(str::to_owned))
        .unwrap_or_default();
    let files = b["files"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|f| {
            f["format"]
                .as_str()
                .map(|fmt| (fmt.to_lowercase(), f["size"].as_u64().unwrap_or(0)))
        })
        .collect();
    Ok(BookDetail {
        id,
        title: b["title"].as_str().unwrap_or("未命名").into(),
        author: b["author"].as_str().map(str::to_owned),
        files,
    })
}
pub fn page_start(start: u32, returned: usize) -> u32 {
    start.saturating_add(returned as u32)
}
pub fn format_error(status: u16) -> Option<&'static str> {
    match status {
        401 => Some("需要登录:请在书库设置里填写账号"),
        403 => Some("没有下载权限"),
        404 => Some("该格式文件不存在"),
        429 => Some("今日下载次数已达上限"),
        300..=399 => Some("需要登录:请在书库设置里填写账号"),
        _ => None,
    }
}
pub fn convert_error(body: &str) -> Option<&'static str> {
    let v: Value = serde_json::from_str(body).ok()?;
    match v["err"].as_str()? {
        "user.need_login" => Some("需要登录:请在书库设置里填写账号"),
        "user.no_permission" => Some("当前账号没有转换权限"),
        "params.book.invalid" => Some("服务器认为这本书无法转换"),
        _ => None,
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TalebookInfo {
    pub title: Option<String>,
    pub version: Option<String>,
    pub books: Option<u64>,
    pub user: Option<String>,
    pub is_admin: Option<bool>,
    pub guest_read: Option<bool>,
    pub guest_download: Option<bool>,
    pub can_read: Option<bool>,
    pub can_download: Option<bool>,
    pub download_quota: Option<bool>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TestResult {
    pub ok: bool,
    pub title: Option<String>,
    pub version: Option<String>,
    pub books: Option<u64>,
    pub mode: String,
    pub user: Option<String>,
    pub is_admin: Option<bool>,
    pub message: String,
}

pub fn parse_user_info(json: &Value) -> TalebookInfo {
    let sys = &json["sys"];
    let permissions = &json["user_permissions"];
    let user = &permissions["user"];
    TalebookInfo {
        title: sys["title"].as_str().map(str::to_owned),
        version: sys["version"].as_str().map(str::to_owned),
        books: sys["books"].as_u64(),
        user: user["username"]
            .as_str()
            .filter(|s| *s != "REDACTED")
            .map(str::to_owned),
        is_admin: user["is_admin"].as_bool(),
        guest_read: sys["guest_read"].as_bool(),
        guest_download: sys["guest_download"].as_bool(),
        can_read: permissions["read"].as_bool(),
        can_download: permissions["download"].as_bool(),
        download_quota: permissions["download_quota"]
            .as_bool()
            .or(sys["download_quota"].as_bool()),
    }
}

pub fn parse_user_info_json(json: &str) -> Result<TalebookInfo, String> {
    let value: Value =
        serde_json::from_str(json).map_err(|_| "这个地址能访问,但不像是 TaleBook".to_string())?;
    if let Some(err) = value["err"].as_str().filter(|e| *e != "ok") {
        return Err(map_err(Some(err), value["msg"].as_str()));
    }
    Ok(parse_user_info(&value))
}

pub fn parse_login_json(json: &str) -> Result<(), String> {
    let value: Value =
        serde_json::from_str(json).map_err(|_| "这个地址能访问,但不像是 TaleBook".to_string())?;
    if value["err"].as_str() == Some("ok") {
        Ok(())
    } else {
        Err(map_err(value["err"].as_str(), value["msg"].as_str()))
    }
}

pub fn map_err(err: Option<&str>, msg: Option<&str>) -> String {
    match err.unwrap_or("") {
        "params.invalid" => "用户名或密码错误".into(),
        "params.no_user" => "没有这个用户".into(),
        "permission.inactive" => "账号未激活,请联系书库管理员".into(),
        "user.need_login" => "需要登录".into(),
        _ => format!("服务器返回:{}", msg.unwrap_or("未知错误")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture(name: &str) -> Value {
        serde_json::from_str(
            &std::fs::read_to_string(format!("../../tests/fixtures/talebook/{name}")).unwrap(),
        )
        .unwrap()
    }
    #[test]
    fn parses_talebook_fixtures_and_optional_fields() {
        let sys = parse_user_info(&fixture("system-info.json"));
        assert_eq!(sys.title.as_deref(), Some("TaleBook"));
        assert_eq!(sys.version.as_deref(), Some("v0.0-test"));
        assert_eq!(sys.books, Some(12));
        let guest = parse_user_info(&fixture("guest-info.json"));
        assert_eq!(guest, TalebookInfo::default());
        let user = parse_user_info(&fixture("user-permissions.json"));
        assert_eq!(user.is_admin, Some(true));
        assert_eq!(user.guest_read, None);
        assert_eq!(user.guest_download, None);
        assert_eq!(user.can_read, Some(true));
        assert_eq!(user.can_download, Some(true));
        assert_eq!(user.download_quota, Some(false));
    }
    #[test]
    fn maps_fixture_and_known_errors() {
        let f = fixture("sign-in-error.json");
        assert_eq!(
            map_err(f["err"].as_str(), f["msg"].as_str()),
            "用户名或密码错误"
        );
        assert_eq!(map_err(Some("params.no_user"), None), "没有这个用户");
        assert_eq!(
            map_err(Some("permission.inactive"), None),
            "账号未激活,请联系书库管理员"
        );
        assert_eq!(map_err(Some("user.need_login"), None), "需要登录");
        assert_eq!(map_err(Some("other"), Some("失败")), "服务器返回:失败");
    }
    #[test]
    fn chooses_formats_with_required_precedence() {
        use Choice::*;
        assert_eq!(choose_format(&[("txt".into(), 1), ("azw3".into(), 2)]), Txt);
        assert_eq!(
            choose_format(&[("epub".into(), 1), ("azw3".into(), 2)]),
            Epub
        );
        assert_eq!(
            choose_format(&[("mobi".into(), 1)]),
            Convert {
                source: "MOBI".into()
            }
        );
        assert_eq!(
            choose_format(&[("azw3".into(), 1)]),
            Convert {
                source: "AZW3".into()
            }
        );
        assert_eq!(
            choose_format(&[("azw".into(), 1)]),
            Unsupported("暂不支持此格式".into())
        );
        assert_eq!(
            choose_format(&[("pdf".into(), 1)]),
            Unsupported("PDF 暂不支持".into())
        );
        assert_eq!(
            choose_format(&[("cbz".into(), 1)]),
            Unsupported("暂不支持此格式".into())
        );
    }
    #[test]
    fn parses_synthetic_lists_and_detail() {
        let list:Value=serde_json::from_str(r#"{"err":"ok","title":"合成","total":1,"books":[{"id":7,"title":"样本","author":"甲","files":[{"format":"epub","size":123}]}]}"#).unwrap();
        let (total, books) = parse_books(&list).unwrap();
        assert_eq!(total, 1);
        assert_eq!(books[0].formats, vec!["epub"]);
        assert_eq!(books[0].author.as_deref(), Some("甲"));
        let detail = parse_detail(&fixture("book-detail.json")).unwrap();
        assert_eq!(detail.id, "42");
        assert!(detail.files.iter().any(|(f, _)| f == "mobi"));
    }
    #[test]
    fn page_offset_uses_actual_count_and_conversion_errors_map() {
        assert_eq!(page_start(60, 37), 97);
        assert_eq!(
            convert_error(r#"{"err":"user.need_login"}"#),
            Some("需要登录:请在书库设置里填写账号")
        );
        assert_eq!(
            convert_error(r#"{"err":"user.no_permission"}"#),
            Some("当前账号没有转换权限")
        );
        assert_eq!(
            convert_error(r#"{"err":"params.book.invalid"}"#),
            Some("服务器认为这本书无法转换")
        );
    }
}
