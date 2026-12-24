use super::{sort_packages_default, PackageBackend};
use crate::engine::models::{BackendKind, InstallReason, Package, RemovalMode, SimulationResult};
use crate::engine::safety::classify_risk;
use anyhow::{bail, Context, Result};
use std::collections::HashSet;
use std::process::Command;

pub struct DnfBackend;

impl PackageBackend for DnfBackend {
    fn kind(&self) -> BackendKind {
        BackendKind::Dnf
    }

    fn name(&self) -> &'static str {
        "DNF"
    }

    fn requires_sudo(&self) -> bool {
        true
    }

    fn supported_modes(&self) -> Vec<RemovalMode> {
        vec![RemovalMode::Standard, RemovalMode::CleanDeps]
    }

    fn default_mode(&self) -> RemovalMode {
        RemovalMode::CleanDeps
    }

    fn list_packages(&self) -> Result<Vec<Package>> {
        let output = Command::new("rpm")
            .args([
                "-qa",
                "--qf",
                "%{NAME}\t%{VERSION}-%{RELEASE}\t%{SIZE}\t%{ARCH}\t%{LICENSE}\t%{URL}\t%{SUMMARY}\n",
            ])
            .output()
            .context("Failed to execute rpm")?;

        if !output.status.success() {
            let err = String::from_utf8_lossy(&output.stderr);
            bail!("rpm -qa failed: {}", err.trim());
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        let mut packages = Vec::new();

        for line in stdout.lines() {
            let parts: Vec<&str> = line.split('\t').collect();
            if parts.len() < 2 {
                continue;
            }
            let name = parts[0].trim().to_string();
            if name.is_empty() {
                continue;
            }
            let version = parts[1].trim();
            let size_bytes = parts
                .get(2)
                .and_then(|s| s.trim().parse::<u64>().ok())
                .unwrap_or(0);
            let arch = parts.get(3).map(|s| s.trim()).filter(|s| !s.is_empty());
            let license = parts.get(4).map(|s| s.trim()).filter(|s| !s.is_empty());
            let url = parts
                .get(5)
                .map(|s| s.trim())
                .filter(|s| !s.is_empty() && *s != "(none)");
            let desc = parts.get(6).map(|s| s.trim()).filter(|s| !s.is_empty());

            let risk = classify_risk(&name, BackendKind::Dnf);
            packages.push(Package {
                id: name.clone(),
                name,
                version: if version.is_empty() {
                    "-".to_string()
                } else {
                    version.to_string()
                },
                size_bytes,
                description: desc.map(|s| s.to_string()),
                repo: None,
                architecture: arch.map(|s| s.to_string()),
                licenses: license.map(|s| s.to_string()),
                url: url.map(|s| s.to_string()),
                install_date: None,
                install_reason: InstallReason::Unknown,
                is_orphan: false,
                is_foreign: false,
                depends_on: Vec::new(),
                required_by: Vec::new(),
                optional_for: Vec::new(),
                risk,
            });
        }

        sort_packages_default(&mut packages);
        Ok(packages)
    }

    fn simulate_remove(&self, packages: &[String], mode: RemovalMode) -> SimulationResult {
        let mut cmd = Command::new("dnf");
        cmd.env("LC_ALL", "C").args(["remove", "-C", "--assumeno"]);
        if mode == RemovalMode::Standard {
            cmd.arg("--noautoremove");
        }
        cmd.arg("--");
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

        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);

        if stdout.contains("Removing:") || stdout.contains("Removing unused dependencies:") {
            let requested: HashSet<&str> = packages.iter().map(|s| s.as_str()).collect();
            let mut total_packages = Vec::new();
            let mut extra_deps = Vec::new();
            let mut in_section = false;

            for line in stdout.lines() {
                let trimmed = line.trim();
                if trimmed == "Removing:" || trimmed == "Removing unused dependencies:" {
                    in_section = true;
                    continue;
                }
                if trimmed.is_empty()
                    || trimmed.starts_with("Transaction Summary")
                    || trimmed.starts_with("Operation aborted")
                {
                    in_section = false;
                    continue;
                }
                if in_section {
                    if let Some(pkg) = trimmed.split_whitespace().next() {
                        if !requested.contains(pkg) {
                            extra_deps.push(pkg.to_string());
                        }
                        total_packages.push(pkg.to_string());
                    }
                }
            }

            if !total_packages.is_empty() {
                return SimulationResult::Verified {
                    total_packages,
                    extra_deps,
                };
            }
        }

        let err_text = stderr.trim();
        if !err_text.is_empty() {
            SimulationResult::Blocked {
                reason: err_text.to_string(),
            }
        } else {
            SimulationResult::NotSupported
        }
    }

    fn build_remove_command(&self, packages: &[String], mode: RemovalMode) -> Command {
        let mut cmd = Command::new("sudo");
        cmd.args(["dnf", "remove", "-y"]);
        if mode == RemovalMode::Standard {
            cmd.arg("--noautoremove");
        }
        cmd.arg("--");
        for pkg in packages {
            cmd.arg(pkg);
        }
        cmd
    }

    fn describe_remove_command(&self, packages: &[String], mode: RemovalMode) -> String {
        if mode == RemovalMode::Standard {
            format!("sudo dnf remove -y --noautoremove -- {}", packages.join(" "))
        } else {
            format!("sudo dnf remove -y -- {}", packages.join(" "))
        }
    }

    fn describe_reinstall_command(&self, packages: &[String]) -> String {
        format!("sudo dnf install -- {}", packages.join(" "))
    }
}
