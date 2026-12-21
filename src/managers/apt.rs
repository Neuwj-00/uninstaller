use super::{
    sort_packages, ManagerKind, Package, PackageDetails, PackageManager, SimulationResult,
};
use anyhow::{bail, Context, Result};
use std::collections::HashSet;
use std::process::Command;

pub struct Apt;

impl PackageManager for Apt {
    fn kind(&self) -> ManagerKind {
        ManagerKind::Apt
    }

    fn name(&self) -> &'static str {
        "APT"
    }

    fn requires_sudo(&self) -> bool {
        true
    }

    fn list_packages(&self) -> Result<Vec<Package>> {
        let output = Command::new("dpkg-query")
            .args(["-W", "-f=${db:Status-Abbrev}\t${Package}\t${Version}\n"])
            .output()
            .context("Failed to execute dpkg-query")?;

        if !output.status.success() {
            let err = String::from_utf8_lossy(&output.stderr);
            bail!("dpkg-query failed: {}", err.trim());
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        let mut packages = Vec::new();

        for line in stdout.lines() {
            let parts: Vec<&str> = line.split('\t').collect();
            if parts.len() >= 3 {
                let status = parts[0].trim();
                if !status.starts_with("ii") {
                    continue;
                }
                let name = parts[1].trim();
                let version = parts[2].trim();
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
        let output = Command::new("dpkg-query")
            .env("LC_ALL", "C")
            .args(["-s", "--", id])
            .output()
            .context("Failed to query dpkg-query package info")?;

        if !output.status.success() {
            let err = String::from_utf8_lossy(&output.stderr);
            bail!("{}", err.trim());
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        let mut details = PackageDetails::default();
        let mut in_description = false;
        let mut desc_lines: Vec<String> = Vec::new();

        let wanted = [
            "Version",
            "Architecture",
            "Installed-Size",
            "Section",
            "Maintainer",
            "Homepage",
        ];

        for line in stdout.lines() {
            if in_description {
                if line.starts_with(' ') || line.starts_with('\t') {
                    let trimmed = line.trim();
                    if trimmed != "." {
                        desc_lines.push(trimmed.to_string());
                    }
                    continue;
                } else {
                    in_description = false;
                }
            }

            if let Some((key, val)) = line.split_once(':') {
                let k = key.trim();
                let v = val.trim();
                if k == "Description" {
                    in_description = true;
                    if !v.is_empty() {
                        desc_lines.push(v.to_string());
                    }
                } else if wanted.contains(&k) && !v.is_empty() {
                    let display_val = if k == "Installed-Size" {
                        if let Ok(kb) = v.parse::<f64>() {
                            if kb >= 1024.0 {
                                format!("{:.2} MiB", kb / 1024.0)
                            } else {
                                format!("{kb:.0} KiB")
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
        let mut cmd = Command::new("apt-get");
        cmd.env("LC_ALL", "C").args(["-s", "remove", "--"]);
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
            let reason = if !stderr.is_empty() {
                stderr
            } else {
                format!("apt-get simulation exited with {}", output.status)
            };
            return SimulationResult::Blocked { reason };
        }

        let requested: HashSet<&str> = packages.iter().map(|s| s.as_str()).collect();
        let stdout = String::from_utf8_lossy(&output.stdout);
        let mut total_packages = Vec::new();
        let mut extra_deps = Vec::new();

        for line in stdout.lines() {
            if let Some(rest) = line.strip_prefix("Remv ") {
                if let Some(pkg) = rest.split_whitespace().next() {
                    if !requested.contains(pkg) {
                        extra_deps.push(pkg.to_string());
                    }
                    total_packages.push(pkg.to_string());
                }
            }
        }

        SimulationResult::Verified {
            total_packages,
            extra_deps,
        }
    }

    fn build_remove_command(&self, packages: &[String]) -> Command {
        let mut cmd = Command::new("sudo");
        cmd.args(["apt-get", "remove", "-y", "--"]);
        for pkg in packages {
            cmd.arg(pkg);
        }
        cmd
    }

    fn describe_remove_command(&self, packages: &[String]) -> String {
        format!("sudo apt-get remove -y -- {}", packages.join(" "))
    }
}
