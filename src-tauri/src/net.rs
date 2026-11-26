use qingdu_core::{talebook, ServerConfig};
use reqwest::{Client, StatusCode};
use std::{
    collections::{HashMap, HashSet},
    sync::Mutex,
    time::Duration,
};

#[derive(Default)]
pub struct Sessions {
    clients: Mutex<HashMap<String, Client>>,
    authenticated: Mutex<HashSet<(String, String)>>,
}
impl Sessions {
    pub fn client(&self, server: &ServerConfig) -> Result<Client, String> {
        let mut clients = self
            .clients
            .lock()
            .map_err(|_| "内部状态异常，请重启轻读".to_string())?;
        if let Some(client) = clients.get(&server.id) {
            return Ok(client.clone());
        }
        let client = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .cookie_store(true)
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(15))
            .user_agent(concat!("QingDu/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|_| "无法初始化网络连接".to_string())?;
        clients.insert(server.id.clone(), client.clone());
        Ok(client)
    }
    pub fn reset(&self, id: &str) {
        if let Ok(mut c) = self.clients.lock() {
            c.remove(id);
        }
        if let Ok(mut a) = self.authenticated.lock() {
            a.retain(|(server, _)| server != id);
        }
    }
    fn is_authenticated(&self, server: &ServerConfig) -> bool {
        server.username.as_ref().is_some_and(|u| {
            self.authenticated
                .lock()
                .map(|a| a.contains(&(server.id.clone(), u.clone())))
                .unwrap_or(false)
        })
    }
    fn mark_authenticated(&self, server: &ServerConfig) {
        if let Some(u) = server.username.as_ref() {
            if let Ok(mut a) = self.authenticated.lock() {
                a.insert((server.id.clone(), u.clone()));
            }
        }
    }
}

pub use qingdu_core::talebook::TestResult;

fn komga_client() -> Result<Client, String> {
    Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(15))
        .user_agent(concat!("QingDu/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|_| "无法初始化网络连接".into())
}
fn komga_request(
    client: &Client,
    server: &ServerConfig,
    secret: Option<&str>,
    url: String,
) -> reqwest::RequestBuilder {
    let req = client.get(url);
    match (server.auth_mode.as_str(), secret) {
        ("apikey", Some(key)) => req.header("X-API-Key", key),
        (_, Some(password)) => {
            req.basic_auth(server.username.as_deref().unwrap_or(""), Some(password))
        }
        _ => req,
    }
}
pub async fn komga_json(
    server: &ServerConfig,
    secret: Option<&str>,
    path: &str,
) -> Result<qingdu_core::serde_json::Value, String> {
    let client = komga_client()?;
    let r = komga_request(
        &client,
        server,
        secret,
        format!("{}{}", server.base_url, path),
    )
    .send()
    .await
    .map_err(|e| network_error(&e))?;
    let status = r.status();
    if !status.is_success() {
        return Err(qingdu_core::komga::error_for_status(status.as_u16()));
    }
    r.json()
        .await
        .map_err(|_| "Komga 返回的数据无法识别".into())
}

async fn komga_json_allow_not_found(
    server: &ServerConfig,
    secret: Option<&str>,
    path: &str,
) -> Result<Option<qingdu_core::serde_json::Value>, String> {
    let client = komga_client()?;
    let response = komga_request(
        &client,
        server,
        secret,
        format!("{}{}", server.base_url, path),
    )
    .send()
    .await
    .map_err(|e| network_error(&e))?;
    if response.status() == StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !response.status().is_success() {
        return Err(qingdu_core::komga::error_for_status(
            response.status().as_u16(),
        ));
    }
    response
        .json()
        .await
        .map(Some)
        .map_err(|_| "Komga 返回的数据无法识别".into())
}

fn detail_to_book(detail: qingdu_core::komga::BookDetail) -> qingdu_core::komga::BookInfo {
    qingdu_core::komga::BookInfo {
        id: detail.id,
        name: detail.name,
        number: detail.number,
        number_sort: detail.number_sort,
        pages_count: detail.pages_count,
        status: detail.status,
        profile: detail.profile,
    }
}

pub async fn komga_neighbor(
    server: &ServerConfig,
    secret: Option<&str>,
    book_id: &str,
    direction: &str,
) -> Result<Option<qingdu_core::komga::BookInfo>, String> {
    if !book_id.bytes().all(|b| b.is_ascii_alphanumeric())
        || !matches!(direction, "next" | "previous")
    {
        return Err("Komga 漫画编号或方向无效".into());
    }
    let endpoint_direction = if direction == "next" { "next" } else { "previous" };
    let mut cursor = book_id.to_owned();
    let mut skipped = 0;
    loop {
        let endpoint = format!("/api/v1/books/{cursor}/{endpoint_direction}");
        match komga_json_allow_not_found(server, secret, &endpoint).await {
            Ok(None) => return Ok(None),
            Ok(Some(value)) => {
                let detail = match qingdu_core::komga::parse_book(&value) {
                    Ok(detail) if !detail.id.is_empty() => detail,
                    _ => break,
                };
                if detail.status == "READY" && detail.profile == "DIVINA" {
                    return Ok(Some(detail_to_book(detail)));
                }
                if skipped == 5 {
                    return Ok(None);
                }
                skipped += 1;
                cursor = detail.id;
            }
            Err(_) => break,
        }
    }
    komga_neighbor_by_series(server, secret, book_id, direction).await
}

async fn komga_neighbor_by_series(
    server: &ServerConfig,
    secret: Option<&str>,
    book_id: &str,
    direction: &str,
) -> Result<Option<qingdu_core::komga::BookInfo>, String> {
    let detail = qingdu_core::komga::parse_book(
        &komga_json(server, secret, &format!("/api/v1/books/{book_id}")).await?,
    )?;
    if detail.series_id.is_empty() {
        return Ok(None);
    }
    let mut all = Vec::new();
    let mut page = 0;
    loop {
        let response = komga_json(
            server,
            secret,
            &format!(
                "/api/v1/series/{}/books?page={page}&size=500&sort=metadata.numberSort,asc",
                detail.series_id
            ),
        )
        .await?;
        let parsed = qingdu_core::komga::parse_books(&response)?;
        let page_count = parsed.total_pages.max(1);
        all.extend(parsed.items);
        page += 1;
        if page >= page_count {
            break;
        }
    }
    Ok(qingdu_core::komga::neighbor_by_number_sort(
        &all, book_id, direction,
    ))
}
pub async fn komga_image(
    server: &ServerConfig,
    secret: Option<&str>,
    book_id: &str,
    index: usize,
) -> Result<Vec<u8>, String> {
    if !book_id.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err("Komga 书籍编号无效".into());
    }
    let client = komga_client()?;
    let mut req = komga_request(
        &client,
        server,
        secret,
        format!(
            "{}/api/v1/books/{book_id}/pages/{}",
            server.base_url,
            index + 1
        ),
    )
    .header(reqwest::header::ACCEPT, "*/*");
    req = req.timeout(Duration::from_secs(15));
    let r = req.send().await.map_err(|e| network_error(&e))?;
    if !r.status().is_success() {
        return Err(qingdu_core::komga::error_for_status(r.status().as_u16()));
    }
    let b = read_capped(r, 50 * 1024 * 1024, "漫画图片超过 50 MB").await?;
    if !qingdu_core::comic::is_image_bytes(&b) {
        return Err("Komga 返回内容不是支持的图片".into());
    }
    Ok(b)
}
pub async fn komga_cover(
    server: &ServerConfig,
    secret: Option<&str>,
    kind: &str,
    id: &str,
) -> Result<Vec<u8>, String> {
    if !id.bytes().all(|b| b.is_ascii_alphanumeric()) || !matches!(kind, "series" | "book") {
        return Err("Komga 封面编号无效".into());
    }
    let client = komga_client()?;
    let endpoint = if kind == "series" {
        format!("/api/v1/series/{id}/thumbnail")
    } else {
        format!("/api/v1/books/{id}/thumbnail")
    };
    let r = komga_request(
        &client,
        server,
        secret,
        format!("{}{endpoint}", server.base_url),
    )
    .send()
    .await
    .map_err(|e| network_error(&e))?;
    if !r.status().is_success() {
        return Err(qingdu_core::komga::error_for_status(r.status().as_u16()));
    }
    let b = read_capped(r, 50 * 1024 * 1024, "Komga 封面超过 50 MB").await?;
    if !qingdu_core::comic::is_image_bytes(&b) {
        return Err("Komga 封面无法读取".into());
    }
    Ok(b)
}
async fn read_capped(
    mut response: reqwest::Response,
    limit: usize,
    message: &str,
) -> Result<Vec<u8>, String> {
    if response.content_length().is_some_and(|n| n > limit as u64) {
        return Err(message.into());
    }
    let mut data = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|e| network_error(&e))? {
        if data.len().saturating_add(chunk.len()) > limit {
            return Err(message.into());
        }
        data.extend_from_slice(&chunk)
    }
    Ok(data)
}
pub async fn test_komga(server: &ServerConfig, secret: Option<&str>) -> TestResult {
    let failed = |message: String| TestResult {
        ok: false,
        title: None,
        version: None,
        books: None,
        mode: if server.auth_mode == "apikey" {
            "apiKey"
        } else {
            "login"
        }
        .into(),
        user: None,
        is_admin: None,
        message,
    };
    let user = match komga_json(server, secret, "/api/v2/users/me").await {
        Ok(v) => v,
        Err(e) => return failed(e),
    };
    let has_stream = qingdu_core::komga::has_page_streaming(&user);
    let username = user
        .get("username")
        .and_then(|v| v.as_str())
        .or_else(|| user.get("email").and_then(|v| v.as_str()))
        .unwrap_or("用户")
        .to_string();
    let admin = qingdu_core::komga::is_admin(&user);
    let version = komga_json(server, secret, "/actuator/info")
        .await
        .ok()
        .and_then(|v| {
            v.pointer("/build/version")
                .or_else(|| v.pointer("/app/version"))
                .and_then(|v| v.as_str())
                .map(str::to_owned)
        })
        .unwrap_or_else(|| "未知".into());
    let libraries = match komga_json(server, secret, "/api/v1/libraries").await {
        Ok(v) => match qingdu_core::komga::parse_libraries(&v) {
            Ok(l) => l,
            Err(e) => return failed(e),
        },
        Err(e) => return failed(e),
    };
    let message = format!(
        "连接成功 · Komga {version} · {} 个书库 · 已登录为 {username}({})",
        libraries.len(),
        if has_stream {
            "可读图"
        } else {
            "缺少 PAGE_STREAMING"
        }
    );
    TestResult {
        ok: has_stream,
        title: Some("Komga".into()),
        version: Some(version),
        books: Some(libraries.len() as u64),
        mode: if server.auth_mode == "apikey" {
            "apiKey"
        } else {
            "login"
        }
        .into(),
        user: Some(username),
        is_admin: Some(admin),
        message,
    }
}

fn network_error(error: &reqwest::Error) -> String {
    if error.is_timeout() {
        "连接超时".into()
    } else if error.is_connect() {
        "连不上服务器:请检查地址和端口,确认电脑和书库在同一网络".into()
    } else {
        format!("网络错误:{}", error)
    }
}
async fn info(client: &Client, base: &str) -> Result<talebook::TalebookInfo, String> {
    let response = client
        .get(format!("{base}/api/user/info"))
        .send()
        .await
        .map_err(|e| network_error(&e))?;
    if response.status() == StatusCode::NOT_FOUND {
        return Err("这个地址能访问,但不像是 TaleBook".into());
    }
    let status = response.status();
    let body = response
        .text()
        .await
        .map_err(|_| "这个地址能访问,但不像是 TaleBook".to_string())?;
    let info = talebook::parse_user_info_json(&body)?;
    if !status.is_success() {
        return Err("这个地址能访问,但不像是 TaleBook".into());
    }
    Ok(info)
}

pub async fn login(
    sessions: &Sessions,
    server: &ServerConfig,
    username: &str,
    password: &str,
) -> Result<(), String> {
    let client = sessions.client(server)?;
    let response = client
        .post(format!("{}/api/user/sign_in", server.base_url))
        .form(&[("username", username), ("password", password)])
        .send()
        .await
        .map_err(|e| network_error(&e))?;
    let body = response
        .text()
        .await
        .map_err(|_| "这个地址能访问,但不像是 TaleBook".to_string())?;
    talebook::parse_login_json(&body).map_err(|message| {
        if password.is_empty() {
            message
        } else {
            message.replace(password, "[已隐藏]")
        }
    })?;
    sessions.mark_authenticated(server);
    Ok(())
}

pub async fn ensure_login(
    sessions: &Sessions,
    server: &ServerConfig,
    password: Option<&str>,
) -> Result<Client, String> {
    let client = sessions.client(server)?;
    if let Some(username) = server.username.as_deref() {
        if !sessions.is_authenticated(server) {
            let password = password.ok_or("请重新输入密码")?;
            login(sessions, server, username, password).await?;
        }
    }
    Ok(client)
}

pub async fn json_get(
    client: &Client,
    url: String,
) -> Result<qingdu_core::serde_json::Value, String> {
    let response = client
        .get(url)
        .send()
        .await
        .map_err(|e| network_error(&e))?;
    let status = response.status();
    if status.is_redirection() {
        return Err("需要登录:请在书库设置里填写账号".into());
    }
    if !status.is_success() {
        return Err(talebook::format_error(status.as_u16())
            .unwrap_or("书库请求失败")
            .into());
    }
    response
        .json()
        .await
        .map_err(|_| "服务器返回的数据无法识别".into())
}

pub async fn detail(client: &Client, base: &str, id: &str) -> Result<talebook::BookDetail, String> {
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
        return Err("书籍编号无效".into());
    }
    let v = json_get(client, format!("{base}/api/book/{id}")).await?;
    talebook::parse_detail(&v)
}

pub async fn list(
    client: &Client,
    base: &str,
    query: Option<&str>,
    start: u32,
) -> Result<(u64, Vec<talebook::RemoteBook>), String> {
    let endpoint = if query.is_some() { "search" } else { "recent" };
    let mut url =
        reqwest::Url::parse(&format!("{base}/api/{endpoint}")).map_err(|_| "TaleBook 地址无效")?;
    {
        let mut q = url.query_pairs_mut();
        q.append_pair("start", &start.to_string())
            .append_pair("size", "60");
        if let Some(s) = query {
            q.append_pair("name", s);
        }
    }
    let v = json_get(client, url.to_string()).await?;
    talebook::parse_books(&v)
}

pub async fn download(
    client: &Client,
    base: &str,
    id: &str,
    format: &str,
) -> Result<(Vec<u8>, String), String> {
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) || !matches!(format, "txt" | "epub")
    {
        return Err("下载格式无效".into());
    }
    let r = client
        .get(format!("{base}/api/book/{id}.{format}"))
        .send()
        .await
        .map_err(|e| network_error(&e))?;
    let status = r.status();
    if !status.is_success() {
        return Err(talebook::format_error(status.as_u16())
            .unwrap_or("下载失败")
            .into());
    }
    if r.content_length()
        .is_some_and(|n| n > qingdu_core::library::MAX_FILE_BYTES)
    {
        return Err("文件超过 200 MB，暂不支持".into());
    }
    let mime = r
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let bytes = r.bytes().await.map_err(|e| network_error(&e))?;
    if bytes.len() as u64 > qingdu_core::library::MAX_FILE_BYTES {
        return Err("文件超过 200 MB，暂不支持".into());
    }
    if format == "epub" && (bytes.len() < 4 || bytes[..4] != [0x50, 0x4b, 0x03, 0x04]) {
        return Err("EPUB 文件无效或已损坏".into());
    }
    if format == "txt"
        && (mime.to_ascii_lowercase().contains("json") || bytes.starts_with(b"{\"err\""))
    {
        return Err("下载失败:服务器返回了错误信息".into());
    }
    Ok((bytes.to_vec(), mime))
}

pub async fn convert(client: &Client, base: &str, id: &str) -> Result<(), String> {
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
        return Err("书籍编号无效".into());
    }
    let r = client
        .post(format!("{base}/api/book/{id}/read"))
        .query(&[("format", "epub")])
        .send()
        .await
        .map_err(|e| network_error(&e))?;
    let status = r.status();
    let body = r.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(talebook::format_error(status.as_u16())
            .unwrap_or("转换请求失败")
            .into());
    }
    if let Some(msg) = talebook::convert_error(&body) {
        return Err(msg.into());
    }
    let v: qingdu_core::serde_json::Value =
        qingdu_core::serde_json::from_str(&body).map_err(|_| "服务器转换响应无法识别")?;
    if v["err"].as_str().is_some_and(|e| e != "ok") {
        return Err(talebook::convert_error(&body)
            .unwrap_or("服务器转换失败")
            .into());
    }
    Ok(())
}

pub async fn test(
    sessions: &Sessions,
    server: &ServerConfig,
    password: Option<&str>,
) -> TestResult {
    let mode = if server.username.is_some() {
        "login"
    } else {
        "guest"
    }
    .to_string();
    let result = async {
        let client = sessions.client(server)?;
        let guest = info(&client, &server.base_url).await?;
        if let Some(username) = server.username.as_deref() {
            let Some(password) = password else {
                return Err("请重新输入密码".to_string());
            };
            login(sessions, server, username, password).await?;
            let value = info(&client, &server.base_url).await?;
            Ok((value, "login"))
        } else {
            Ok((guest, "guest"))
        }
    }
    .await;
    match result {
        Ok((json, mode)) => {
            let title = json.title.unwrap_or_else(|| "TaleBook".into());
            let version = json.version.unwrap_or_default();
            let books = json.books;
            let message = format!(
                "连接成功 · {} {} · {} 本书{}",
                title,
                version,
                books
                    .map(|n| n.to_string())
                    .unwrap_or_else(|| "书数未知".into()),
                if mode == "login" {
                    format!(" · 已登录为 {}", json.user.as_deref().unwrap_or("用户"))
                } else {
                    " · 游客".into()
                }
            );
            TestResult {
                ok: true,
                title: Some(title),
                version: Some(version),
                books,
                mode: mode.into(),
                user: json.user,
                is_admin: json.is_admin,
                message,
            }
        }
        Err(message) => TestResult {
            ok: false,
            title: None,
            version: None,
            books: None,
            mode,
            user: None,
            is_admin: None,
            message,
        },
    }
}
