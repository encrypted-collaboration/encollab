pub mod engine;
mod file_cache;
pub mod git_http;
pub mod keystore;
pub mod local_db;
pub mod managed_ui;
pub mod realtime_client;
pub mod reminders;
pub mod transport;
pub mod web_ui;

pub use engine::ClientEngine;
pub use local_db::LocalDb;
pub use managed_ui::serve_managed_web_ui;
pub use realtime_client::RealtimeHandle;
pub use transport::{HttpTransport, MtlsClient};
pub use web_ui::{build_web_ui_router, serve_web_ui};
