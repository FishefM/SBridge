use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipboardHistoryEntry {
    pub id: String,
    pub peer_name: String,
    pub text: String,
    pub received_ms: u64,
}

fn clipboard_history_file(data_dir: &Path) -> PathBuf {
    data_dir.join("clipboard_history.json")
}

pub fn load_clipboard_history(data_dir: &Path) -> Vec<ClipboardHistoryEntry> {
    let Ok(raw) = std::fs::read_to_string(clipboard_history_file(data_dir)) else {
        return Vec::new();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

pub fn save_clipboard_history(data_dir: &Path, entries: &[ClipboardHistoryEntry]) {
    if let Ok(json) = serde_json::to_string(entries) {
        let _ = std::fs::write(clipboard_history_file(data_dir), json);
    }
}
