use crate::engine::models::{BackendKind, LeftoverItem, LeftoverKind};
use std::collections::HashSet;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

/// Protected directory names that must NEVER be offered for leftover cleanup.
const PROTECTED_NAMES: &[&str] = &[
    "systemd",
    "dbus",
    "dbus-1",
    "ssh",
    "gnupg",
    "gpg",
    "fontconfig",
    "fonts",
    "icons",
    "themes",
    "applications",
    "autostart",
    "mime",
    "keyrings",
    "gtk-2.0",
    "gtk-3.0",
    "gtk-4.0",
    "qt5ct",
    "qt6ct",
    "kde",
    "plasma",
    "gnome",
    "pulse",
    "pipewire",
    "wireplumber",
    "dconf",
    "gvfs",
    "trash",
    "recently-used.xbel",
    "user-dirs.dirs",
    "uninstaller",
    "xorg",
    "wayland",
    "mesa_shader_cache",
    "mesa_shader_cache_db",
    "nvidia",
    "fish",
    "zsh",
    "bash",
    "bin",
    "lib",
    "share",
];

/// Conservative user-directory leftover scanner (Revo Uninstaller style).
/// Scans `~/.config`, `~/.cache`, `~/.local/share`, `~/.local/state`, and (for Flatpak) `~/.var/app`.
/// Returned items default to `selected: false` so cleanup is always explicit opt-in.
pub fn scan_leftovers(backend: BackendKind, target_ids: &[String]) -> Vec<LeftoverItem> {
    let Some(home) = home_dir() else {
        return Vec::new();
    };

    let roots: Vec<(PathBuf, LeftoverKind)> = vec![
        (home.join(".config"), LeftoverKind::Config),
        (home.join(".cache"), LeftoverKind::Cache),
        (home.join(".local/share"), LeftoverKind::Data),
        (home.join(".local/state"), LeftoverKind::State),
    ];

    let mut seen: HashSet<PathBuf> = HashSet::new();
    let mut results: Vec<LeftoverItem> = Vec::new();

    for pkg_id in target_ids {
        // Flatpak dedicated sandbox data directory: ~/.var/app/<app_id>
        if backend == BackendKind::Flatpak {
            let var_app = home.join(".var/app").join(pkg_id);
            if var_app.exists() && seen.insert(var_app.clone()) {
                let size_bytes = path_size_bounded(&var_app, 6, 4000);
                results.push(LeftoverItem {
                    path: var_app,
                    size_bytes,
                    kind: LeftoverKind::FlatpakData,
                    package_name: pkg_id.clone(),
                    selected: false,
                });
            }
        }

        let candidates = candidate_dir_names(pkg_id);
        if candidates.is_empty() {
            continue;
        }

        for (root, kind) in &roots {
            let Ok(entries) = fs::read_dir(root) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                let Some(fname) = path.file_name().and_then(|s| s.to_str()) else {
                    continue;
                };
                let fname_lower = fname.to_ascii_lowercase();
                if PROTECTED_NAMES.contains(&fname_lower.as_str()) {
                    continue;
                }
                if candidates.iter().any(|c| c == &fname_lower) && seen.insert(path.clone()) {
                    let size_bytes = path_size_bounded(&path, 6, 4000);
                    results.push(LeftoverItem {
                        path,
                        size_bytes,
                        kind: *kind,
                        package_name: pkg_id.clone(),
                        selected: false,
                    });
                }
            }
        }
    }

    results.sort_by(|a, b| {
        b.size_bytes
            .cmp(&a.size_bytes)
            .then_with(|| a.path.cmp(&b.path))
    });
    results
}

/// Safely removes a leftover path ONLY if it resolves strictly inside one of the
/// allowed user application directories under `$HOME` (never follows symlinks out of `$HOME`).
pub fn safe_delete_leftover(path: &Path) -> Result<(), String> {
    let home = home_dir().ok_or_else(|| "Could not determine HOME directory".to_string())?;
    let allowed_roots = [
        home.join(".config"),
        home.join(".cache"),
        home.join(".local/share"),
        home.join(".local/state"),
        home.join(".var/app"),
    ];

    let meta = fs::symlink_metadata(path).map_err(|e| format!("Stat failed: {e}"))?;

    // Check parent directory canonically to ensure the entry sits inside an allowed root
    let parent = path
        .parent()
        .ok_or_else(|| "Refusing to delete path with no parent".to_string())?;
    let canon_parent =
        fs::canonicalize(parent).map_err(|e| format!("Canonicalize parent failed: {e}"))?;

    let is_inside_allowed = allowed_roots.iter().any(|root| {
        fs::canonicalize(root)
            .map(|cr| canon_parent == cr)
            .unwrap_or(false)
    });

    if !is_inside_allowed {
        return Err(format!(
            "Refused to delete path outside allowed user app directories: {}",
            path.display()
        ));
    }

    if let Some(fname) = path.file_name().and_then(|s| s.to_str()) {
        if PROTECTED_NAMES.contains(&fname.to_ascii_lowercase().as_str()) {
            return Err(format!("Refused to delete protected path: {fname}"));
        }
    }

    if meta.file_type().is_symlink() || meta.is_file() {
        fs::remove_file(path).map_err(|e| format!("Failed to remove file: {e}"))
    } else if meta.is_dir() {
        fs::remove_dir_all(path).map_err(|e| format!("Failed to remove directory: {e}"))
    } else {
        Err("Unsupported file type".to_string())
    }
}

fn candidate_dir_names(pkg_id: &str) -> Vec<String> {
    let lower = pkg_id.to_ascii_lowercase();
    let mut names: HashSet<String> = HashSet::new();

    // Exact package name
    if lower.len() >= 4 && !PROTECTED_NAMES.contains(&lower.as_str()) {
        names.insert(lower.clone());
    }

    // Strip common packaging suffixes (-bin, -git, -fresh, -still, -desktop, -app, -nightly)
    let suffixes = [
        "-bin",
        "-git",
        "-fresh",
        "-still",
        "-desktop",
        "-app",
        "-nightly",
        "-beta",
        "-esr",
        "-gtk",
        "-qt",
        "-wayland",
    ];
    for suf in suffixes {
        if let Some(stripped) = lower.strip_suffix(suf) {
            if stripped.len() >= 4 && !PROTECTED_NAMES.contains(&stripped) {
                names.insert(stripped.to_string());
            }
        }
    }

    // For Flatpak reverse-DNS IDs (e.g. org.mozilla.firefox -> firefox)
    if lower.contains('.') {
        if let Some(last) = lower.rsplit('.').next() {
            if last.len() >= 4 && !PROTECTED_NAMES.contains(&last) {
                names.insert(last.to_string());
            }
        }
    }

    names.into_iter().collect()
}

fn home_dir() -> Option<PathBuf> {
    env::var_os("HOME").map(PathBuf::from)
}

fn path_size_bounded(path: &Path, max_depth: usize, max_entries: usize) -> u64 {
    let mut visited = 0usize;
    walk_size(path, max_depth, max_entries, &mut visited)
}

fn walk_size(path: &Path, depth: usize, max_entries: usize, visited: &mut usize) -> u64 {
    if *visited >= max_entries {
        return 0;
    }
    *visited += 1;

    let Ok(meta) = fs::symlink_metadata(path) else {
        return 0;
    };
    if meta.file_type().is_symlink() {
        return 0;
    }
    if meta.is_file() {
        return meta.len();
    }
    if !meta.is_dir() || depth == 0 {
        return 0;
    }

    let Ok(entries) = fs::read_dir(path) else {
        return 0;
    };
    let mut total = 0u64;
    for entry in entries.flatten() {
        if *visited >= max_entries {
            break;
        }
        total = total.saturating_add(walk_size(&entry.path(), depth - 1, max_entries, visited));
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_conservative_candidates() {
        let c = candidate_dir_names("libreoffice-fresh");
        assert!(c.contains(&"libreoffice-fresh".to_string()));
        assert!(c.contains(&"libreoffice".to_string()));

        let f = candidate_dir_names("org.mozilla.firefox");
        assert!(f.contains(&"firefox".to_string()));

        // Short / protected names should be ignored
        let s = candidate_dir_names("git");
        assert!(s.is_empty());
        let p = candidate_dir_names("systemd");
        assert!(p.is_empty());
    }
}
