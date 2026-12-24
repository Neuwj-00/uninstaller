use ratatui::layout::Rect;
use ratatui::widgets::ListState;
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};
use uninstaller::engine::models::{
    BackendDescriptor, BackendKind, ExecutionPhase, ExecutionSummary, FilterPreset, HistoryEntry,
    Package, RemovalMode, RemovalPlan, SortField,
};
use uninstaller::engine::search::{MatchKind, SearchIndexEntry, SearchMatch};
use uninstaller::engine::UninstallerEngine;

pub const MAX_LOG_LINES: usize = 5000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ScreenMode {
    Normal,
    Search,
    Confirm,
    Executing,
    Done,
    History,
    Help,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum InspectorTab {
    Overview,
    Dependencies,
}

impl InspectorTab {
    pub fn toggle(self) -> Self {
        match self {
            InspectorTab::Overview => InspectorTab::Dependencies,
            InspectorTab::Dependencies => InspectorTab::Overview,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ToastKind {
    Info,
    Success,
    Warning,
    Error,
}

#[derive(Clone, Debug)]
pub struct Toast {
    pub text: String,
    pub kind: ToastKind,
    pub set_at: Instant,
}

pub struct BackendCache {
    pub packages: Vec<Package>,
    pub search_index: Vec<SearchIndexEntry>,
    pub total_bytes: u64,
    pub max_pkg_bytes: u64,
    pub explicit_count: usize,
    pub orphan_count: usize,
    pub foreign_count: usize,
    pub risky_count: usize,
    pub loaded: bool,
}

impl BackendCache {
    pub fn empty() -> Self {
        Self {
            packages: Vec::new(),
            search_index: Vec::new(),
            total_bytes: 0,
            max_pkg_bytes: 0,
            explicit_count: 0,
            orphan_count: 0,
            foreign_count: 0,
            risky_count: 0,
            loaded: false,
        }
    }

    pub fn from_packages(engine: &UninstallerEngine, packages: Vec<Package>) -> Self {
        let search_index = engine.build_search_index(&packages);
        let total_bytes: u64 = packages.iter().map(|p| p.size_bytes).sum();
        let max_pkg_bytes: u64 = packages.iter().map(|p| p.size_bytes).max().unwrap_or(0);
        let explicit_count = packages
            .iter()
            .filter(|p| {
                p.install_reason == uninstaller::engine::models::InstallReason::Explicit
            })
            .count();
        let orphan_count = packages.iter().filter(|p| p.is_orphan).count();
        let foreign_count = packages.iter().filter(|p| p.is_foreign).count();
        let risky_count = packages
            .iter()
            .filter(|p| p.risk.level != uninstaller::engine::models::RiskLevel::Normal)
            .count();

        Self {
            packages,
            search_index,
            total_bytes,
            max_pkg_bytes,
            explicit_count,
            orphan_count,
            foreign_count,
            risky_count,
            loaded: true,
        }
    }
}

pub struct ConfirmView {
    pub mode: RemovalMode,
    pub available_modes: Vec<RemovalMode>,
    pub loading_plan: bool,
    pub plan: Option<RemovalPlan>,
    pub leftover_cursor: usize,
    pub typed_confirm: String,
}

impl Default for ConfirmView {
    fn default() -> Self {
        Self {
            mode: RemovalMode::Purge,
            available_modes: vec![RemovalMode::Standard],
            loading_plan: false,
            plan: None,
            leftover_cursor: 0,
            typed_confirm: String::new(),
        }
    }
}

pub struct ExecView {
    pub command: String,
    pub package_count: usize,
    pub phase: ExecutionPhase,
    pub logs: VecDeque<String>,
    pub last_ephemeral: bool,
    pub scroll: u16,
    pub auto_scroll: bool,
    pub started_at: Option<Instant>,
    pub summary: Option<ExecutionSummary>,
    pub interrupt_armed_at: Option<Instant>,
}

impl Default for ExecView {
    fn default() -> Self {
        Self {
            command: String::new(),
            package_count: 0,
            phase: ExecutionPhase::RemovingPackages,
            logs: VecDeque::new(),
            last_ephemeral: false,
            scroll: 0,
            auto_scroll: true,
            started_at: None,
            summary: None,
            interrupt_armed_at: None,
        }
    }
}

impl ExecView {
    pub fn push_line(&mut self, line: String, overwrite_last: bool) {
        if overwrite_last {
            if self.last_ephemeral && !self.logs.is_empty() {
                if let Some(last) = self.logs.back_mut() {
                    *last = line;
                }
                return;
            }
            self.logs.push_back(line);
            self.last_ephemeral = true;
        } else if self.last_ephemeral && !self.logs.is_empty() {
            if let Some(last) = self.logs.back_mut() {
                *last = line;
            }
            self.last_ephemeral = false;
        } else {
            self.logs.push_back(line);
        }

        while self.logs.len() > MAX_LOG_LINES {
            self.logs.pop_front();
        }
    }
}

pub struct UiState {
    pub engine: UninstallerEngine,
    pub active_backend_idx: usize,
    pub caches: HashMap<BackendKind, BackendCache>,
    pub loading_packages: bool,
    pub load_gen: u64,
    pub plan_gen: u64,
    pub list_error: Option<String>,

    // Filtering, sorting, selection
    pub screen: ScreenMode,
    pub search_query: String,
    pub filter_preset: FilterPreset,
    pub sort_field: SortField,
    pub sort_desc: bool,
    pub matches: Vec<SearchMatch>,
    pub fuzzy_count: usize,
    pub desc_count: usize,
    pub list_state: ListState,
    pub queued_ids: Vec<String>,
    pub inspector_tab: InspectorTab,

    // Modals
    pub confirm: ConfirmView,
    pub exec: ExecView,
    pub history_entries: Vec<HistoryEntry>,
    pub history_scroll: u16,

    // Feedback & hit-testing rects
    pub tick: usize,
    pub toast: Option<Toast>,
    pub list_area: Rect,
    pub tab_areas: Vec<(usize, Rect)>,
    pub preset_areas: Vec<(FilterPreset, Rect)>,
}

impl UiState {
    pub fn new(engine: UninstallerEngine) -> Self {
        let mut caches = HashMap::new();
        for desc in engine.backends() {
            caches.insert(desc.kind, BackendCache::empty());
        }
        let no_backends = engine.backends().is_empty();

        Self {
            engine,
            active_backend_idx: 0,
            caches,
            loading_packages: false,
            load_gen: 0,
            plan_gen: 0,
            list_error: if no_backends {
                Some(
                    "No supported package manager detected (pacman, dnf, apt, flatpak).".to_string(),
                )
            } else {
                None
            },
            screen: ScreenMode::Normal,
            search_query: String::new(),
            filter_preset: FilterPreset::All,
            sort_field: SortField::Size,
            sort_desc: true,
            matches: Vec::new(),
            fuzzy_count: 0,
            desc_count: 0,
            list_state: ListState::default(),
            queued_ids: Vec::new(),
            inspector_tab: InspectorTab::Overview,
            confirm: ConfirmView::default(),
            exec: ExecView::default(),
            history_entries: Vec::new(),
            history_scroll: 0,
            tick: 0,
            toast: None,
            list_area: Rect::default(),
            tab_areas: Vec::new(),
            preset_areas: Vec::new(),
        }
    }

    pub fn active_backend(&self) -> Option<&BackendDescriptor> {
        self.engine.backends().get(self.active_backend_idx)
    }

    pub fn active_kind(&self) -> Option<BackendKind> {
        self.active_backend().map(|d| d.kind)
    }

    pub fn active_cache(&self) -> Option<&BackendCache> {
        let kind = self.active_kind()?;
        self.caches.get(&kind)
    }

    pub fn active_packages(&self) -> &[Package] {
        self.active_cache()
            .map(|c| c.packages.as_slice())
            .unwrap_or(&[])
    }

    pub fn is_active_loaded(&self) -> bool {
        self.active_cache().map(|c| c.loaded).unwrap_or(false)
    }

    pub fn switch_backend(&mut self, idx: usize) -> bool {
        if idx >= self.engine.backends().len() || idx == self.active_backend_idx {
            return false;
        }
        self.active_backend_idx = idx;
        self.queued_ids.clear();
        self.search_query.clear();
        self.filter_preset = FilterPreset::All;
        self.list_error = None;
        self.recompute_view();

        let needs_load = !self.is_active_loaded();
        if let Some(desc) = self.active_backend() {
            let name = desc.name;
            if needs_load {
                self.set_toast(format!("Loading {name} packages..."), ToastKind::Info);
            } else {
                let count = self.active_packages().len();
                self.set_toast(
                    format!("Switched to {name} ({count} packages)"),
                    ToastKind::Info,
                );
            }
        }
        needs_load
    }

    pub fn next_backend(&mut self) -> bool {
        let len = self.engine.backends().len();
        if len > 1 {
            self.switch_backend((self.active_backend_idx + 1) % len)
        } else {
            false
        }
    }

    pub fn prev_backend(&mut self) -> bool {
        let len = self.engine.backends().len();
        if len > 1 {
            let prev = if self.active_backend_idx == 0 {
                len - 1
            } else {
                self.active_backend_idx - 1
            };
            self.switch_backend(prev)
        } else {
            false
        }
    }

    pub fn apply_loaded_packages(
        &mut self,
        kind: BackendKind,
        generation: u64,
        result: Result<Vec<Package>, String>,
    ) {
        if generation != self.load_gen {
            return;
        }
        self.loading_packages = false;

        match result {
            Ok(pkgs) => {
                let count = pkgs.len();
                let cache = BackendCache::from_packages(&self.engine, pkgs);
                self.caches.insert(kind, cache);

                if self.active_kind() == Some(kind) {
                    self.list_error = None;
                    let valid_ids: Vec<String> = self
                        .active_packages()
                        .iter()
                        .map(|p| p.id.clone())
                        .collect();
                    self.queued_ids
                        .retain(|id| valid_ids.iter().any(|v| v == id));
                    self.recompute_view();
                    self.set_toast(format!("Loaded {count} packages"), ToastKind::Success);
                }
            }
            Err(err) => {
                if self.active_kind() == Some(kind) {
                    self.list_error = Some(format!("Failed to list packages: {err}"));
                    self.matches.clear();
                    self.list_state.select(None);
                    self.set_toast("Failed to load packages", ToastKind::Error);
                }
            }
        }
    }

    pub fn recompute_view(&mut self) {
        let prev_id = self.highlighted_package().map(|p| p.id.clone());

        let matches = match self.active_cache() {
            Some(cache) => self.engine.query(
                &cache.packages,
                &cache.search_index,
                &self.search_query,
                self.filter_preset,
                &self.queued_ids,
                self.sort_field,
                self.sort_desc,
            ),
            None => Vec::new(),
        };

        self.fuzzy_count = matches
            .iter()
            .filter(|m| matches!(m.kind, MatchKind::Fuzzy | MatchKind::Subsequence))
            .count();
        self.desc_count = matches
            .iter()
            .filter(|m| m.kind == MatchKind::Description)
            .count();
        self.matches = matches;

        if self.matches.is_empty() {
            self.list_state.select(None);
        } else if let Some(target_id) = prev_id {
            if let Some(cache) = self.active_cache() {
                if let Some(pos) = self
                    .matches
                    .iter()
                    .position(|m| cache.packages[m.pkg_idx].id == target_id)
                {
                    self.list_state.select(Some(pos));
                } else {
                    self.list_state.select(Some(0));
                }
            }
        } else {
            self.list_state.select(Some(0));
        }
    }

    pub fn highlighted_package(&self) -> Option<&Package> {
        let pos = self.list_state.selected()?;
        let m = self.matches.get(pos)?;
        let cache = self.active_cache()?;
        cache.packages.get(m.pkg_idx)
    }

    pub fn move_by(&mut self, delta: isize) {
        let len = self.matches.len();
        if len == 0 {
            self.list_state.select(None);
            return;
        }
        let current = self.list_state.selected().unwrap_or(0).min(len - 1) as isize;
        let next = if delta == 1 {
            (current + 1) % (len as isize)
        } else if delta == -1 {
            (current - 1 + len as isize) % (len as isize)
        } else {
            (current + delta).clamp(0, (len - 1) as isize)
        };
        self.list_state.select(Some(next as usize));
    }

    pub fn select_first(&mut self) {
        if self.matches.is_empty() {
            self.list_state.select(None);
        } else {
            self.list_state.select(Some(0));
        }
    }

    pub fn select_last(&mut self) {
        if self.matches.is_empty() {
            self.list_state.select(None);
        } else {
            self.list_state.select(Some(self.matches.len() - 1));
        }
    }

    pub fn select_row(&mut self, visible_row: usize) {
        let target = self.list_state.offset() + visible_row;
        if target < self.matches.len() {
            self.list_state.select(Some(target));
        }
    }

    pub fn toggle_current_queue(&mut self) {
        let Some(pkg) = self.highlighted_package() else {
            return;
        };
        let id = pkg.id.clone();
        if let Some(pos) = self.queued_ids.iter().position(|x| x == &id) {
            self.queued_ids.remove(pos);
        } else {
            self.queued_ids.push(id);
        }
        if self.filter_preset == FilterPreset::Queued {
            self.recompute_view();
        }
    }

    pub fn toggle_queue_all_visible(&mut self) {
        let Some(cache) = self.active_cache() else {
            return;
        };
        if self.matches.is_empty() {
            return;
        }
        let visible_ids: Vec<String> = self
            .matches
            .iter()
            .map(|m| cache.packages[m.pkg_idx].id.clone())
            .collect();
        let all_selected = visible_ids.iter().all(|id| self.queued_ids.contains(id));

        if all_selected {
            self.queued_ids.retain(|id| !visible_ids.contains(id));
            self.set_toast("Unmarked visible packages", ToastKind::Info);
        } else {
            let mut added = 0usize;
            for id in visible_ids {
                if !self.queued_ids.contains(&id) {
                    self.queued_ids.push(id);
                    added += 1;
                }
            }
            self.set_toast(format!("Queued {added} visible package(s)"), ToastKind::Info);
        }
        if self.filter_preset == FilterPreset::Queued {
            self.recompute_view();
        }
    }

    pub fn clear_queue(&mut self) {
        if !self.queued_ids.is_empty() {
            self.queued_ids.clear();
            if self.filter_preset == FilterPreset::Queued {
                self.recompute_view();
            }
            self.set_toast("Cleared removal queue", ToastKind::Info);
        }
    }

    pub fn queued_packages(&self) -> Vec<&Package> {
        let Some(cache) = self.active_cache() else {
            return Vec::new();
        };
        self.queued_ids
            .iter()
            .filter_map(|id| cache.packages.iter().find(|p| &p.id == id))
            .collect()
    }

    pub fn queued_direct_bytes(&self) -> u64 {
        self.queued_packages().iter().map(|p| p.size_bytes).sum()
    }

    pub fn cycle_sort(&mut self) {
        self.sort_field = self.sort_field.next();
        self.sort_desc = matches!(self.sort_field, SortField::Size | SortField::Risk);
        self.recompute_view();
        self.set_toast(
            format!(
                "Sorted by {} {}",
                self.sort_field.label(),
                if self.sort_desc { "↓" } else { "↑" }
            ),
            ToastKind::Info,
        );
    }

    pub fn set_preset(&mut self, preset: FilterPreset) {
        self.filter_preset = preset;
        self.recompute_view();
    }

    pub fn open_confirm(&mut self) -> bool {
        let Some(desc) = self.active_backend().cloned() else {
            return false;
        };
        self.confirm = ConfirmView {
            mode: desc.default_mode,
            available_modes: desc.supported_modes,
            loading_plan: true,
            plan: None,
            leftover_cursor: 0,
            typed_confirm: String::new(),
        };
        self.plan_gen = self.plan_gen.wrapping_add(1);
        self.screen = ScreenMode::Confirm;
        true
    }

    pub fn shift_confirm_mode(&mut self, delta: isize) -> bool {
        let len = self.confirm.available_modes.len();
        if len <= 1 {
            return false;
        }
        let cur = self
            .confirm
            .available_modes
            .iter()
            .position(|&m| m == self.confirm.mode)
            .unwrap_or(0) as isize;
        let next = ((cur + delta).rem_euclid(len as isize)) as usize;
        self.confirm.mode = self.confirm.available_modes[next];
        self.confirm.loading_plan = true;
        self.confirm.plan = None;
        self.confirm.leftover_cursor = 0;
        self.confirm.typed_confirm.clear();
        self.plan_gen = self.plan_gen.wrapping_add(1);
        true
    }

    pub fn can_execute_confirm(&self) -> bool {
        if self.confirm.loading_plan {
            return false;
        }
        let Some(plan) = &self.confirm.plan else {
            return false;
        };
        if plan.is_blocked() {
            return false;
        }
        if plan.has_critical() {
            return self.confirm.typed_confirm.trim().eq_ignore_ascii_case("YES");
        }
        true
    }

    pub fn set_toast(&mut self, text: impl Into<String>, kind: ToastKind) {
        self.toast = Some(Toast {
            text: text.into(),
            kind,
            set_at: Instant::now(),
        });
    }

    pub fn clear_expired_timers(&mut self) {
        if let Some(t) = &self.toast {
            if t.set_at.elapsed() >= Duration::from_secs(5) {
                self.toast = None;
            }
        }
        if let Some(armed) = self.exec.interrupt_armed_at {
            if armed.elapsed() >= Duration::from_secs(3) {
                self.exec.interrupt_armed_at = None;
            }
        }
    }
}
