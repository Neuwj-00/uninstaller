use super::{
    sort_packages, ManagerKind, Package, PackageDetails, PackageManager, SimulationResult,
};
use anyhow::{bail, Context, Result};
use std::process::Command;

pub struct Flatpak;

impl PackageManager for Flatpak {
    fn kind(&self) -> ManagerKind {
        ManagerKind::Flatpak
    }

    fn name(&self) -> &'static str {
        "Flatpak"
    }

    fn requires_sudo(&self) -> bool {
        false
    }

    fn list_packages(&self) -> Result<Vec<Package>> {
        let output = Command::new("flatpak")
            .args(["list", "--app", "--columns=name,version,application"])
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
            if parts.len() >= 3 {
                let name = parts[0].trim();
                let version = parts[1].trim();
                let id = parts[2].trim();
                if id.is_empty() {
                    continue;
                }
                packages.push(Package {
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
                    id: id.to_string(),
                });
            }
        }

        sort_packages(&mut packages);
        Ok(packages)
    }

    fn package_info(&self, id: &str) -> Result<PackageDetails> {
        let output = Command::new("flatpak")
            .env("LC_ALL", "C")
            .args(["info", "--", id])
            .output()
            .context("Failed to query flatpak info")?;

        if !output.status.success() {
            let err = String::from_utf8_lossy(&output.stderr);
            bail!("{}", err.trim());
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        let mut details = PackageDetails::default();
        let wanted = [
            "ID",
            "Ref",
            "Arch",
            "Branch",
            "Version",
            "License",
            "Origin",
            "Installation",
            "Installed",
            "Runtime",
        ];

        for (idx, line) in stdout.lines().enumerate() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            if idx == 0 && !trimmed.contains(':') {
                details.description = Some(trimmed.to_string());
                continue;
            }
            if let Some((key, val)) = trimmed.split_once(':') {
                let k = key.trim();
                let v = val.trim();
                if wanted.contains(&k) && !v.is_empty() {
                    details.fields.push((k.to_string(), v.to_string()));
                }
            }
        }

        Ok(details)
    }

    fn simulate_remove(&self, _packages: &[String]) -> SimulationResult {
        SimulationResult::NotSupported
    }

    fn build_remove_command(&self, packages: &[String]) -> Command {
        let mut cmd = Command::new("flatpak");
        cmd.args(["uninstall", "-y", "--"]);
        for pkg in packages {
            cmd.arg(pkg);
        }
        cmd
    }

    fn describe_remove_command(&self, packages: &[String]) -> String {
        format!("flatpak uninstall -y -- {}", packages.join(" "))
    }
}
