pub mod apt;
pub mod dnf;
pub mod flatpak;
pub mod pacman;

use std::env;
use std::path::Path;
use std::process::Command;

#[derive(Clone, Debug)]
pub struct Package {
    pub name: String,
    pub version: String,
    pub id: String,
}

#[derive(Clone, Debug, Default)]
pub struct PackageDetails {
    pub fields: Vec<(String, String)>,
    pub description: Option<String>,
}

#[derive(Clone, Debug)]
pub enum SimulationResult {
    /// Dry-run passed; lists all packages that will be removed (including cascading deps).
    Verified {
        total_packages: Vec<String>,
        extra_deps: Vec<String>,
    },
    /// Dry-run failed due to dependency conflicts, locks, or errors.
    Blocked { reason: String },
    /// Manager does not support fast non-privileged dry-run simulation.
    NotSupported,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ManagerKind {
    Pacman,
    Dnf,
    Apt,
    Flatpak,
}

impl ManagerKind {
    pub fn build(self) -> Box<dyn PackageManager> {
        match self {
            ManagerKind::Pacman => Box::new(pacman::Pacman),
            ManagerKind::Dnf => Box::new(dnf::Dnf),
            ManagerKind::Apt => Box::new(apt::Apt),
            ManagerKind::Flatpak => Box::new(flatpak::Flatpak),
        }
    }
}

pub trait PackageManager {
    fn kind(&self) -> ManagerKind;
    fn name(&self) -> &'static str;
    fn requires_sudo(&self) -> bool;
    fn list_packages(&self) -> anyhow::Result<Vec<Package>>;
    fn package_info(&self, id: &str) -> anyhow::Result<PackageDetails>;
    fn simulate_remove(&self, packages: &[String]) -> SimulationResult;
    fn pre_remove_check(&self) -> Option<String> {
        None
    }
    fn build_remove_command(&self, packages: &[String]) -> Command;
    fn describe_remove_command(&self, packages: &[String]) -> String;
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

pub fn detect_available_managers() -> Vec<Box<dyn PackageManager>> {
    let mut managers: Vec<Box<dyn PackageManager>> = Vec::new();

    if command_exists("pacman") {
        managers.push(Box::new(pacman::Pacman));
    }
    if command_exists("dnf") {
        managers.push(Box::new(dnf::Dnf));
    }
    if command_exists("apt-get") && command_exists("dpkg-query") {
        managers.push(Box::new(apt::Apt));
    }
    if command_exists("flatpak") {
        managers.push(Box::new(flatpak::Flatpak));
    }

    managers
}

pub fn sort_packages(packages: &mut [Package]) {
    packages.sort_by(|a, b| {
        a.name
            .to_ascii_lowercase()
            .cmp(&b.name.to_ascii_lowercase())
            .then_with(|| a.id.cmp(&b.id))
    });
}
