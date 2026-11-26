use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{fs, io::Write, path::PathBuf};
use url::Url;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ServerKind {
    Talebook,
    Komga,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerConfig {
    pub id: String,
    pub kind: ServerKind,
    pub name: String,
    pub base_url: String,
    pub username: Option<String>,
    #[serde(default = "default_auth_mode")]
    pub auth_mode: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerView {
    #[serde(flatten)]
    pub config: ServerConfig,
    pub has_password: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveServerInput {
    pub id: Option<String>,
    pub kind: ServerKind,
    pub name: String,
    pub base_url: String,
    pub username: Option<String>,
    pub password: Option<String>,
    pub auth_mode: Option<String>,
}

impl std::fmt::Debug for ServerConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ServerConfig")
            .field("id", &self.id)
            .field("kind", &self.kind)
            .field("name", &self.name)
            .field("base_url", &self.base_url)
            .field("username", &self.username)
            .field("auth_mode", &self.auth_mode)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UrlError(pub String);
impl std::fmt::Display for UrlError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for UrlError {}

pub fn normalize_url(input: &str) -> Result<String, UrlError> {
    let input = input.trim();
    if input.is_empty() {
        return Err(UrlError("地址格式不正确".into()));
    }
    let with_scheme = if input.contains("://") {
        input.to_string()
    } else {
        format!("http://{input}")
    };
    let authority = with_scheme
        .split_once("://")
        .map(|(_, rest)| rest.split(['/', '?', '#']).next().unwrap_or(""))
        .unwrap_or("");
    if !authority.is_ascii() {
        return Err(UrlError("地址格式不正确".into()));
    }
    let mut url = Url::parse(&with_scheme).map_err(|_| UrlError("地址格式不正确".into()))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(UrlError("只支持 http 或 https".into()));
    }
    if url.host_str().is_none() {
        return Err(UrlError("地址格式不正确".into()));
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err(UrlError("地址不能包含查询参数或片段".into()));
    }
    let _ = url.set_username("");
    let _ = url.set_password(None);
    let path = url.path().trim_end_matches('/').to_string();
    url.set_path(if path.is_empty() { "/" } else { &path });
    let mut result = url.to_string();
    if result.ends_with('/') {
        result.pop();
    }
    Ok(result)
}

pub fn server_id(_kind: ServerKind, normalized_url: &str) -> String {
    let hash = Sha256::digest(normalized_url.as_bytes());
    hash[..6].iter().map(|b| format!("{b:02x}")).collect()
}

#[derive(Debug, Serialize, Deserialize)]
struct ServerFile {
    #[serde(default = "version_one")]
    version: u32,
    #[serde(default)]
    servers: Vec<ServerConfig>,
}
fn version_one() -> u32 {
    1
}

pub struct ServerStore {
    dir: PathBuf,
}
impl ServerStore {
    pub fn open(dir: impl Into<PathBuf>) -> std::io::Result<Self> {
        let dir = dir.into();
        fs::create_dir_all(&dir)?;
        let store = Self { dir };
        if !store.path().exists() {
            store.save(&[])?;
        }
        Ok(store)
    }
    fn path(&self) -> PathBuf {
        self.dir.join("servers.json")
    }
    pub fn list(&self) -> Vec<ServerConfig> {
        let path = self.path();
        let Ok(bytes) = fs::read(&path) else {
            return vec![];
        };
        match serde_json::from_slice::<ServerFile>(&bytes) {
            Ok(file) => file.servers,
            Err(_) => {
                let suffix = crate::now_ms();
                let backup = self.dir.join(format!("servers.json.corrupt-{suffix}"));
                let _ = fs::rename(path, backup);
                let fresh = vec![];
                let _ = self.save(&fresh);
                fresh
            }
        }
    }
    pub fn save(&self, servers: &[ServerConfig]) -> std::io::Result<()> {
        let data = serde_json::to_vec_pretty(&ServerFile {
            version: 1,
            servers: servers.to_vec(),
        })
        .map_err(std::io::Error::other)?;
        let tmp = self.path().with_extension("tmp");
        {
            let mut f = fs::File::create(&tmp)?;
            f.write_all(&data)?;
            f.sync_all()?;
        }
        fs::rename(tmp, self.path())
    }
}
fn default_auth_mode() -> String {
    "basic".into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;
    #[test]
    fn url_normalization_examples() {
        let cases = [
            ("example.com", "http://example.com"),
            ("HTTP://EXAMPLE.COM/", "http://example.com"),
            ("example.com///", "http://example.com"),
            ("example.com/proxy/", "http://example.com/proxy"),
            (
                "http://EXAMPLE.com:8080/base/",
                "http://example.com:8080/base",
            ),
            ("192.0.2.1:80", "http://192.0.2.1"),
            ("https://EXAMPLE.com", "https://example.com"),
            ("https://EXAMPLE.com:444/x/", "https://example.com:444/x"),
            ("example.com/a/b", "http://example.com/a/b"),
            ("http://example.com:8082", "http://example.com:8082"),
            ("http://example.com/a//", "http://example.com/a"),
            ("EXAMPLE.com/path", "http://example.com/path"),
        ];
        for (input, expected) in cases {
            assert_eq!(normalize_url(input).unwrap(), expected, "{input}");
        }
        for input in [
            "ftp://example.com",
            "http://example.com?q=1",
            "",
            "   ",
            "中文",
        ] {
            assert!(normalize_url(input).is_err(), "{input}");
        }
    }
    #[test]
    fn id_is_stable_and_kind_independent() {
        let a = normalize_url("EXAMPLE.com/").unwrap();
        assert_eq!(
            server_id(ServerKind::Talebook, &a),
            server_id(
                ServerKind::Komga,
                &normalize_url("http://example.com").unwrap()
            )
        );
        assert_eq!(server_id(ServerKind::Talebook, &a).len(), 12);
    }
    #[test]
    fn new_store_is_empty_corrupt_backup_and_roundtrip() {
        let d = tempdir().unwrap();
        let s = ServerStore::open(d.path()).unwrap();
        assert!(s.list().is_empty());
        let one = s.list();
        s.save(&one).unwrap();
        assert_eq!(s.list(), one);
        fs::write(d.path().join("servers.json"), b"broken").unwrap();
        assert!(s.list().is_empty());
        assert!(fs::read_dir(d.path()).unwrap().flatten().any(|e| e
            .file_name()
            .to_string_lossy()
            .starts_with("servers.json.corrupt-")));
    }
    #[test]
    fn existing_server_configuration_is_not_modified_on_open() {
        let d = tempdir().unwrap();
        let original = br#"{"version":1,"servers":[{"id":"old","kind":"talebook","name":"TaleBook","baseUrl":"http://books.example","username":null}]}"#;
        fs::write(d.path().join("servers.json"), original).unwrap();
        let store = ServerStore::open(d.path()).unwrap();
        let list = store.list();
        assert_eq!(list[0].auth_mode, "basic");
        assert_eq!(list.len(), 1);
        assert_eq!(fs::read(d.path().join("servers.json")).unwrap(), original);
    }
}
