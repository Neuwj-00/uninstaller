use super::{
    sort_packages, ManagerKind, Package, PackageDetails, PackageManager, SimulationResult,
};
use anyhow::{bail, Context, Result};
use std::collections::HashSet;
use std::process::Command;

pub struct Dnf;

impl PackageManager for Dnf {
    fn kind(&self) -> ManagerKind {
        ManagerKind::Dnf
    }

    fn name(&self) -> &'static str {
        "DNF"
    }

    fn requires_sudo(&self) -> bool {
        true
    }

    fn list_packages(&self) -> Result<Vec<Package>> {
        let output = Command::new("rpm")
            .args(["-qa", "--qf", "%{NAME}\t%{VERSION}-%{RELEASE}\n"])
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
            if parts.len() >= 2 {
                let name = parts[0].trim();
                let version = parts[1].trim();
                packages.push(Package {
                    name: name.to_string(),
                    version: if version.is_empty() {
                        "-".to_string()
                    } else {
                        version.to_string()
                    },
                    id: name.to_string(),
                });
            }
        }

        sort_packages(&mut packages);
        Ok(packages)
    }

    fn package_info(&self, id: &str) -> Result<PackageDetails> {
        let output = Command::new("rpm")
            .env("LC_ALL", "C")
            .args(["-qi", "--", id])
            .output()
            .context("Failed to query rpm package info")?;

        if !output.status.success() {
            let err = String::from_utf8_lossy(&output.stderr);
            bail!("{}", err.trim());
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        let mut details = PackageDetails::default();
        let mut in_description = false;
        let mut desc_lines: Vec<String> = Vec::new();

        let wanted = ["Version", "Release", "Architecture", "Size", "License", "URL", "Summary"];

        for line in stdout.lines() {
            if in_description {
                let trimmed = line.trim();
                if !trimmed.is_empty() {
                    desc_lines.push(trimmed.to_string());
                }
                continue;
            }

            if line.trim_start().starts_with("Description") {
                in_description = true;
                continue;
            }

            if let Some((key, val)) = line.split_once(':') {
                let k = key.trim();
                let v = val.trim();
                if wanted.contains(&k) && !v.is_empty() {
                    let display_val = if k == "Size" {
                        if let Ok(bytes) = v.parse::<f64>() {
                            if bytes >= 1024.0 * 1024.0 {
                                format!("{:.2} MiB", bytes / (1024.0 * 1024.0))
                            } else if bytes >= 1024.0 {
                                format!("{:.1} KiB", bytes / 1024.0)
                            } else {
                                format!("{bytes:.0} B")
                            }
                        } else {
                            v.to_string()
                        }
                    } else {
                        v.to_string()
                    };
                    details.fields.push((k.to_string(), display_val));
                }
            }
        }

        if !desc_lines.is_empty() {
            details.description = Some(desc_lines.join(" "));
        }

        Ok(details)
    }

    fn simulate_remove(&self, packages: &[String]) -> SimulationResult {
        let mut cmd = Command::new("dnf");
        cmd.env("LC_ALL", "C")
            .args(["remove", "-C", "--assumeno", "--"]);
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

        // `dnf --assumeno` intentionally exits with status 1 after printing the transaction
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

    fn build_remove_command(&self, packages: &[String]) -> Command {
        let mut cmd = Command::new("sudo");
        cmd.args(["dnf", "remove", "-y", "--"]);
        for pkg in packages {
            cmd.arg(pkg);
        }
        cmd
    }

    fn describe_remove_command(&self, packages: &[String]) -> String {
        format!("sudo dnf remove -y -- {}", packages.join(" "))
    }
}
