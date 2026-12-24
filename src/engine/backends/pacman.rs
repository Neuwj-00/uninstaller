use super::{parse_human_size, sort_packages_default, PackageBackend};
use crate::engine::models::{
    BackendKind, InstallReason, Package, RemovalMode, RiskInfo, SimulationResult,
};
use crate::engine::safety::classify_risk;
use anyhow::{bail, Context, Result};
use std::collections::HashSet;
use std::path::Path;
use std::process::Command;
use std::thread;

pub struct PacmanBackend;

impl PackageBackend for PacmanBackend {
    fn kind(&self) -> BackendKind {
        BackendKind::Pacman
    }

    fn name(&self) -> &'static str {
        "Pacman"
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
        RemovalMode::Purge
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
        // Run bulk metadata (-Qi), orphans (-Qtdq), and foreign/AUR (-Qmq) in parallel.
        let (qi_res, orphans, foreign) = thread::scope(|s| {
            let h_qi = s.spawn(|| {
                Command::new("pacman")
                    .env("LC_ALL", "C")
                    .arg("-Qi")
                    .output()
                    .context("Failed to execute pacman -Qi")
            });
            let h_orphans = s.spawn(|| query_name_set(&["-Qtdq"]));
            let h_foreign = s.spawn(|| query_name_set(&["-Qmq"]));

            let qi = h_qi.join().expect("pacman -Qi thread panicked");
            let orphans = h_orphans.join().unwrap_or_default();
            let foreign = h_foreign.join().unwrap_or_default();
            (qi, orphans, foreign)
        });

        let output = qi_res?;
        if !output.status.success() {
            let err = String::from_utf8_lossy(&output.stderr);
            bail!("pacman -Qi failed: {}", err.trim());
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        let mut packages = parse_pacman_qi(&stdout, &orphans, &foreign);
        sort_packages_default(&mut packages);
        Ok(packages)
    }

    fn simulate_remove(&self, packages: &[String], mode: RemovalMode) -> SimulationResult {
        // Note: pacman forbids combining `-n` (--nosave) with `--print`.
        let flag = match mode {
            RemovalMode::Standard => "-R",
            RemovalMode::CleanDeps | RemovalMode::Purge => "-Rs",
        };

        let mut cmd = Command::new("pacman");
        cmd.env("LC_ALL", "C")
            .args([flag, "--print", "--print-format", "%n", "--"]);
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

    fn build_remove_command(&self, packages: &[String], mode: RemovalMode) -> Command {
        let flag = match mode {
            RemovalMode::Standard => "-R",
            RemovalMode::CleanDeps => "-Rs",
            RemovalMode::Purge => "-Rns",
        };
        let mut cmd = Command::new("sudo");
        cmd.args(["pacman", flag, "--noconfirm", "--"]);
        for pkg in packages {
            cmd.arg(pkg);
        }
        cmd
    }

    fn describe_remove_command(&self, packages: &[String], mode: RemovalMode) -> String {
        let flag = match mode {
            RemovalMode::Standard => "-R",
            RemovalMode::CleanDeps => "-Rs",
            RemovalMode::Purge => "-Rns",
        };
        format!("sudo pacman {flag} --noconfirm -- {}", packages.join(" "))
    }

    fn describe_reinstall_command(&self, packages: &[String]) -> String {
        format!("sudo pacman -S -- {}", packages.join(" "))
    }
}

fn query_name_set(args: &[&str]) -> HashSet<String> {
    let Ok(output) = Command::new("pacman").args(args).output() else {
        return HashSet::new();
    };
    if !output.status.success() {
        // pacman -Qtdq / -Qmq exits 1 when the set is empty
        return HashSet::new();
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect()
}

fn parse_pacman_qi(
    stdout: &str,
    orphans: &HashSet<String>,
    foreign: &HashSet<String>,
) -> Vec<Package> {
    let mut packages = Vec::new();

    let mut name = String::new();
    let mut version = String::new();
    let mut description: Option<String> = None;
    let mut repo: Option<String> = None;
    let mut architecture: Option<String> = None;
    let mut licenses: Option<String> = None;
    let mut url: Option<String> = None;
    let mut install_date: Option<String> = None;
    let mut size_bytes = 0u64;
    let mut install_reason = InstallReason::Unknown;
    let mut depends_on: Vec<String> = Vec::new();
    let mut required_by: Vec<String> = Vec::new();
    let mut optional_for: Vec<String> = Vec::new();
    let mut active_field = String::new();

    let flush = |packages: &mut Vec<Package>,
                 name: &mut String,
                 version: &mut String,
                 description: &mut Option<String>,
                 repo: &mut Option<String>,
                 architecture: &mut Option<String>,
                 licenses: &mut Option<String>,
                 url: &mut Option<String>,
                 install_date: &mut Option<String>,
                 size_bytes: &mut u64,
                 install_reason: &mut InstallReason,
                 depends_on: &mut Vec<String>,
                 required_by: &mut Vec<String>,
                 optional_for: &mut Vec<String>| {
        if name.is_empty() {
            return;
        }
        let pkg_name = std::mem::take(name);
        let is_orphan = orphans.contains(&pkg_name);
        let is_foreign = foreign.contains(&pkg_name);
        let risk: RiskInfo = classify_risk(&pkg_name, BackendKind::Pacman);
        let mut pkg_repo = repo.take();
        if pkg_repo.is_none() && is_foreign {
            pkg_repo = Some("AUR / Foreign".to_string());
        }

        packages.push(Package {
            id: pkg_name.clone(),
            name: pkg_name,
            version: if version.is_empty() {
                "-".to_string()
            } else {
                std::mem::take(version)
            },
            size_bytes: *size_bytes,
            description: description.take(),
            repo: pkg_repo,
            architecture: architecture.take(),
            licenses: licenses.take(),
            url: url.take(),
            install_date: install_date.take(),
            install_reason: *install_reason,
            is_orphan,
            is_foreign,
            depends_on: std::mem::take(depends_on),
            required_by: std::mem::take(required_by),
            optional_for: std::mem::take(optional_for),
            risk,
        });

        *size_bytes = 0;
        *install_reason = InstallReason::Unknown;
    };

    for line in stdout.lines() {
        if line.trim().is_empty() {
            flush(
                &mut packages,
                &mut name,
                &mut version,
                &mut description,
                &mut repo,
                &mut architecture,
                &mut licenses,
                &mut url,
                &mut install_date,
                &mut size_bytes,
                &mut install_reason,
                &mut depends_on,
                &mut required_by,
                &mut optional_for,
            );
            active_field.clear();
            continue;
        }

        // Multi-line continuation indented with spaces
        if line.starts_with("  ") || line.starts_with('\t') {
            let cont = line.trim();
            if cont.is_empty() || cont == "None" {
                continue;
            }
            match active_field.as_str() {
                "Description" => {
                    if let Some(d) = description.as_mut() {
                        d.push(' ');
                        d.push_str(cont);
                    }
                }
                "Depends On" => depends_on.extend(split_pkg_list(cont)),
                "Required By" => required_by.extend(split_pkg_list(cont)),
                "Optional For" => optional_for.extend(split_pkg_list(cont)),
                _ => {}
            }
            continue;
        }

        if let Some((raw_key, raw_val)) = line.split_once(':') {
            let key = raw_key.trim();
            let val = raw_val.trim();
            active_field.clear();
            active_field.push_str(key);

            if val.is_empty() || val == "None" {
                continue;
            }

            match key {
                "Name" => name = val.to_string(),
                "Version" => version = val.to_string(),
                "Description" => description = Some(val.to_string()),
                "Installed From" => repo = Some(val.to_string()),
                "Architecture" => architecture = Some(val.to_string()),
                "Licenses" => licenses = Some(val.to_string()),
                "URL" => url = Some(val.to_string()),
                "Install Date" => install_date = Some(val.to_string()),
                "Installed Size" => size_bytes = parse_human_size(val),
                "Install Reason" => {
                    if val.starts_with("Explicit") {
                        install_reason = InstallReason::Explicit;
                    } else if val.contains("dependency") {
                        install_reason = InstallReason::Dependency;
                    }
                }
                "Depends On" => depends_on.extend(split_pkg_list(val)),
                "Required By" => required_by.extend(split_pkg_list(val)),
                "Optional For" => optional_for.extend(split_pkg_list(val)),
                _ => {}
            }
        }
    }

    flush(
        &mut packages,
        &mut name,
        &mut version,
        &mut description,
        &mut repo,
        &mut architecture,
        &mut licenses,
        &mut url,
        &mut install_date,
        &mut size_bytes,
        &mut install_reason,
        &mut depends_on,
        &mut required_by,
        &mut optional_for,
    );

    packages
}

fn split_pkg_list(val: &str) -> Vec<String> {
    val.split_whitespace()
        .filter(|s| *s != "None")
        .map(|s| s.to_string())
        .collect()
}
