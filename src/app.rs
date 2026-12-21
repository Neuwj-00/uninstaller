use crate::managers::{ManagerKind, Package, PackageDetails, PackageManager, SimulationResult};
use crate::safety::{classify_risk, validate_package_ids, RiskInfo, RiskLevel};
use crate::search::{search_packages, MatchKind, SearchIndexEntry, SearchMatch};
use ratatui::layout::Rect;
use ratatui::widgets::ListState;
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

pub const MAX_LOG_LINES: usize = 5000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum InputMode {
    Normal,
    Search,
    Confirm,
    Executing,
    Done,
    Help,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StatusKind {
    Info,
    Success,
    Warning,
    Error,
}

#[derive(Clone, Debug)]
pub struct StatusMessage {
    pub text: String,
    pub kind: StatusKind,
    pub set_at: Instant,
}

#[derive(Clone, Debug)]
pub enum SimStatus {
    Idle,
    Running,
    Done(SimulationResult),
}

#[derive(Clone, Debug)]
pub struct ConfirmState {
    pub simulation: SimStatus,
    pub has_critical: bool,
    pub critical_packages: Vec<(String, &'static str)>,
    pub typed_confirm: String,
    pub pre_check_error: Option<String>,
}

impl Default for ConfirmState {
    fn default() -> Self {
        Self {
            simulation: SimStatus::Idle,
            has_critical: false,
            critical_packages: Vec::new(),
            typed_confirm: String::new(),
            pre_check_error: None,
        }
    }
}

pub struct ManagerCache {
    pub packages: Vec<Package>,
    pub search_index: Vec<SearchIndexEntry>,
    pub risks: Vec<RiskInfo>,
    pub details_cache: HashMap<String, Result<PackageDetails, String>>,
    pub loaded: bool,
}

impl ManagerCache {
    pub fn empty() -> Self {
        Self {
            packages: Vec::new(),
            search_index: Vec::new(),
            risks: Vec::new(),
            details_cache: HashMap::new(),
            loaded: false,
        }
    }

    pub fn from_packages(packages: Vec<Package>, kind: ManagerKind) -> Self {
        let search_index: Vec<SearchIndexEntry> = packages
            .iter()
            .map(|p| SearchIndexEntry::new(&p.name, &p.id))
            .collect();
        let risks: Vec<RiskInfo> = packages
            .iter()
            .map(|p| classify_risk(&p.name, kind))
            .collect();
        Self {
            packages,
            search_index,
            risks,
            details_cache: HashMap::new(),
            loaded: true,
        }
    }
}

pub struct App {
    pub managers: Vec<Box<dyn PackageManager>>,
    pub active_manager_idx: usize,
    pub caches: HashMap<ManagerKind, ManagerCache>,
    pub loading_packages: bool,
    pub load_gen: u64,
    pub sim_gen: u64,
    pub search_matches: Vec<SearchMatch>,
    pub fuzzy_match_count: usize,
    pub state: ListState,
    pub search_query: String,
    pub input_mode: InputMode,
    pub selected_for_removal: Vec<String>,
    pub confirm: ConfirmState,
    pub pending_info_fetch: Option<(String, Instant)>,
    pub info_in_flight: Option<(ManagerKind, String)>,
    pub logs: VecDeque<String>,
    pub log_last_ephemeral: bool,
    pub log_scroll: u16,
    pub log_auto_scroll: bool,
    pub execution_command: String,
    pub execution_started_at: Option<Instant>,
    pub execution_finished_elapsed: Option<Duration>,
    pub execution_success: Option<bool>,
    pub interrupt_armed_at: Option<Instant>,
    pub tick: usize,
    pub status: Option<StatusMessage>,
    pub list_error: Option<String>,
    pub list_area: Rect,
    pub tab_areas: Vec<(usize, Rect)>,
}

impl App {
    pub fn new(managers: Vec<Box<dyn PackageManager>>) -> Self {
        let mut caches = HashMap::new();
        for mgr in &managers {
            caches.insert(mgr.kind(), ManagerCache::empty());
        }

        let no_managers = managers.is_empty();
        Self {
            managers,
            active_manager_idx: 0,
            caches,
            loading_packages: false,
            load_gen: 0,
            sim_gen: 0,
            search_matches: Vec::new(),
            fuzzy_match_count: 0,
            state: ListState::default(),
            search_query: String::new(),
            input_mode: InputMode::Normal,
            selected_for_removal: Vec::new(),
            confirm: ConfirmState::default(),
            pending_info_fetch: None,
            info_in_flight: None,
            logs: VecDeque::new(),
            log_last_ephemeral: false,
            log_scroll: 0,
            log_auto_scroll: true,
            execution_command: String::new(),
            execution_started_at: None,
            execution_finished_elapsed: None,
            execution_success: None,
            interrupt_armed_at: None,
            tick: 0,
            status: None,
            list_error: if no_managers {
                Some(
                    "No supported package manager detected (pacman, dnf, apt, flatpak).".to_string(),
                )
            } else {
                None
            },
            list_area: Rect::default(),
            tab_areas: Vec::new(),
        }
    }

    pub fn active_manager(&self) -> Option<&dyn PackageManager> {
        self.managers
            .get(self.active_manager_idx)
            .map(|m| m.as_ref())
    }

    pub fn active_kind(&self) -> Option<ManagerKind> {
        self.active_manager().map(|m| m.kind())
    }

    pub fn active_cache(&self) -> Option<&ManagerCache> {
        let kind = self.active_kind()?;
        self.caches.get(&kind)
    }

    pub fn active_cache_mut(&mut self) -> Option<&mut ManagerCache> {
        let kind = self.active_kind()?;
        self.caches.get_mut(&kind)
    }

    pub fn active_packages(&self) -> &[Package] {
        self.active_cache()
            .map(|c| c.packages.as_slice())
            .unwrap_or(&[])
    }

    pub fn is_active_loaded(&self) -> bool {
        self.active_cache().map(|c| c.loaded).unwrap_or(false)
    }

    pub fn switch_manager(&mut self, idx: usize) -> bool {
        if idx >= self.managers.len() || idx == self.active_manager_idx {
            return false;
        }
        self.active_manager_idx = idx;
        self.selected_for_removal.clear();
        self.search_query.clear();
        self.pending_info_fetch = None;
        self.list_error = None;
        self.update_filter();

        let needs_load = !self.is_active_loaded();
        if let Some(mgr) = self.active_manager() {
            let name = mgr.name().to_string();
            if needs_load {
                self.set_status(format!("Loading {name} packages..."), StatusKind::Info);
            } else {
                let count = self.active_packages().len();
                self.set_status(
                    format!("Switched to {name} ({count} packages)"),
                    StatusKind::Info,
                );
            }
        }
        needs_load
    }

    pub fn next_manager(&mut self) -> bool {
        if self.managers.len() > 1 {
            let next = (self.active_manager_idx + 1) % self.managers.len();
            self.switch_manager(next)
        } else {
            false
        }
    }

    pub fn prev_manager(&mut self) -> bool {
        if self.managers.len() > 1 {
            let prev = if self.active_manager_idx == 0 {
                self.managers.len() - 1
            } else {
                self.active_manager_idx - 1
            };
            self.switch_manager(prev)
        } else {
            false
        }
    }

    pub fn apply_loaded_packages(
        &mut self,
        kind: ManagerKind,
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
                let cache = ManagerCache::from_packages(pkgs, kind);
                self.caches.insert(kind, cache);

                if self.active_kind() == Some(kind) {
                    self.list_error = None;
                    let valid_ids: Vec<String> = self
                        .active_packages()
                        .iter()
                        .map(|p| p.id.clone())
                        .collect();
                    self.selected_for_removal
                        .retain(|id| valid_ids.iter().any(|v| v == id));
                    self.update_filter();
                    self.set_status(format!("Loaded {count} packages"), StatusKind::Success);
                }
            }
            Err(err) => {
                if self.active_kind() == Some(kind) {
                    self.list_error = Some(format!("Failed to list packages: {err}"));
                    self.search_matches.clear();
                    self.fuzzy_match_count = 0;
                    self.state.select(None);
                    self.set_status("Failed to refresh package list", StatusKind::Error);
                }
            }
        }
    }

    pub fn update_filter(&mut self) {
        let prev_id = self.highlighted_package().map(|p| p.id.clone());

        let (matches, packages_len) = match self.active_cache() {
            Some(cache) => (
                search_packages(&cache.search_index, &self.search_query),
                cache.packages.len(),
            ),
            None => (Vec::new(), 0),
        };

        self.fuzzy_match_count = matches
            .iter()
            .filter(|m| matches!(m.kind, MatchKind::Fuzzy | MatchKind::Subsequence))
            .count();
        self.search_matches = matches;

        if self.search_matches.is_empty() || packages_len == 0 {
            self.state.select(None);
        } else if let Some(target_id) = prev_id {
            if let Some(cache) = self.active_cache() {
                if let Some(pos) = self
                    .search_matches
                    .iter()
                    .position(|m| cache.packages[m.pkg_idx].id == target_id)
                {
                    self.state.select(Some(pos));
                } else {
                    self.state.select(Some(0));
                }
            }
        } else {
            self.state.select(Some(0));
        }

        self.schedule_info_fetch();
    }

    pub fn highlighted_package(&self) -> Option<&Package> {
        let pos = self.state.selected()?;
        let m = self.search_matches.get(pos)?;
        let cache = self.active_cache()?;
        cache.packages.get(m.pkg_idx)
    }

    pub fn highlighted_risk(&self) -> Option<&RiskInfo> {
        let pos = self.state.selected()?;
        let m = self.search_matches.get(pos)?;
        let cache = self.active_cache()?;
        cache.risks.get(m.pkg_idx)
    }

    pub fn schedule_info_fetch(&mut self) {
        let Some(kind) = self.active_kind() else {
            self.pending_info_fetch = None;
            return;
        };
        if let (Some(pkg), Some(cache)) = (self.highlighted_package(), self.active_cache()) {
            let already_in_flight = self
                .info_in_flight
                .as_ref()
                .map(|(k, id)| *k == kind && id == &pkg.id)
                .unwrap_or(false);
            if !cache.details_cache.contains_key(&pkg.id) && !already_in_flight {
                self.pending_info_fetch = Some((pkg.id.clone(), Instant::now()));
                return;
            }
        }
        self.pending_info_fetch = None;
    }

    pub fn move_by(&mut self, delta: isize) {
        let len = self.search_matches.len();
        if len == 0 {
            self.state.select(None);
            return;
        }

        let current = self.state.selected().unwrap_or(0).min(len - 1) as isize;
        let next = if delta == 1 {
            (current + 1) % (len as isize)
        } else if delta == -1 {
            (current - 1 + len as isize) % (len as isize)
        } else {
            (current + delta).clamp(0, (len - 1) as isize)
        };

        self.state.select(Some(next as usize));
        self.schedule_info_fetch();
    }

    pub fn select_first(&mut self) {
        if self.search_matches.is_empty() {
            self.state.select(None);
        } else {
            self.state.select(Some(0));
            self.schedule_info_fetch();
        }
    }

    pub fn select_last(&mut self) {
        if self.search_matches.is_empty() {
            self.state.select(None);
        } else {
            self.state.select(Some(self.search_matches.len() - 1));
            self.schedule_info_fetch();
        }
    }

    pub fn select_row(&mut self, visible_row: usize) {
        let offset = self.state.offset();
        let target = offset + visible_row;
        if target < self.search_matches.len() {
            self.state.select(Some(target));
            self.schedule_info_fetch();
        }
    }

    pub fn toggle_current_selection(&mut self) {
        let Some(pkg) = self.highlighted_package() else {
            return;
        };
        let id = pkg.id.clone();
        if let Some(pos) = self.selected_for_removal.iter().position(|x| x == &id) {
            self.selected_for_removal.remove(pos);
        } else {
            self.selected_for_removal.push(id);
        }
    }

    pub fn toggle_select_all_filtered(&mut self) {
        if self.search_matches.is_empty() {
            return;
        }
        let Some(cache) = self.active_cache() else {
            return;
        };
        let filtered_ids: Vec<String> = self
            .search_matches
            .iter()
            .map(|m| cache.packages[m.pkg_idx].id.clone())
            .collect();

        let all_selected = filtered_ids
            .iter()
            .all(|id| self.selected_for_removal.contains(id));

        if all_selected {
            self.selected_for_removal
                .retain(|id| !filtered_ids.contains(id));
            self.set_status("Unmarked visible packages", StatusKind::Info);
        } else {
            let mut added = 0usize;
            for id in filtered_ids {
                if !self.selected_for_removal.contains(&id) {
                    self.selected_for_removal.push(id);
                    added += 1;
                }
            }
            self.set_status(format!("Queued {added} visible package(s)"), StatusKind::Info);
        }
    }

    pub fn clear_selections(&mut self) {
        if !self.selected_for_removal.is_empty() {
            self.selected_for_removal.clear();
            self.set_status("Cleared selection queue", StatusKind::Info);
        }
    }

    pub fn queued_package_summaries(&self) -> Vec<(String, String, RiskLevel)> {
        let Some(cache) = self.active_cache() else {
            return Vec::new();
        };
        self.selected_for_removal
            .iter()
            .map(|id| {
                if let Some((pos, pkg)) = cache
                    .packages
                    .iter()
                    .enumerate()
                    .find(|(_, p)| &p.id == id)
                {
                    let level = cache
                        .risks
                        .get(pos)
                        .map(|r| r.level)
                        .unwrap_or(RiskLevel::Normal);
                    (pkg.name.clone(), pkg.version.clone(), level)
                } else {
                    (id.clone(), "-".to_string(), RiskLevel::Normal)
                }
            })
            .collect()
    }

    pub fn prepare_confirm(&mut self) -> bool {
        let Some(mgr) = self.active_manager() else {
            return false;
        };

        let mut state = ConfirmState::default();

        // 1. Validate package IDs against flag injection / unsafe chars
        if let Err(bad) = validate_package_ids(&self.selected_for_removal) {
            state.pre_check_error = Some(format!(
                "Invalid package identifier(s): {}",
                bad.join(", ")
            ));
            self.confirm = state;
            self.input_mode = InputMode::Confirm;
            return false;
        }

        // 2. Check package manager lock / precondition (e.g., pacman db.lck)
        if let Some(err) = mgr.pre_remove_check() {
            state.pre_check_error = Some(err);
            self.confirm = state;
            self.input_mode = InputMode::Confirm;
            return false;
        }

        // 3. Collect critical system packages
        if let Some(cache) = self.active_cache() {
            for id in &self.selected_for_removal {
                if let Some((pos, pkg)) = cache
                    .packages
                    .iter()
                    .enumerate()
                    .find(|(_, p)| &p.id == id)
                {
                    if let Some(risk) = cache.risks.get(pos) {
                        if risk.level == RiskLevel::Critical {
                            state.has_critical = true;
                            state
                                .critical_packages
                                .push((pkg.name.clone(), risk.reason.unwrap_or("Core system package")));
                        }
                    }
                }
            }
        }

        state.simulation = SimStatus::Running;
        self.confirm = state;
        self.sim_gen = self.sim_gen.wrapping_add(1);
        self.input_mode = InputMode::Confirm;
        true
    }

    pub fn can_confirm_removal(&self) -> bool {
        if self.confirm.pre_check_error.is_some() {
            return false;
        }
        if matches!(
            self.confirm.simulation,
            SimStatus::Done(SimulationResult::Blocked { .. })
        ) {
            return false;
        }
        if self.confirm.has_critical {
            return self.confirm.typed_confirm.trim().eq_ignore_ascii_case("YES");
        }
        true
    }

    pub fn push_log_line(&mut self, line: String, is_cr_overwrite: bool) {
        if is_cr_overwrite {
            if self.log_last_ephemeral && !self.logs.is_empty() {
                if let Some(last) = self.logs.back_mut() {
                    *last = line;
                }
                return;
            }
            self.logs.push_back(line);
            self.log_last_ephemeral = true;
        } else if self.log_last_ephemeral && !self.logs.is_empty() {
            if let Some(last) = self.logs.back_mut() {
                *last = line;
            }
            self.log_last_ephemeral = false;
        } else {
            self.logs.push_back(line);
        }

        while self.logs.len() > MAX_LOG_LINES {
            self.logs.pop_front();
        }
    }

    pub fn set_status(&mut self, text: impl Into<String>, kind: StatusKind) {
        self.status = Some(StatusMessage {
            text: text.into(),
            kind,
            set_at: Instant::now(),
        });
    }

    pub fn clear_expired_status(&mut self) {
        if let Some(status) = &self.status {
            if status.set_at.elapsed() >= Duration::from_secs(5) {
                self.status = None;
            }
        }
        if let Some(armed) = self.interrupt_armed_at {
            if armed.elapsed() >= Duration::from_secs(3) {
                self.interrupt_armed_at = None;
            }
        }
    }
}
