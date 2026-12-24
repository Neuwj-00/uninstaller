pub mod apt;
pub mod dnf;
pub mod flatpak;
pub mod pacman;

use crate::engine::models::{
    BackendDescriptor, BackendKind, Package, RemovalMode, SimulationResult,
};
use anyhow::Result;
use std::env;
use std::path::Path;
use std::process::Command;

pub trait PackageBackend: Send + Sync {
    fn kind(&self) -> BackendKind;
    fn name(&self) -> &'static str;
    fn requires_sudo(&self) -> bool;
    fn supported_modes(&self) -> Vec<RemovalMode>;
    fn default_mode(&self) -> RemovalMode;

    fn descriptor(&self) -> BackendDescriptor {
        BackendDescriptor {
            kind: self.kind(),
            name: self.name(),
            requires_sudo: self.requires_sudo(),
            supported_modes: self.supported_modes(),
            default_mode: self.default_mode(),
        }
    }

    fn list_packages(&self) -> Result<Vec<Package>>;
    fn simulate_remove(&self, packages: &[String], mode: RemovalMode) -> SimulationResult;
    fn pre_remove_check(&self) -> Option<String> {
        None
    }
    fn build_remove_command(&self, packages: &[String], mode: RemovalMode) -> Command;
    fn describe_remove_command(&self, packages: &[String], mode: RemovalMode) -> String;
    fn describe_reinstall_command(&self, packages: &[String]) -> String;
}

pub fn build_backend(kind: BackendKind) -> Box<dyn PackageBackend> {
    match kind {
        BackendKind::Pacman => Box::new(pacman::PacmanBackend),
        BackendKind::Dnf => Box::new(dnf::DnfBackend),
        BackendKind::Apt => Box::new(apt::AptBackend),
        BackendKind::Flatpak => Box::new(flatpak::FlatpakBackend),
    }
}

pub fn command_exists(bin: &str) -> bool {
    let standard_paths = [
        format!("/usr/bin/{bin}"),
        format!("/bin/{bin}"),
        format!("/usr/local/bin/{bin}"),
    ];
    if standard_paths.iter().any(|p| Path::new(p).exists()) {
        return true;
    }

    if let Some(path_var) = env::var_os("PATH") {
        for dir in env::split_paths(&path_var) {
            if dir.join(bin).is_file() {
                return true;
            }
        }
    }
    false
}

pub fn detect_available_backends() -> Vec<Box<dyn PackageBackend>> {
    let mut backends: Vec<Box<dyn PackageBackend>> = Vec::new();

    if command_exists("pacman") {
        backends.push(Box::new(pacman::PacmanBackend));
    }
    if command_exists("dnf") {
        backends.push(Box::new(dnf::DnfBackend));
    }
    if command_exists("apt-get") && command_exists("dpkg-query") {
        backends.push(Box::new(apt::AptBackend));
    }
    if command_exists("flatpak") {
        backends.push(Box::new(flatpak::FlatpakBackend));
    }

    backends
}

pub fn sort_packages_default(packages: &mut [Package]) {
    packages.sort_by(|a, b| {
        a.name
            .to_ascii_lowercase()
            .cmp(&b.name.to_ascii_lowercase())
            .then_with(|| a.id.cmp(&b.id))
    });
}

/// Parses human-readable sizes like `445.73 MiB`, `10.15 KiB`, `1.2 GB`, `850 B`.
pub fn parse_human_size(raw: &str) -> u64 {
    let cleaned = raw.replace('\u{a0}', " ");
    let mut parts = cleaned.split_whitespace();
    let Some(num_str) = parts.next() else {
        return 0;
    };
    let num_norm = num_str.replace(',', ".");
    let Ok(val) = num_norm.parse::<f64>() else {
        return 0;
    };
    let unit = parts.next().unwrap_or("B").to_ascii_lowercase();
    let mult: f64 = match unit.as_str() {
        "b" | "bytes" => 1.0,
        "kib" | "k" => 1024.0,
        "kb" => 1000.0,
        "mib" | "m" => 1024.0 * 1024.0,
        "mb" => 1000.0 * 1000.0,
        "gib" | "g" => 1024.0 * 1024.0 * 1024.0,
        "gb" => 1000.0 * 1000.0 * 1000.0,
        "tib" | "t" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
        "tb" => 1000.0 * 1000.0 * 1000.0 * 1000.0,
        _ => 1.0,
    };
    (val * mult).max(0.0) as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_human_sizes() {
        assert_eq!(parse_human_size("10.00 KiB"), 10 * 1024);
        assert_eq!(parse_human_size("2.5 MiB"), (2.5 * 1024.0 * 1024.0) as u64);
        assert_eq!(parse_human_size("1.0 GB"), 1_000_000_000);
        assert_eq!(parse_human_size("512 B"), 512);
    }
}
