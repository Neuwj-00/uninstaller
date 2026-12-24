//! Core UI-independent Uninstaller Engine.
//!
//! This module has ZERO dependency on any terminal or GUI framework (`ratatui`, `crossterm`, etc.),
//! allowing TUI, GUI (GTK4, egui, Iced, Tauri, Slint), or CLI frontends to bind directly to it.

pub mod backends;
pub mod executor;
pub mod history;
pub mod leftovers;
pub mod models;
pub mod planner;
pub mod safety;
pub mod search;

use anyhow::Result;
use backends::{build_backend, detect_available_backends, PackageBackend};
use executor::{spawn_execution, CancelHandle};
use models::{
    AuthRequirement, BackendDescriptor, BackendKind, ExecutionEvent, FilterPreset, HistoryEntry,
    Package, RemovalMode, RemovalPlan, SortField,
};
use search::{build_index, query_packages, SearchIndexEntry, SearchMatch};
use std::process::{Command, Stdio};
use std::sync::mpsc;

/// Main entry point for any frontend (TUI, GUI, CLI) to interact with package backends,
/// search indexing, safety planning, leftover cleanup, history, and streaming execution.
#[derive(Clone)]
pub struct UninstallerEngine {
    descriptors: Vec<BackendDescriptor>,
}

impl UninstallerEngine {
    pub fn detect() -> Self {
        let backends = detect_available_backends();
        let descriptors = backends.iter().map(|b| b.descriptor()).collect();
        Self { descriptors }
    }

    pub fn backends(&self) -> &[BackendDescriptor] {
        &self.descriptors
    }

    pub fn backend_descriptor(&self, kind: BackendKind) -> Option<&BackendDescriptor> {
        self.descriptors.iter().find(|d| d.kind == kind)
    }

    pub fn load_packages(&self, kind: BackendKind) -> Result<Vec<Package>> {
        let backend: Box<dyn PackageBackend> = build_backend(kind);
        backend.list_packages()
    }

    pub fn build_search_index(&self, packages: &[Package]) -> Vec<SearchIndexEntry> {
        build_index(packages)
    }

    pub fn query(
        &self,
        packages: &[Package],
        index: &[SearchIndexEntry],
        raw_query: &str,
        preset: FilterPreset,
        queued_ids: &[String],
        sort_field: SortField,
        sort_desc: bool,
    ) -> Vec<SearchMatch> {
        query_packages(
            packages, index, raw_query, preset, queued_ids, sort_field, sort_desc,
        )
    }

    pub fn plan_removal(
        &self,
        kind: BackendKind,
        target_ids: &[String],
        mode: RemovalMode,
        catalog: &[Package],
    ) -> RemovalPlan {
        let backend = build_backend(kind);
        planner::build_removal_plan(backend.as_ref(), target_ids, mode, catalog)
    }

    pub fn execute_plan(
        &self,
        plan: RemovalPlan,
    ) -> (mpsc::Receiver<ExecutionEvent>, CancelHandle) {
        spawn_execution(plan)
    }

    pub fn check_auth_requirement(&self, kind: BackendKind) -> AuthRequirement {
        let backend = build_backend(kind);
        if !backend.requires_sudo() || is_running_as_root() {
            return AuthRequirement::None;
        }
        let cached = Command::new("sudo")
            .args(["-n", "true"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if cached {
            AuthRequirement::Cached
        } else {
            AuthRequirement::Required
        }
    }

    pub fn load_history(&self, limit: usize) -> Vec<HistoryEntry> {
        history::load_history(limit)
    }
}

fn is_running_as_root() -> bool {
    Command::new("id")
        .arg("-u")
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim() == "0")
        .unwrap_or(false)
}
