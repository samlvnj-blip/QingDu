//! 轻读核心库：与界面框架无关，可在任意平台单独测试。

pub mod comic;
pub mod decode;
pub mod epub_text;
pub mod fonts;
pub mod komga;
pub mod library;
pub mod servers;
pub mod talebook;

pub use fonts::{FontEntry, FontStore, MAX_FONT_BYTES};
pub use library::RemoteRef;
pub use library::{BookEntry, BookMeta, Library, LibraryError, OpenedBook, Settings};
pub use serde;
pub use serde_json;
pub use servers::{SaveServerInput, ServerConfig, ServerKind, ServerStore, ServerView, UrlError};

/// 当前时间（毫秒时间戳）
pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
