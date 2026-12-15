use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::model::{Collection, Environment, HistoryEntry};

#[derive(Default, Serialize, Deserialize)]
pub struct AppState {
    pub collections: Vec<Collection>,
    pub history: Vec<HistoryEntry>,
    pub environments: Vec<Environment>,
    pub active_env: usize,
}

fn state_path() -> PathBuf {
    let mut p = dirs_next();
    p.push("rustman");
    std::fs::create_dir_all(&p).ok();
    p.push("state.json");
    p
}

fn dirs_next() -> PathBuf {
    // ~/.local/share on Linux, ~/Library/Application Support on macOS, %APPDATA% on Windows
    if let Some(home) = std::env::var_os("HOME") {
        #[cfg(target_os = "macos")]
        {
            let mut p = PathBuf::from(home);
            p.push("Library/Application Support");
            return p;
        }
        #[cfg(not(target_os = "macos"))]
        {
            let mut p = PathBuf::from(home);
            p.push(".local/share");
            return p;
        }
    }
    PathBuf::from(".")
}

pub fn load() -> AppState {
    let path = state_path();
    std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save(state: &AppState) {
    let path = state_path();
    if let Ok(json) = serde_json::to_string_pretty(state) {
        std::fs::write(path, json).ok();
    }
}
