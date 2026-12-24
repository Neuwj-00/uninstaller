use crate::engine::models::HistoryEntry;
use std::env;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::process::Command;

fn history_file_path() -> Option<PathBuf> {
    let home = env::var_os("HOME").map(PathBuf::from)?;
    Some(home.join(".local/share/uninstaller/history.tsv"))
}

fn current_timestamp() -> String {
    Command::new("date")
        .arg("+%Y-%m-%d %H:%M:%S")
        .output()
        .ok()
        .and_then(|o| {
            if o.status.success() {
                Some(String::from_utf8_lossy(&o.stdout).trim().to_string())
            } else {
                None
            }
        })
        .unwrap_or_else(|| "unknown-time".to_string())
}

pub fn record_history(
    backend: &str,
    mode: &str,
    freed_bytes: u64,
    packages: &[String],
    reinstall_cmd: &str,
) {
    let Some(path) = history_file_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }

    let ts = current_timestamp();
    let pkgs = packages.join(",").replace(['\t', '\n', '\r'], " ");
    let reinstall = reinstall_cmd.replace(['\t', '\n', '\r'], " ");
    let line = format!("{ts}\t{backend}\t{mode}\t{freed_bytes}\t{pkgs}\t{reinstall}\n");

    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = file.write_all(line.as_bytes());
    }
}

pub fn load_history(limit: usize) -> Vec<HistoryEntry> {
    let Some(path) = history_file_path() else {
        return Vec::new();
    };
    let Ok(content) = fs::read_to_string(path) else {
        return Vec::new();
    };

    let mut entries: Vec<HistoryEntry> = content
        .lines()
        .filter_map(|line| {
            let parts: Vec<&str> = line.split('\t').collect();
            if parts.len() < 6 {
                return None;
            }
            let freed_bytes = parts[3].parse::<u64>().unwrap_or(0);
            let packages: Vec<String> = parts[4]
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            Some(HistoryEntry {
                timestamp: parts[0].to_string(),
                backend: parts[1].to_string(),
                mode: parts[2].to_string(),
                freed_bytes,
                packages,
                reinstall_cmd: parts[5].to_string(),
            })
        })
        .collect();

    entries.reverse();
    entries.truncate(limit);
    entries
}
