use super::{parse_human_size, sort_packages_default, PackageBackend};
use crate::engine::models::{
    BackendKind, InstallReason, Package, RemovalMode, RiskInfo, SimulationResult,
};
use anyhow::{bail, Context, Result};
use std::process::Command;

pub struct FlatpakBackend;

impl PackageBackend for FlatpakBackend {
    fn kind(&self) -> BackendKind {
        BackendKind::Flatpak
    }

    fn name(&self) -> &'static str {
        "Flatpak"
    }

    fn requires_sudo(&self) -> bool {
        false
    }

    fn supported_modes(&self) -> Vec<RemovalMode> {
        vec![RemovalMode::Standard, RemovalMode::Purge]
    }

    fn default_mode(&self) -> RemovalMode {
        RemovalMode::Standard
    }

    fn list_packages(&self) -> Result<Vec<Package>> {
        let output = Command::new("flatpak")
            .env("LC_ALL", "C")
            .args([
                "list",
                "--app",
                "--columns=name,version,application,size,origin,installation,description",
            ])
            .output()
            .context("Failed to execute flatpak")?;

        if !output.status.success() {
            let err = String::from_utf8_lossy(&output.stderr);
            bail!("flatpak list failed: {}", err.trim());
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        let mut packages = Vec::new();

        for line in stdout.lines() {
            let parts: Vec<&str> = line.split('\t').collect();
            if parts.len() < 3 {
                continue;
            }
            let name = parts[0].trim();
            let version = parts[1].trim();
            let id = parts[2].trim();
            if id.is_empty() {
                continue;
            }
            let size_bytes = parts
                .get(3)
                .map(|s| parse_human_size(s.trim()))
                .unwrap_or(0);
            let origin = parts.get(4).map(|s| s.trim()).filter(|s| !s.is_empty());
            let installation = parts.get(5).map(|s| s.trim()).filter(|s| !s.is_empty());
            let desc = parts.get(6).map(|s| s.trim()).filter(|s| !s.is_empty());

            let repo = match (origin, installation) {
                (Some(o), Some(i)) => Some(format!("{o} ({i})")),
                (Some(o), None) => Some(o.to_string()),
                (None, Some(i)) => Some(i.to_string()),
                (None, None) => None,
            };

            packages.push(Package {
                id: id.to_string(),
                name: if name.is_empty() {
                    id.to_string()
                } else {
                    name.to_string()
                },
                version: if version.is_empty() {
                    "-".to_string()
                } else {
                    version.to_string()
                },
                size_bytes,
                description: desc.map(|s| s.to_string()),
                repo,
                architecture: None,
                licenses: None,
                url: None,
                install_date: None,
                install_reason: InstallReason::Explicit,
                is_orphan: false,
                is_foreign: false,
                depends_on: Vec::new(),
                required_by: Vec::new(),
                optional_for: Vec::new(),
                risk: RiskInfo::default(),
            });
        }

        sort_packages_default(&mut packages);
        Ok(packages)
    }

    fn simulate_remove(&self, _packages: &[String], _mode: RemovalMode) -> SimulationResult {
        SimulationResult::NotSupported
    }

    fn build_remove_command(&self, packages: &[String], mode: RemovalMode) -> Command {
        let mut cmd = Command::new("flatpak");
        cmd.args(["uninstall", "-y"]);
        if mode == RemovalMode::Purge {
            cmd.arg("--delete-data");
        }
        cmd.arg("--");
        for pkg in packages {
            cmd.arg(pkg);
        }
        cmd
    }

    fn describe_remove_command(&self, packages: &[String], mode: RemovalMode) -> String {
        if mode == RemovalMode::Purge {
            format!("flatpak uninstall -y --delete-data -- {}", packages.join(" "))
        } else {
            format!("flatpak uninstall -y -- {}", packages.join(" "))
        }
    }

    fn describe_reinstall_command(&self, packages: &[String]) -> String {
        format!("flatpak install -- {}", packages.join(" "))
    }
}
