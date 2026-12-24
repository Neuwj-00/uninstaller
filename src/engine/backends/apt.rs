use super::{sort_packages_default, PackageBackend};
use crate::engine::models::{BackendKind, InstallReason, Package, RemovalMode, SimulationResult};
use crate::engine::safety::classify_risk;
use anyhow::{bail, Context, Result};
use std::collections::HashSet;
use std::process::Command;
use std::thread;

pub struct AptBackend;

impl PackageBackend for AptBackend {
    fn kind(&self) -> BackendKind {
        BackendKind::Apt
    }

    fn name(&self) -> &'static str {
        "APT"
    }

    fn requires_sudo(&self) -> bool {
        true
    }

    fn supported_modes(&self) -> Vec<RemovalMode> {
        vec![
            RemovalMode::Standard,
            RemovalMode::CleanDeps,
            RemovalMode::Purge,
        ]
    }

    fn default_mode(&self) -> RemovalMode {
        RemovalMode::CleanDeps
    }

    fn list_packages(&self) -> Result<Vec<Package>> {
        let (dpkg_res, auto_set) = thread::scope(|s| {
            let h_dpkg = s.spawn(|| {
                Command::new("dpkg-query")
                    .args([
                        "-W",
                        "-f=${db:Status-Abbrev}\t${Package}\t${Version}\t${Installed-Size}\t${Section}\t${Architecture}\t${Homepage}\t${binary:Summary}\n",
                    ])
                    .output()
                    .context("Failed to execute dpkg-query")
            });
            let h_auto = s.spawn(query_auto_installed);

            let dpkg = h_dpkg.join().expect("dpkg-query thread panicked");
            let auto = h_auto.join().unwrap_or_default();
            (dpkg, auto)
        });

        let output = dpkg_res?;
        if !output.status.success() {
            let err = String::from_utf8_lossy(&output.stderr);
            bail!("dpkg-query failed: {}", err.trim());
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        let mut packages = Vec::new();

        for line in stdout.lines() {
            let parts: Vec<&str> = line.split('\t').collect();
            if parts.len() < 3 {
                continue;
            }
            if !parts[0].trim().starts_with("ii") {
                continue;
            }
            let name = parts[1].trim().to_string();
            if name.is_empty() {
                continue;
            }
            let version = parts[2].trim();
            let size_kb = parts
                .get(3)
                .and_then(|s| s.trim().parse::<u64>().ok())
                .unwrap_or(0);
            let section = parts.get(4).map(|s| s.trim()).filter(|s| !s.is_empty());
            let arch = parts.get(5).map(|s| s.trim()).filter(|s| !s.is_empty());
            let url = parts.get(6).map(|s| s.trim()).filter(|s| !s.is_empty());
            let desc = parts.get(7).map(|s| s.trim()).filter(|s| !s.is_empty());

            let install_reason = if auto_set.is_empty() {
                InstallReason::Unknown
            } else if auto_set.contains(&name) {
                InstallReason::Dependency
            } else {
                InstallReason::Explicit
            };

            let risk = classify_risk(&name, BackendKind::Apt);
            packages.push(Package {
                id: name.clone(),
                name,
                version: if version.is_empty() {
                    "-".to_string()
                } else {
                    version.to_string()
                },
                size_bytes: size_kb.saturating_mul(1024),
                description: desc.map(|s| s.to_string()),
                repo: section.map(|s| s.to_string()),
                architecture: arch.map(|s| s.to_string()),
                licenses: None,
                url: url.map(|s| s.to_string()),
                install_date: None,
                install_reason,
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
        let mut cmd = Command::new("apt-get");
        cmd.env("LC_ALL", "C").arg("-s");
        match mode {
            RemovalMode::Standard => {
                cmd.args(["remove", "--"]);
            }
            RemovalMode::CleanDeps => {
                cmd.args(["autoremove", "--"]);
            }
            RemovalMode::Purge => {
                cmd.args(["purge", "--auto-remove", "--"]);
            }
        }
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
            let rest = line
                .strip_prefix("Remv ")
                .or_else(|| line.strip_prefix("Purg "));
            if let Some(rest) = rest {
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

    fn build_remove_command(&self, packages: &[String], mode: RemovalMode) -> Command {
        let mut cmd = Command::new("sudo");
        cmd.arg("apt-get");
        match mode {
            RemovalMode::Standard => {
                cmd.args(["remove", "-y", "--"]);
            }
            RemovalMode::CleanDeps => {
                cmd.args(["autoremove", "-y", "--"]);
            }
            RemovalMode::Purge => {
                cmd.args(["purge", "--auto-remove", "-y", "--"]);
            }
        }
        for pkg in packages {
            cmd.arg(pkg);
        }
        cmd
    }

    fn describe_remove_command(&self, packages: &[String], mode: RemovalMode) -> String {
        let sub = match mode {
            RemovalMode::Standard => "remove -y",
            RemovalMode::CleanDeps => "autoremove -y",
            RemovalMode::Purge => "purge --auto-remove -y",
        };
        format!("sudo apt-get {sub} -- {}", packages.join(" "))
    }

    fn describe_reinstall_command(&self, packages: &[String]) -> String {
        format!("sudo apt-get install -- {}", packages.join(" "))
    }
}

fn query_auto_installed() -> HashSet<String> {
    let Ok(output) = Command::new("apt-mark").arg("showauto").output() else {
        return HashSet::new();
    };
    if !output.status.success() {
        return HashSet::new();
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect()
}
