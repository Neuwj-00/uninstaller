use crate::engine::backends::PackageBackend;
use crate::engine::leftovers::scan_leftovers;
use crate::engine::models::{Package, RemovalMode, RemovalPlan, RiskLevel, SimulationResult};
use crate::engine::safety::{classify_risk, validate_package_ids};
use std::collections::{HashMap, HashSet};

/// Builds a complete, verified `RemovalPlan` (read-only: performs no mutations).
/// Can be called synchronously from any background thread by TUI, GUI, or CLI frontends.
pub fn build_removal_plan(
    backend: &dyn PackageBackend,
    target_ids: &[String],
    mode: RemovalMode,
    catalog: &[Package],
) -> RemovalPlan {
    let by_id: HashMap<&str, &Package> = catalog.iter().map(|p| (p.id.as_str(), p)).collect();
    let by_name: HashMap<&str, &Package> = catalog.iter().map(|p| (p.name.as_str(), p)).collect();

    let target_names: Vec<String> = target_ids
        .iter()
        .map(|id| {
            by_id
                .get(id.as_str())
                .map(|p| p.name.clone())
                .unwrap_or_else(|| id.clone())
        })
        .collect();

    let direct_bytes: u64 = target_ids
        .iter()
        .filter_map(|id| by_id.get(id.as_str()))
        .map(|p| p.size_bytes)
        .sum();

    let command_preview = backend.describe_remove_command(target_ids, mode);
    let reinstall_command = backend.describe_reinstall_command(target_ids);

    // 1. Validate package identifiers
    if let Err(bad) = validate_package_ids(target_ids) {
        return RemovalPlan {
            backend: backend.kind(),
            mode,
            target_ids: target_ids.to_vec(),
            target_names,
            command_preview,
            reinstall_command,
            pre_check_error: Some(format!("Invalid package identifier(s): {}", bad.join(", "))),
            simulation: SimulationResult::NotSupported,
            direct_bytes,
            total_reclaimed_bytes: direct_bytes,
            critical_packages: Vec::new(),
            leftovers: Vec::new(),
        };
    }

    // 2. Backend pre-condition check (e.g. Pacman db.lck)
    if let Some(err) = backend.pre_remove_check() {
        return RemovalPlan {
            backend: backend.kind(),
            mode,
            target_ids: target_ids.to_vec(),
            target_names,
            command_preview,
            reinstall_command,
            pre_check_error: Some(err),
            simulation: SimulationResult::NotSupported,
            direct_bytes,
            total_reclaimed_bytes: direct_bytes,
            critical_packages: Vec::new(),
            leftovers: Vec::new(),
        };
    }

    // 3. Dry-run dependency simulation
    let simulation = backend.simulate_remove(target_ids, mode);

    // 4. Compute exact total reclaimed size & audit critical packages across ALL affected packages
    let mut total_reclaimed_bytes = direct_bytes;
    let mut critical_seen: HashSet<String> = HashSet::new();
    let mut critical_packages: Vec<(String, &'static str)> = Vec::new();

    let mut check_risk = |pkg_name: &str| {
        let risk = classify_risk(pkg_name, backend.kind());
        if risk.level == RiskLevel::Critical && critical_seen.insert(pkg_name.to_string()) {
            critical_packages.push((
                pkg_name.to_string(),
                risk.reason.unwrap_or("Core system package"),
            ));
        }
    };

    for name in &target_names {
        check_risk(name);
    }

    if let SimulationResult::Verified {
        total_packages,
        extra_deps,
    } = &simulation
    {
        let mut sum = 0u64;
        for pkg_name in total_packages {
            if let Some(p) = by_id
                .get(pkg_name.as_str())
                .or_else(|| by_name.get(pkg_name.as_str()))
            {
                sum = sum.saturating_add(p.size_bytes);
            }
            check_risk(pkg_name);
        }
        if sum > 0 {
            total_reclaimed_bytes = sum;
        }
        for dep in extra_deps {
            check_risk(dep);
        }
    }

    // 5. Scan user directories for leftover configs/caches/data
    let leftovers = scan_leftovers(backend.kind(), target_ids);

    RemovalPlan {
        backend: backend.kind(),
        mode,
        target_ids: target_ids.to_vec(),
        target_names,
        command_preview,
        reinstall_command,
        pre_check_error: None,
        simulation,
        direct_bytes,
        total_reclaimed_bytes,
        critical_packages,
        leftovers,
    }
}
