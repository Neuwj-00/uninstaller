use std::path::PathBuf;
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum BackendKind {
    Pacman,
    Dnf,
    Apt,
    Flatpak,
}

impl BackendKind {
    pub fn as_str(self) -> &'static str {
        match self {
            BackendKind::Pacman => "Pacman",
            BackendKind::Dnf => "DNF",
            BackendKind::Apt => "APT",
            BackendKind::Flatpak => "Flatpak",
        }
    }
}

#[derive(Clone, Debug)]
pub struct BackendDescriptor {
    pub kind: BackendKind,
    pub name: &'static str,
    pub requires_sudo: bool,
    pub supported_modes: Vec<RemovalMode>,
    pub default_mode: RemovalMode,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum InstallReason {
    Explicit,
    Dependency,
    Unknown,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum RiskLevel {
    Normal,
    Caution,
    Critical,
}

#[derive(Clone, Debug)]
pub struct RiskInfo {
    pub level: RiskLevel,
    pub reason: Option<&'static str>,
}

impl Default for RiskInfo {
    fn default() -> Self {
        Self {
            level: RiskLevel::Normal,
            reason: None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Package {
    pub id: String,
    pub name: String,
    pub version: String,
    pub size_bytes: u64,
    pub description: Option<String>,
    pub repo: Option<String>,
    pub architecture: Option<String>,
    pub licenses: Option<String>,
    pub url: Option<String>,
    pub install_date: Option<String>,
    pub install_reason: InstallReason,
    pub is_orphan: bool,
    pub is_foreign: bool,
    pub depends_on: Vec<String>,
    pub required_by: Vec<String>,
    pub optional_for: Vec<String>,
    pub risk: RiskInfo,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RemovalMode {
    /// Remove only the target package(s) without touching unused dependencies or configs.
    Standard,
    /// Remove target package(s) plus unneeded dependencies (`-Rs`, `autoremove`).
    CleanDeps,
    /// Deep purge: remove target package(s), unneeded dependencies, and system config/data (`-Rns`, `purge --auto-remove`, `--delete-data`).
    Purge,
}

impl RemovalMode {
    pub fn label(self) -> &'static str {
        match self {
            RemovalMode::Standard => "Standard",
            RemovalMode::CleanDeps => "Clean + Deps",
            RemovalMode::Purge => "Deep Purge",
        }
    }

    pub fn short_desc(self) -> &'static str {
        match self {
            RemovalMode::Standard => "Remove package only",
            RemovalMode::CleanDeps => "Remove package + unused dependencies",
            RemovalMode::Purge => "Remove package + unused deps + system configs",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LeftoverKind {
    Config,
    Cache,
    Data,
    State,
    FlatpakData,
}

impl LeftoverKind {
    pub fn label(self) -> &'static str {
        match self {
            LeftoverKind::Config => "config",
            LeftoverKind::Cache => "cache",
            LeftoverKind::Data => "data",
            LeftoverKind::State => "state",
            LeftoverKind::FlatpakData => "app-data",
        }
    }
}

#[derive(Clone, Debug)]
pub struct LeftoverItem {
    pub path: PathBuf,
    pub size_bytes: u64,
    pub kind: LeftoverKind,
    pub package_name: String,
    pub selected: bool,
}

#[derive(Clone, Debug)]
pub enum SimulationResult {
    Verified {
        total_packages: Vec<String>,
        extra_deps: Vec<String>,
    },
    Blocked {
        reason: String,
    },
    NotSupported,
}

#[derive(Clone, Debug)]
pub struct RemovalPlan {
    pub backend: BackendKind,
    pub mode: RemovalMode,
    pub target_ids: Vec<String>,
    pub target_names: Vec<String>,
    pub command_preview: String,
    pub reinstall_command: String,
    pub pre_check_error: Option<String>,
    pub simulation: SimulationResult,
    pub direct_bytes: u64,
    pub total_reclaimed_bytes: u64,
    pub critical_packages: Vec<(String, &'static str)>,
    pub leftovers: Vec<LeftoverItem>,
}

impl RemovalPlan {
    pub fn has_critical(&self) -> bool {
        !self.critical_packages.is_empty()
    }

    pub fn is_blocked(&self) -> bool {
        self.pre_check_error.is_some()
            || matches!(self.simulation, SimulationResult::Blocked { .. })
    }

    pub fn selected_leftover_bytes(&self) -> u64 {
        self.leftovers
            .iter()
            .filter(|l| l.selected)
            .map(|l| l.size_bytes)
            .sum()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AuthRequirement {
    None,
    Cached,
    Required,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ExecutionPhase {
    RemovingPackages,
    CleaningLeftovers,
    RecordingHistory,
    Completed,
}

#[derive(Clone, Debug)]
pub enum ExecutionEvent {
    PhaseChanged(ExecutionPhase),
    OutputLine {
        text: String,
        overwrite_last: bool,
    },
    LeftoverCleaned {
        path: PathBuf,
        freed_bytes: u64,
        error: Option<String>,
    },
    Finished(ExecutionSummary),
}

#[derive(Clone, Debug)]
pub struct ExecutionSummary {
    pub success: bool,
    pub exit_code: Option<i32>,
    pub removed_count: usize,
    pub leftovers_removed: usize,
    pub freed_bytes: u64,
    pub elapsed: Duration,
    pub reinstall_command: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FilterPreset {
    All,
    Explicit,
    Orphans,
    Foreign,
    Risky,
    Queued,
}

impl FilterPreset {
    pub const ALL_PRESETS: [FilterPreset; 6] = [
        FilterPreset::All,
        FilterPreset::Explicit,
        FilterPreset::Orphans,
        FilterPreset::Foreign,
        FilterPreset::Risky,
        FilterPreset::Queued,
    ];

    pub fn label(self) -> &'static str {
        match self {
            FilterPreset::All => "All",
            FilterPreset::Explicit => "Explicit",
            FilterPreset::Orphans => "Orphans",
            FilterPreset::Foreign => "AUR/Foreign",
            FilterPreset::Risky => "System",
            FilterPreset::Queued => "Queued",
        }
    }

    pub fn next(self) -> Self {
        let idx = Self::ALL_PRESETS
            .iter()
            .position(|&p| p == self)
            .unwrap_or(0);
        Self::ALL_PRESETS[(idx + 1) % Self::ALL_PRESETS.len()]
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SortField {
    Name,
    Size,
    Risk,
}

impl SortField {
    pub fn label(self) -> &'static str {
        match self {
            SortField::Name => "Name",
            SortField::Size => "Size",
            SortField::Risk => "Risk",
        }
    }

    pub fn next(self) -> Self {
        match self {
            SortField::Size => SortField::Name,
            SortField::Name => SortField::Risk,
            SortField::Risk => SortField::Size,
        }
    }
}

#[derive(Clone, Debug)]
pub struct HistoryEntry {
    pub timestamp: String,
    pub backend: String,
    pub mode: String,
    pub freed_bytes: u64,
    pub packages: Vec<String>,
    pub reinstall_cmd: String,
}

pub fn format_bytes(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = 1024.0 * 1024.0;
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;

    let b = bytes as f64;
    if b >= GIB {
        format!("{:.2} GiB", b / GIB)
    } else if b >= MIB {
        format!("{:.1} MiB", b / MIB)
    } else if b >= KIB {
        format!("{:.0} KiB", b / KIB)
    } else if bytes == 0 {
        "-".to_string()
    } else {
        format!("{bytes} B")
    }
}
