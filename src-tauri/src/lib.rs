//! Tauri 外壳：只做「命令 ↔ 核心库」的薄封装。业务逻辑与测试都在 `qingdu-core`。
//!
//! 数据位置：系统应用数据目录下的 `library/`
//! - macOS   ~/Library/Application Support/app.qingdu.reader/library/
//! - Windows %APPDATA%\app.qingdu.reader\library\

use std::{
    collections::HashMap,
    fs,
    path::PathBuf,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex, MutexGuard, RwLock,
    },
};

use qingdu_core::{
    now_ms, BookEntry, FontEntry, FontStore, Library, OpenedBook, RemoteRef, Settings,
};
use tauri::{ipc::Response, Manager, State};

mod net;
mod secrets;
use qingdu_core::servers::{normalize_url, server_id};
use qingdu_core::{SaveServerInput, ServerConfig, ServerStore, ServerView};

struct AppState {
    library: Mutex<Library>,
    fonts: FontStore,
    servers: Mutex<ServerStore>,
    sessions: net::Sessions,
    comic_sessions: RwLock<HashMap<String, Arc<qingdu_core::comic::ComicPageSource>>>,
    comic_cache: Mutex<ComicImageCache>,
    cover_cache: Mutex<CoverImageCache>,
    comic_cache_root: PathBuf,
}
static NEXT_COMIC_SESSION: AtomicU64 = AtomicU64::new(1);
const COMIC_CACHE_LIMIT: usize = 256 * 1024 * 1024;
const COVER_CACHE_LIMIT: usize = 64 * 1024 * 1024;
#[derive(Default)]
struct ComicImageCache {
    items: HashMap<(String, usize), (Vec<u8>, u64)>,
    bytes: usize,
    tick: u64,
}
#[derive(Default)]
struct CoverImageCache {
    items: HashMap<String, (Vec<u8>, u64)>,
    bytes: usize,
    tick: u64,
}
impl CoverImageCache {
    fn get(&mut self, key: &str) -> Option<Vec<u8>> {
        self.tick += 1;
        self.items.get_mut(key).map(|(b, t)| {
            *t = self.tick;
            b.clone()
        })
    }
    fn insert(&mut self, key: String, data: Vec<u8>) {
        if data.len() > COVER_CACHE_LIMIT {
            return;
        }
        if let Some((old, _)) = self.items.remove(&key) {
            self.bytes = self.bytes.saturating_sub(old.len())
        }
        while self.bytes + data.len() > COVER_CACHE_LIMIT {
            let Some(k) = self
                .items
                .iter()
                .min_by_key(|(_, (_, t))| *t)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            if let Some((b, _)) = self.items.remove(&k) {
                self.bytes = self.bytes.saturating_sub(b.len())
            }
        }
        self.tick += 1;
        self.bytes += data.len();
        self.items.insert(key, (data, self.tick));
    }
}
#[derive(Debug, PartialEq, Eq)]
enum ComicUri {
    Page(String, usize),
    Cover(String, String, String),
}
impl ComicImageCache {
    fn get(&mut self, session: &str, index: usize) -> Option<Vec<u8>> {
        self.tick += 1;
        self.items
            .get_mut(&(session.to_string(), index))
            .map(|(b, t)| {
                *t = self.tick;
                b.clone()
            })
    }
    fn insert(&mut self, session: &str, index: usize, data: Vec<u8>) {
        if data.len() > COMIC_CACHE_LIMIT {
            return;
        }
        let key = (session.to_string(), index);
        if let Some((old, _)) = self.items.remove(&key) {
            self.bytes = self.bytes.saturating_sub(old.len());
        }
        while self.bytes + data.len() > COMIC_CACHE_LIMIT {
            let Some(key) = self
                .items
                .iter()
                .min_by_key(|(_, (_, t))| *t)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            if let Some((old, _)) = self.items.remove(&key) {
                self.bytes = self.bytes.saturating_sub(old.len());
            }
        }
        self.tick += 1;
        self.bytes += data.len();
        self.items.insert(key, (data, self.tick));
    }
    fn remove_session(&mut self, session: &str) {
        let mut removed = 0usize;
        self.items.retain(|(s, _), (b, _)| {
            if s == session {
                removed += b.len();
                false
            } else {
                true
            }
        });
        self.bytes = self.bytes.saturating_sub(removed);
    }
}

#[derive(qingdu_core::serde::Serialize)]
#[serde(rename_all = "camelCase", crate = "qingdu_core::serde")]
struct ComicOpen {
    session: String,
    book: qingdu_core::comic::ComicBook,
    history: BookEntry,
    existing_history: bool,
}

#[tauri::command]
fn open_comic(state: State<'_, AppState>, path: String) -> Result<ComicOpen, String> {
    let session = format!(
        "session-{}-{}",
        now_ms(),
        NEXT_COMIC_SESSION.fetch_add(1, Ordering::Relaxed)
    );
    let (book, pages) = qingdu_core::comic::open_comic_archive_with_cache(
        std::path::Path::new(&path),
        &state.comic_cache_root,
        &session,
    )?;
    let existing_history = lib(&state)?.get(&book.id).is_some();
    let history = match lib(&state)?.register_comic(
        book.id.clone(),
        book.name.clone(),
        path,
        book.pages.len() as u32,
        now_ms(),
    ) {
        Ok(v) => v,
        Err(e) => {
            let _ = fs::remove_dir_all(state.comic_cache_root.join(&book.id).join(&session));
            return Err(e.to_string());
        }
    };
    state
        .comic_sessions
        .write()
        .map_err(|_| "内部状态异常".to_string())?
        .insert(session.clone(), Arc::new(pages));
    Ok(ComicOpen {
        session,
        book,
        history,
        existing_history,
    })
}

#[tauri::command]
fn comic_neighbor(path: String, direction: String) -> Option<qingdu_core::comic::ComicNeighbor> {
    qingdu_core::comic::comic_neighbor(std::path::Path::new(&path), &direction)
}
#[tauri::command]
fn close_comic(state: State<'_, AppState>, session: String) -> Result<(), String> {
    let source = state
        .comic_sessions
        .write()
        .map_err(|_| "内部状态异常".to_string())?
        .remove(&session);
    state
        .comic_cache
        .lock()
        .map_err(|_| "内部状态异常".to_string())?
        .remove_session(&session);
    if let Some(qingdu_core::comic::ComicPageSource::Disk(paths)) = source.as_deref() {
        if let Some(session_dir) = paths.first().and_then(|p| p.parent()) {
            let book_dir = session_dir.parent();
            let _ = fs::remove_dir_all(session_dir);
            if let Some(book_dir) = book_dir {
                if fs::read_dir(book_dir).is_ok_and(|mut d| d.next().is_none()) {
                    let _ = fs::remove_dir(book_dir);
                }
            }
        }
    }
    Ok(())
}
#[tauri::command]
fn save_comic_progress(
    state: State<'_, AppState>,
    id: String,
    page: u32,
    direction: String,
    cover_single: bool,
) -> Result<(), String> {
    lib(&state)?
        .save_comic_progress(&id, page, &direction, cover_single, now_ms())
        .map_err(|e| e.to_string())
}

fn parse_comic_path(path: &str) -> Option<(String, usize)> {
    fn hex(byte: u8) -> Option<u8> {
        match byte {
            b'0'..=b'9' => Some(byte - b'0'),
            b'a'..=b'f' => Some(byte - b'a' + 10),
            b'A'..=b'F' => Some(byte - b'A' + 10),
            _ => None,
        }
    }

    let path = path.trim_matches('/');
    let bytes = path.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hi = hex(*bytes.get(i + 1)?)?;
            let lo = hex(*bytes.get(i + 2)?)?;
            decoded.push((hi << 4) | lo);
            i += 3;
        } else {
            decoded.push(bytes[i]);
            i += 1;
        }
    }
    let decoded = String::from_utf8(decoded).ok()?;
    let mut parts = decoded.split('/');
    let sid = parts.next()?;
    let page = parts.next()?;
    if parts.next().is_some()
        || sid.is_empty()
        || !sid
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        || page.is_empty()
        || !page.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    Some((sid.to_string(), page.parse().ok()?))
}

fn decode_uri_path(path: &str) -> Option<String> {
    fn hex(b: u8) -> Option<u8> {
        match b {
            b'0'..=b'9' => Some(b - b'0'),
            b'a'..=b'f' => Some(b - b'a' + 10),
            b'A'..=b'F' => Some(b - b'A' + 10),
            _ => None,
        }
    }
    let p = path.trim_matches('/').as_bytes();
    let mut out = Vec::with_capacity(p.len());
    let mut i = 0;
    while i < p.len() {
        if p[i] == b'%' {
            let a = hex(*p.get(i + 1)?)?;
            let b = hex(*p.get(i + 2)?)?;
            out.push((a << 4) | b);
            i += 3
        } else {
            out.push(p[i]);
            i += 1
        }
    }
    String::from_utf8(out).ok()
}
fn parse_comic_uri(path: &str) -> Option<ComicUri> {
    let decoded = decode_uri_path(path)?;
    let parts: Vec<_> = decoded.split('/').collect();
    if parts.len() == 2 {
        let (sid, index) = parse_comic_path(path)?;
        return Some(ComicUri::Page(sid, index));
    }
    if parts.len() == 4
        && parts[0] == "t"
        && parts[1].bytes().all(|b| b.is_ascii_alphanumeric())
        && matches!(parts[2], "series" | "book")
        && !parts[3].is_empty()
        && parts[3].bytes().all(|b| b.is_ascii_alphanumeric())
    {
        return Some(ComicUri::Cover(
            parts[1].into(),
            parts[2].into(),
            parts[3].into(),
        ));
    }
    None
}

fn image_mime(b: &[u8]) -> &'static str {
    if b.starts_with(b"\x89PNG") {
        "image/png"
    } else if b.starts_with(&[0xff, 0xd8]) {
        "image/jpeg"
    } else if b.starts_with(b"GIF") {
        "image/gif"
    } else if b.starts_with(b"RIFF") {
        "image/webp"
    } else if b.starts_with(b"BM") {
        "image/bmp"
    } else {
        "application/octet-stream"
    }
}
fn protocol_response(status: u16, mime: &str, body: Vec<u8>) -> tauri::http::Response<Vec<u8>> {
    tauri::http::Response::builder()
        .status(status)
        .header("Content-Type", mime)
        .body(body)
        .unwrap_or_else(|_| tauri::http::Response::new(Vec::new()))
}
async fn komga_credentials(
    app: &tauri::AppHandle,
    id: &str,
) -> Result<(ServerConfig, Option<String>), String> {
    let state = app.state::<AppState>();
    let server = state
        .servers
        .lock()
        .map_err(|_| "内部状态异常".to_string())?
        .list()
        .into_iter()
        .find(|s| s.id == id && s.kind == qingdu_core::ServerKind::Komga)
        .ok_or("没有找到这条 Komga 设置")?;
    let secret = secrets::get_komga_credential(
        &server.id,
        server.username.as_deref(),
        server.auth_mode == "apikey",
    )?;
    Ok((server, secret))
}
async fn comic_image(
    app: &tauri::AppHandle,
    request: tauri::http::Request<Vec<u8>>,
) -> tauri::http::Response<Vec<u8>> {
    let Some(uri) = parse_comic_uri(request.uri().path()) else {
        return protocol_response(404, "text/plain", Vec::new());
    };
    let state = app.state::<AppState>();
    if let ComicUri::Cover(server_id, kind, id) = uri {
        let key = format!("{server_id}/{kind}/{id}");
        if let Some(b) = state.cover_cache.lock().ok().and_then(|mut c| c.get(&key)) {
            return protocol_response(200, image_mime(&b), b);
        }
        let result = async {
            let (server, secret) = komga_credentials(app, &server_id).await?;
            net::komga_cover(&server, secret.as_deref(), &kind, &id).await
        }
        .await;
        return match result {
            Ok(b) => {
                if let Ok(mut c) = state.cover_cache.lock() {
                    c.insert(key, b.clone())
                }
                protocol_response(200, image_mime(&b), b)
            }
            Err(_) => protocol_response(404, "text/plain", Vec::new()),
        };
    }
    let ComicUri::Page(sid, idx) = uri else {
        return protocol_response(404, "text/plain", Vec::new());
    };
    let source = state
        .comic_sessions
        .read()
        .ok()
        .and_then(|s| s.get(&sid).cloned());
    let result = if let Some(source) = source {
        let cached = state
            .comic_cache
            .lock()
            .ok()
            .and_then(|mut c| c.get(&sid, idx));
        let bytes = if let Some(b) = cached {
            Ok(b)
        } else {
            match source.as_ref() {
                qingdu_core::comic::ComicPageSource::Komga {
                    server_id,
                    book_id,
                    page_count,
                } if idx < *page_count => match komga_credentials(app, server_id).await {
                    Ok((server, secret)) => {
                        net::komga_image(&server, secret.as_deref(), book_id, idx).await
                    }
                    Err(e) => Err(e),
                },
                _ => source.read_page(idx),
            }
        };
        match bytes {
            Ok(b) if !b.is_empty() => {
                if state.comic_cache.lock().is_ok_and(|mut c| {
                    c.insert(&sid, idx, b.clone());
                    true
                }) {}
                protocol_response(200, image_mime(&b), b)
            }
            _ => protocol_response(500, "text/plain", Vec::new()),
        }
    } else {
        protocol_response(404, "text/plain", Vec::new())
    };
    result
}

fn lib<'a>(state: &'a State<'_, AppState>) -> Result<MutexGuard<'a, Library>, String> {
    state
        .library
        .lock()
        .map_err(|_| "内部状态异常，请重启轻读".to_string())
}

#[cfg(test)]
mod comic_path_tests {
    use super::{parse_comic_path, parse_comic_uri, ComicUri};

    #[test]
    fn parses_encoded_and_plain_comic_paths() {
        for path in ["/abc123%2F7", "/abc123%2f7", "/abc123/7"] {
            assert_eq!(parse_comic_path(path), Some(("abc123".into(), 7)));
        }
    }

    #[test]
    fn rejects_malformed_or_unsafe_comic_paths() {
        for path in ["/abc123%2F", "/abc123%2Fx", "/ab%2Fc%2F1", "/../x%2F1", ""] {
            assert_eq!(parse_comic_path(path), None, "path: {path}");
        }
    }
    #[test]
    fn parses_cover_paths_and_rejects_invalid_segments() {
        assert_eq!(
            parse_comic_uri("/t%2Fabc123%2Fseries%2Fs99"),
            Some(ComicUri::Cover(
                "abc123".into(),
                "series".into(),
                "s99".into()
            ))
        );
        assert_eq!(
            parse_comic_uri("/t/abc123/book/b12"),
            Some(ComicUri::Cover(
                "abc123".into(),
                "book".into(),
                "b12".into()
            ))
        );
        for p in [
            "/t/abc123/page/b12",
            "/t/abc%2F123/book/b12",
            "/t/abc123/book/b-12",
            "/t/abc123/book/b12/extra",
        ] {
            assert_eq!(parse_comic_uri(p), None, "{p}");
        }
    }
}

#[tauri::command]
fn get_settings(state: State<'_, AppState>) -> Result<Settings, String> {
    Ok(lib(&state)?.settings())
}

#[tauri::command]
fn save_settings(state: State<'_, AppState>, settings: Settings) -> Result<Settings, String> {
    lib(&state)?
        .save_settings(settings)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn list_books(state: State<'_, AppState>) -> Result<Vec<BookEntry>, String> {
    Ok(lib(&state)?.list())
}

#[tauri::command]
fn detect_file_kind(path: String) -> String {
    let Ok(mut f) = std::fs::File::open(path) else {
        return "text".into();
    };
    let mut b = [0u8; 8];
    let n = std::io::Read::read(&mut f, &mut b).unwrap_or(0);
    if qingdu_core::comic::detect_magic(&b[..n]).is_ok() {
        "comic".into()
    } else {
        "text".into()
    }
}

/// 打开用户选择/拖入的本地 TXT。文件较大时放在异步命令里，避免卡住界面线程。
#[tauri::command]
async fn open_book_path(state: State<'_, AppState>, path: String) -> Result<OpenedBook, String> {
    lib(&state)?
        .read_and_import(&path, now_ms())
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn open_book_cached(state: State<'_, AppState>, id: String) -> Result<OpenedBook, String> {
    lib(&state)?
        .open_cached(&id, now_ms())
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn save_progress(
    state: State<'_, AppState>,
    id: String,
    progress: f64,
    anchor: u64,
) -> Result<(), String> {
    lib(&state)?
        .save_progress(&id, progress, anchor, now_ms())
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn remove_book(state: State<'_, AppState>, id: String) -> Result<(), String> {
    lib(&state)?.remove(&id).map_err(|e| e.to_string())
}

#[tauri::command]
fn clear_history(state: State<'_, AppState>) -> Result<(), String> {
    lib(&state)?.clear().map_err(|e| e.to_string())
}

/// 只清理正文缓存，历史与进度保留；返回释放的字节数。
#[tauri::command]
fn clear_text_cache(state: State<'_, AppState>) -> Result<u64, String> {
    Ok(lib(&state)?.clear_text_cache())
}

#[tauri::command]
fn cache_bytes(state: State<'_, AppState>) -> Result<u64, String> {
    Ok(lib(&state)?.cache_bytes())
}

#[tauri::command]
fn list_fonts(state: State<'_, AppState>) -> Result<Vec<FontEntry>, String> {
    state.fonts.list_fonts()
}

#[tauri::command]
fn import_font(state: State<'_, AppState>, path: String) -> Result<FontEntry, String> {
    state.fonts.import_font(path)
}

#[tauri::command]
fn load_font(state: State<'_, AppState>, id: String) -> Result<Response, String> {
    state.fonts.load_font(&id).map(Response::new)
}

#[tauri::command]
fn remove_font(state: State<'_, AppState>, id: String) -> Result<(), String> {
    state.fonts.remove_font(&id)?;
    let library = lib(&state)?;
    let mut settings = library.settings();
    if settings.font_family == format!("user:{id}") {
        settings.font_family = "song".into();
        library.save_settings(settings).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn has_password(server: &ServerConfig) -> bool {
    if server.kind == qingdu_core::ServerKind::Komga {
        return secrets::get_komga_credential(
            &server.id,
            server.username.as_deref(),
            server.auth_mode == "apikey",
        )
        .ok()
        .flatten()
        .is_some();
    }
    server
        .username
        .as_deref()
        .and_then(|u| secrets::get_password(&server.id, u).ok().flatten())
        .is_some()
}
#[tauri::command]
fn list_servers(state: State<'_, AppState>) -> Result<Vec<ServerView>, String> {
    let store = state
        .servers
        .lock()
        .map_err(|_| "内部状态异常，请重启轻读".to_string())?;
    Ok(store
        .list()
        .into_iter()
        .map(|config| {
            let has_password = has_password(&config);
            ServerView {
                config,
                has_password,
            }
        })
        .collect())
}
#[tauri::command]
fn save_server(state: State<'_, AppState>, input: SaveServerInput) -> Result<ServerView, String> {
    let base_url = normalize_url(&input.base_url).map_err(|e| e.to_string())?;
    let username = input
        .username
        .map(|u| u.trim().to_string())
        .filter(|u| !u.is_empty());
    let config = ServerConfig {
        id: server_id(input.kind, &base_url),
        kind: input.kind,
        name: if input.name.trim().is_empty() {
            if input.kind == qingdu_core::ServerKind::Komga {
                "Komga".into()
            } else {
                "TaleBook".into()
            }
        } else {
            input.name.trim().to_string()
        },
        base_url,
        username,
        auth_mode: input
            .auth_mode
            .as_deref()
            .filter(|x| *x == "apikey")
            .unwrap_or("basic")
            .to_string(),
    };
    let store = state
        .servers
        .lock()
        .map_err(|_| "内部状态异常，请重启轻读".to_string())?;
    let mut servers = store.list();
    let old = input
        .id
        .as_deref()
        .and_then(|id| servers.iter().find(|s| s.id == id).cloned());
    if let Some(old) = &old {
        state.sessions.reset(&old.id);
    }
    state.sessions.reset(&config.id);
    if let Some(old) = &old {
        if old.id != config.id
            || old.username != config.username
            || old.auth_mode != config.auth_mode
        {
            if let Some(user) = old.username.as_deref() {
                if old.kind == qingdu_core::ServerKind::Komga {
                    secrets::delete_komga_credential(&old.id, Some(user), false)?;
                } else {
                    secrets::delete_password(&old.id, user)?;
                }
            } else if old.kind == qingdu_core::ServerKind::Komga && old.auth_mode == "apikey" {
                secrets::delete_komga_credential(&old.id, None, true)?;
            }
        }
    }
    if config.kind == qingdu_core::ServerKind::Komga {
        if let Some(secret) = input.password.as_deref().filter(|p| !p.is_empty()) {
            secrets::set_komga_credential(
                &config.id,
                config.username.as_deref(),
                config.auth_mode == "apikey",
                secret,
            )?;
        }
    } else if let (Some(user), Some(password)) = (
        config.username.as_deref(),
        input.password.as_deref().filter(|p| !p.is_empty()),
    ) {
        secrets::set_password(&config.id, user, password)?;
    } else if config.username.is_none() {
        if let Some(old) = &old {
            if let Some(user) = old.username.as_deref() {
                if old.kind == qingdu_core::ServerKind::Komga {
                    secrets::delete_komga_credential(&old.id, Some(user), false)?;
                } else {
                    secrets::delete_password(&old.id, user)?;
                }
            }
        }
    }
    servers.retain(|s| s.id != config.id && Some(s.id.as_str()) != input.id.as_deref());
    servers.push(config.clone());
    store
        .save(&servers)
        .map_err(|_| "无法保存书库设置".to_string())?;
    let has_password = has_password(&config);
    Ok(ServerView {
        config,
        has_password,
    })
}

#[derive(qingdu_core::serde::Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[serde(crate = "qingdu_core::serde")]
enum RemoteOpenResult {
    Opened {
        opened: OpenedBook,
    },
    NeedsConversion {
        title: String,
        source_format: String,
    },
    Unsupported {
        message: String,
    },
}

async fn server_client(
    state: &State<'_, AppState>,
    id: &str,
) -> Result<(ServerConfig, reqwest::Client), String> {
    let server = {
        let store = state
            .servers
            .lock()
            .map_err(|_| "内部状态异常，请重启轻读")?;
        store
            .list()
            .into_iter()
            .find(|s| s.id == id)
            .ok_or("没有找到这条书库设置")?
    };
    let password = match server.username.as_deref() {
        Some(u) => secrets::get_password(&server.id, u)?,
        None => None,
    };
    let client = net::ensure_login(&state.sessions, &server, password.as_deref()).await?;
    Ok((server, client))
}

async fn komga_context(
    state: &State<'_, AppState>,
    id: &str,
) -> Result<(ServerConfig, Option<String>), String> {
    let server = state
        .servers
        .lock()
        .map_err(|_| "内部状态异常".to_string())?
        .list()
        .into_iter()
        .find(|s| s.id == id && s.kind == qingdu_core::ServerKind::Komga)
        .ok_or("没有找到这条 Komga 设置")?;
    let secret = secrets::get_komga_credential(
        &server.id,
        server.username.as_deref(),
        server.auth_mode == "apikey",
    )?;
    Ok((server, secret))
}
fn valid_komga_id(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric())
}
#[tauri::command]
async fn komga_libraries(
    state: State<'_, AppState>,
    server_id: String,
) -> Result<Vec<qingdu_core::komga::LibraryInfo>, String> {
    let (s, c) = komga_context(&state, &server_id).await?;
    let v = net::komga_json(&s, c.as_deref(), "/api/v1/libraries").await?;
    qingdu_core::komga::parse_libraries(&v)
}
#[tauri::command]
async fn komga_series(
    state: State<'_, AppState>,
    server_id: String,
    library_id: String,
    page: u32,
) -> Result<qingdu_core::komga::Page<qingdu_core::komga::SeriesInfo>, String> {
    if !valid_komga_id(&library_id) {
        return Err("Komga 书库编号无效".into());
    }
    let (s, c) = komga_context(&state, &server_id).await?;
    let v = net::komga_json(
        &s,
        c.as_deref(),
        &format!("/api/v1/series?library_id={library_id}&page={page}&size=40"),
    )
    .await?;
    qingdu_core::komga::parse_series(&v)
}
#[tauri::command]
async fn komga_books(
    state: State<'_, AppState>,
    server_id: String,
    series_id: String,
    page: u32,
) -> Result<qingdu_core::komga::Page<qingdu_core::komga::BookInfo>, String> {
    if !valid_komga_id(&series_id) {
        return Err("Komga 系列编号无效".into());
    }
    let (s, c) = komga_context(&state, &server_id).await?;
    let v = net::komga_json(
        &s,
        c.as_deref(),
        &format!("/api/v1/series/{series_id}/books?page={page}&size=20"),
    )
    .await?;
    let mut parsed = qingdu_core::komga::parse_books(&v)?;
    for book in &mut parsed.items {
        if book.profile == "UNKNOWN" || book.pages_count == 0 {
            let detail = qingdu_core::komga::parse_book(
                &net::komga_json(&s, c.as_deref(), &format!("/api/v1/books/{}", book.id)).await?,
            )?;
            book.status = detail.status;
            book.profile = detail.profile;
            book.pages_count = detail.pages_count;
        }
    }
    Ok(parsed)
}
#[tauri::command]
async fn komga_open(
    state: State<'_, AppState>,
    server_id: String,
    book_id: String,
) -> Result<ComicOpen, String> {
    if !valid_komga_id(&book_id) {
        return Err("Komga 书籍编号无效".into());
    }
    let (server, secret) = komga_context(&state, &server_id).await?;
    let user = net::komga_json(&server, secret.as_deref(), "/api/v2/users/me").await?;
    let can_stream = qingdu_core::komga::has_page_streaming(&user);
    if !can_stream {
        return Err(qingdu_core::komga::error_for_status(403));
    }
    let detail = qingdu_core::komga::parse_book(
        &net::komga_json(
            &server,
            secret.as_deref(),
            &format!("/api/v1/books/{book_id}"),
        )
        .await?,
    )?;
    if detail.status != "READY" {
        return Err("Komga 还在分析这本书,请稍后再试".into());
    }
    if detail.profile != "DIVINA" {
        return Err("暂不支持此类书(仅支持图片漫画)".into());
    }
    let raw = net::komga_json(
        &server,
        secret.as_deref(),
        &format!("/api/v1/books/{book_id}/pages"),
    )
    .await?;
    let pages = qingdu_core::komga::parse_pages(&raw)?;
    if pages.is_empty() {
        return Err("这本漫画没有可读取的页面".into());
    }
    let book = qingdu_core::comic::ComicBook {
        id: format!("komga:{}:{}", server.id, book_id),
        name: detail.name.clone(),
        format: "komga".into(),
        pages: pages
            .into_iter()
            .map(|p| qingdu_core::comic::PageInfo {
                index: p.index,
                name: p.name,
                width: p.width,
                height: p.height,
                broken: false,
            })
            .collect(),
    };
    let existing_history = lib(&state)?.get(&book.id).is_some();
    let history = lib(&state)?
        .register_remote_comic(
            book.id.clone(),
            book.name.clone(),
            server.id.clone(),
            book_id.clone(),
            book.pages.len() as u32,
            now_ms(),
        )
        .map_err(|e| e.to_string())?;
    let session = format!(
        "session-{}-{}",
        now_ms(),
        NEXT_COMIC_SESSION.fetch_add(1, Ordering::Relaxed)
    );
    state
        .comic_sessions
        .write()
        .map_err(|_| "内部状态异常".to_string())?
        .insert(
            session.clone(),
            Arc::new(qingdu_core::comic::ComicPageSource::Komga {
                server_id: server.id,
                book_id,
                page_count: book.pages.len(),
            }),
        );
    Ok(ComicOpen {
        session,
        book,
        history,
        existing_history,
    })
}

#[tauri::command]
async fn komga_neighbor(
    state: State<'_, AppState>,
    server_id: String,
    book_id: String,
    direction: String,
) -> Result<Option<qingdu_core::komga::BookInfo>, String> {
    if !valid_komga_id(&book_id) || !matches!(direction.as_str(), "next" | "previous") {
        return Err("Komga 漫画编号或方向无效".into());
    }
    let (server, secret) = komga_context(&state, &server_id).await?;
    net::komga_neighbor(&server, secret.as_deref(), &book_id, &direction).await
}

#[tauri::command]
async fn talebook_list(
    state: State<'_, AppState>,
    server_id: String,
    query: Option<String>,
    start: u32,
) -> Result<qingdu_core::serde_json::Value, String> {
    let (server, client) = server_client(&state, &server_id).await?;
    let (list_total, books) = net::list(
        &client,
        &server.base_url,
        query.as_deref().filter(|q| !q.is_empty()),
        start,
    )
    .await?;
    let books:Vec<_>=books.into_iter().map(|b|{let choice=qingdu_core::talebook::choose_format(&b.formats.iter().map(|f|(f.clone(),0)).collect::<Vec<_>>());let (status,message)=match choice{qingdu_core::talebook::Choice::Txt|qingdu_core::talebook::Choice::Epub=>("readable",None),qingdu_core::talebook::Choice::Convert{..}=>("convert",None),qingdu_core::talebook::Choice::Unsupported(m)=>("unsupported",Some(m))};qingdu_core::serde_json::json!({"id":b.id,"title":b.title,"author":b.author,"formats":b.formats,"status":status,"message":message})}).collect();
    let returned = books.len();
    let info = net::json_get(&client, format!("{}/api/user/info", server.base_url))
        .await
        .unwrap_or(qingdu_core::serde_json::Value::Null);
    let user = info["user_permissions"]["user"]["username"]
        .as_str()
        .filter(|s| *s != "REDACTED");
    Ok(
        qingdu_core::serde_json::json!({"total":list_total,"books":books,"nextStart":start.saturating_add(returned as u32),"serverName":info["sys"]["title"].as_str().unwrap_or(&server.name),"version":info["sys"]["version"],"user":user,"bookCount":info["sys"]["books"]}),
    )
}

#[tauri::command]
async fn talebook_open(
    state: State<'_, AppState>,
    server_id: String,
    book_id: String,
) -> Result<RemoteOpenResult, String> {
    let (server, client) = server_client(&state, &server_id).await?;
    let detail = net::detail(&client, &server.base_url, &book_id).await?;
    use qingdu_core::talebook::Choice;
    match qingdu_core::talebook::choose_format(&detail.files) {
        Choice::Unsupported(message) => Ok(RemoteOpenResult::Unsupported { message }),
        Choice::Convert { source } => Ok(RemoteOpenResult::NeedsConversion {
            title: detail.title,
            source_format: source,
        }),
        Choice::Txt | Choice::Epub => {
            let format = if matches!(
                qingdu_core::talebook::choose_format(&detail.files),
                Choice::Txt
            ) {
                "txt"
            } else {
                "epub"
            };
            let (bytes, _mime) = net::download(&client, &server.base_url, &book_id, format).await?;
            let (text, label) = if format == "txt" {
                let d = qingdu_core::decode::decode_text(&bytes)
                    .map_err(|_| "这个文件看起来不是文本文件")?;
                (d.text, format!("TXT · {}", d.encoding))
            } else {
                let parsed = qingdu_core::epub_text::extract(&bytes)?;
                (parsed.text, "EPUB 文字模式".to_string())
            };
            let id = format!("talebook:{}:{}", server.id, book_id);
            let opened = lib(&state)?
                .import_remote_text(
                    id,
                    detail.title,
                    detail.author,
                    label,
                    text,
                    RemoteRef {
                        server_id: server.id,
                        book_id,
                        format: format.into(),
                    },
                    now_ms(),
                )
                .map_err(|e| e.to_string())?;
            Ok(RemoteOpenResult::Opened { opened })
        }
    }
}

#[tauri::command]
async fn talebook_convert(
    state: State<'_, AppState>,
    server_id: String,
    book_id: String,
) -> Result<qingdu_core::serde_json::Value, String> {
    let started = std::time::Instant::now();
    let (server, client) = server_client(&state, &server_id).await?;
    let detail = net::detail(&client, &server.base_url, &book_id).await?;
    match qingdu_core::talebook::choose_format(&detail.files) {
        qingdu_core::talebook::Choice::Convert { .. } => {}
        _ => return Err("这本书当前不符合转换条件".into()),
    }
    let result = net::convert(&client, &server.base_url, &book_id).await;
    eprintln!(
        "[QingDu TaleBook] conversion result={} duration_ms={}",
        if result.is_ok() { "accepted" } else { "failed" },
        started.elapsed().as_millis()
    );
    result?;
    Ok(qingdu_core::serde_json::json!({"status":"converting"}))
}

#[tauri::command]
async fn talebook_poll_epub(
    state: State<'_, AppState>,
    server_id: String,
    book_id: String,
) -> Result<bool, String> {
    let (server, client) = server_client(&state, &server_id).await?;
    let d = net::detail(&client, &server.base_url, &book_id).await?;
    Ok(d.files.iter().any(|(f, _)| f == "epub"))
}
#[tauri::command]
fn remove_server(state: State<'_, AppState>, id: String) -> Result<(), String> {
    let store = state
        .servers
        .lock()
        .map_err(|_| "内部状态异常，请重启轻读".to_string())?;
    let mut servers = store.list();
    if let Some(server) = servers.iter().find(|s| s.id == id) {
        if server.kind == qingdu_core::ServerKind::Komga {
            secrets::delete_komga_credential(
                &server.id,
                server.username.as_deref(),
                server.auth_mode == "apikey",
            )?;
        } else if let Some(user) = server.username.as_deref() {
            secrets::delete_password(&server.id, user)?;
        }
    }
    servers.retain(|s| s.id != id);
    state.sessions.reset(&id);
    store
        .save(&servers)
        .map_err(|_| "无法保存书库设置".to_string())
}
#[tauri::command]
async fn test_server(state: State<'_, AppState>, id: String) -> Result<net::TestResult, String> {
    let server = {
        let store = state
            .servers
            .lock()
            .map_err(|_| "内部状态异常，请重启轻读".to_string())?;
        store
            .list()
            .into_iter()
            .find(|s| s.id == id)
            .ok_or("没有找到这条书库设置")?
    };
    if server.kind == qingdu_core::ServerKind::Komga {
        let credential = secrets::get_komga_credential(
            &server.id,
            server.username.as_deref(),
            server.auth_mode == "apikey",
        )?;
        return Ok(net::test_komga(&server, credential.as_deref()).await);
    }
    let password = match server.username.as_deref() {
        Some(user) => secrets::get_password(&server.id, user)?,
        None => None,
    };
    if server.username.is_some() && password.is_none() {
        return Ok(net::TestResult {
            ok: false,
            title: None,
            version: None,
            books: None,
            mode: "login".into(),
            user: None,
            is_admin: None,
            message: "请重新输入密码".into(),
        });
    }
    Ok(net::test(&state.sessions, &server, password.as_deref()).await)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let root = app.path().app_data_dir()?;
            let comic_cache_root = root.join("comic-tmp");
            let _ = fs::remove_dir_all(&comic_cache_root);
            fs::create_dir_all(&comic_cache_root)?;
            let dir = root.join("library");
            let library = Library::open(dir)?;
            let servers = ServerStore::open(root.clone())?;
            app.manage(AppState {
                library: Mutex::new(library),
                fonts: FontStore::new(root.join("fonts")),
                servers: Mutex::new(servers),
                sessions: net::Sessions::default(),
                comic_sessions: RwLock::new(HashMap::new()),
                comic_cache: Mutex::new(ComicImageCache::default()),
                cover_cache: Mutex::new(CoverImageCache::default()),
                comic_cache_root,
            });
            Ok(())
        })
        .register_asynchronous_uri_scheme_protocol("qdimg", |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            tauri::async_runtime::spawn(async move {
                let response = comic_image(&app, request).await;
                responder.respond(response);
            });
        })
        .invoke_handler(tauri::generate_handler![
            get_settings,
            save_settings,
            list_books,
            detect_file_kind,
            open_book_path,
            open_book_cached,
            save_progress,
            remove_book,
            clear_history,
            clear_text_cache,
            cache_bytes,
            list_fonts,
            import_font,
            load_font,
            remove_font,
            list_servers,
            save_server,
            remove_server,
            test_server,
            talebook_list,
            talebook_open,
            talebook_convert,
            talebook_poll_epub,
            komga_libraries,
            komga_series,
            komga_books,
            komga_open,
            komga_neighbor,
            open_comic,
            comic_neighbor,
            close_comic,
            save_comic_progress,
        ])
        .run(tauri::generate_context!())
        .expect("启动轻读失败");
}
