use super::{
    sort_packages, ManagerKind, Package, PackageDetails, PackageManager, SimulationResult,
};
use anyhow::{bail, Context, Result};
use std::collections::HashSet;
use std::path::Path;
use std::process::Command;

pub struct Pacman;

impl PackageManager for Pacman {
    fn kind(&self) -> ManagerKind {
        ManagerKind::Pacman
    }

    fn name(&self) -> &'static str {
        "Pacman"
    }

    fn requires_sudo(&self) -> bool {
        true
    }

    fn pre_remove_check(&self) -> Option<String> {
        if Path::new("/var/lib/pacman/db.lck").exists() {
            return Some(
                "Pacman database is locked (/var/lib/pacman/db.lck). Wait for other package operations to finish."
                    .to_string(),
            );
        }
        None
    }

    fn list_packages(&self) -> Result<Vec<Package>> {
        let output = Command::new("pacman")
            .arg("-Q")
            .output()
            .context("Failed to execute pacman")?;

        if !output.status.success() {
            let err = String::from_utf8_lossy(&output.stderr);
            bail!("pacman -Q failed: {}", err.trim());
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        let mut packages = Vec::new();

        for line in stdout.lines() {
            let mut parts = line.split_whitespace();
            if let (Some(name), Some(version)) = (parts.next(), parts.next()) {
                packages.push(Package {
                    name: name.to_string(),
                    version: version.to_string(),
                    id: name.to_string(),
                });
            }
        }

        sort_packages(&mut packages);
        Ok(packages)
    }

    fn package_info(&self, id: &str) -> Result<PackageDetails> {
        let output = Command::new("pacman")
            .env("LC_ALL", "C")
            .args(["-Qi", "--", id])
            .output()
            .context("Failed to query pacman package info")?;

        if !output.status.success() {
            let err = String::from_utf8_lossy(&output.stderr);
            bail!("{}", err.trim());
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        let wanted = [
            "Version",
            "Architecture",
            "Installed Size",
            "Install Reason",
            "Licenses",
            "URL",
            "Required By",
        ];

        let mut details = PackageDetails::default();
        for line in stdout.lines() {
            if let Some((key, val)) = line.split_once(':') {
                let k = key.trim();
                let v = val.trim();
                if k == "Description" {
                    if !v.is_empty() && v != "None" {
                        details.description = Some(v.to_string());
                    }
                } else if wanted.contains(&k) && !v.is_empty() {
                    details.fields.push((k.to_string(), v.to_string()));
                }
            }
        }

        Ok(details)
    }

    fn simulate_remove(&self, packages: &[String]) -> SimulationResult {
        let mut cmd = Command::new("pacman");
        cmd.env("LC_ALL", "C")
            .args(["-Rns", "--print", "--print-format", "%n", "--"]);
        for pkg in packages {
            cmd.arg(pkg);
        }

        let output = match cmd.output() {
            Ok(o) => o,
            Err(e) => {
                return SimulationResult::Blocked {
                    reason: format!("Failed to run dry-run: {e}"),
                };
            }
        };

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
            let reason = if !stderr.is_empty() {
                stderr
            } else if !stdout.is_empty() {
                stdout
            } else {
                format!("pacman dry-run exited with {}", output.status)
            };
            return SimulationResult::Blocked { reason };
        }

        let requested: HashSet<&str> = packages.iter().map(|s| s.as_str()).collect();
        let stdout = String::from_utf8_lossy(&output.stdout);
        let mut total_packages = Vec::new();
        let mut extra_deps = Vec::new();

        for line in stdout.lines() {
            let pkg = line.trim();
            if pkg.is_empty() {
                continue;
            }
            if !requested.contains(pkg) {
                extra_deps.push(pkg.to_string());
            }
            total_packages.push(pkg.to_string());
        }

        SimulationResult::Verified {
            total_packages,
            extra_deps,
        }
    }

    fn build_remove_command(&self, packages: &[String]) -> Command {
        let mut cmd = Command::new("sudo");
        cmd.args(["pacman", "-Rns", "--noconfirm", "--"]);
        for pkg in packages {
            cmd.arg(pkg);
        }
        cmd
    }

    fn describe_remove_command(&self, packages: &[String]) -> String {
        format!("sudo pacman -Rns --noconfirm -- {}", packages.join(" "))
    }
}
