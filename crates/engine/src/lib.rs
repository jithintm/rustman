//! Everything Rustman does that is not UI. No Tauri here, so tests are quick.
pub mod model;

pub mod convert;
pub mod store;
pub mod grpc;
pub mod http;
pub mod installed;
pub mod mock;
pub mod sheet;
pub mod ws;

/// Streaming output (WebSocket frames, server-sent events) goes through this.
pub type Sink = std::sync::Arc<dyn Fn(model::StreamEvent) + Send + Sync>;
