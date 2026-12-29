#[cfg(not(target_os = "android"))]
use std::path::Path;

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReceivedFileDto {
    pub name: String,
    pub path: String,
    pub size: u64,
    pub modified_ms: u64,
}

#[cfg(not(target_os = "android"))]
fn month_folder_name(year: i32, month: u32) -> String {
    const MONTHS_ES: [&str; 12] = [
        "ENE", "FEB", "MAR", "ABR", "MAY", "JUN", "JUL", "AGO", "SEP", "OCT", "NOV", "DIC",
    ];
    let idx = month.saturating_sub(1).min(11) as usize;
    let yy = year.rem_euclid(100);
    format!("{} {:02}", MONTHS_ES[idx], yy)
}

#[cfg(not(target_os = "android"))]
fn unix_secs_to_year_month(secs: u64) -> (i32, u32) {
    // Howard Hinnant's civil_from_days algorithm (UTC fallback).
    let z = (secs / 86_400) as i64 + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if m <= 2 { 1 } else { 0 };
    (year as i32, m as u32)
}

#[cfg(not(target_os = "android"))]
pub fn current_month_folder() -> String {
    #[cfg(unix)]
    {
        if let Ok(out) = std::process::Command::new("date")
            .arg("+%Y %m")
            .output()
        {
            if out.status.success() {
                let text = String::from_utf8_lossy(&out.stdout);
                let mut parts = text.split_whitespace();
                if let (Some(y_str), Some(m_str)) = (parts.next(), parts.next()) {
                    if let (Ok(y), Ok(m)) = (y_str.parse::<i32>(), m_str.parse::<u32>()) {
                        return month_folder_name(y, m);
                    }
                }
            }
        }
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        if let Ok(out) = std::process::Command::new("powershell")
            .args(["-NoProfile", "-Command", "Get-Date -Format 'yyyy MM'"])
            .creation_flags(0x08000000)
            .output()
        {
            if out.status.success() {
                let text = String::from_utf8_lossy(&out.stdout);
                let mut parts = text.split_whitespace();
                if let (Some(y_str), Some(m_str)) = (parts.next(), parts.next()) {
                    if let (Ok(y), Ok(m)) = (y_str.parse::<i32>(), m_str.parse::<u32>()) {
                        return month_folder_name(y, m);
                    }
                }
            }
        }
    }
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let (year, month) = unix_secs_to_year_month(secs);
    month_folder_name(year, month)
}

#[cfg(not(target_os = "android"))]
pub fn collect_received_files_recursive(
    root: &Path,
    dir: &Path,
    out: &mut Vec<ReceivedFileDto>,
) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_received_files_recursive(root, &path, out);
            continue;
        }
        if !path.is_file() {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let modified_ms = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        let name = path
            .strip_prefix(root)
            .ok()
            .map(|rel| {
                rel.components()
                    .map(|c| c.as_os_str().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("/")
            })
            .unwrap_or_else(|| entry.file_name().to_string_lossy().into_owned());
        out.push(ReceivedFileDto {
            name,
            path: path.to_string_lossy().into_owned(),
            size: meta.len(),
            modified_ms,
        });
    }
}
