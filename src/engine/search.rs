use crate::engine::models::{FilterPreset, InstallReason, Package, RiskLevel, SortField};
use std::collections::HashSet;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MatchKind {
    None,
    Exact,
    Prefix,
    Substring,
    Subsequence,
    Fuzzy,
    Description,
}

#[derive(Clone, Debug)]
pub struct SearchMatch {
    pub pkg_idx: usize,
    pub score: i32,
    pub kind: MatchKind,
    /// Character indices inside `pkg.name` to highlight in frontends.
    pub matched_chars: Vec<usize>,
}

/// Precomputed searchable metadata for a package so interactive queries stay < 2ms.
#[derive(Clone, Debug)]
pub struct SearchIndexEntry {
    pub name_lower: String,
    pub name_chars: Vec<char>,
    pub id_lower: String,
    pub desc_lower: String,
    /// Segments split by '-', '_', '.', '/' with their starting char offsets in `name_chars`.
    pub tokens: Vec<(usize, String)>,
}

impl SearchIndexEntry {
    pub fn from_package(pkg: &Package) -> Self {
        Self::new(&pkg.name, &pkg.id, pkg.description.as_deref().unwrap_or(""))
    }

    pub fn new(name: &str, id: &str, desc: &str) -> Self {
        let name_lower = name.to_lowercase();
        let name_chars: Vec<char> = name_lower.chars().collect();
        let id_lower = id.to_lowercase();
        let desc_lower = desc.to_lowercase();

        let mut tokens = Vec::new();
        let mut start = 0usize;
        let mut cur = String::new();
        for (idx, &ch) in name_chars.iter().enumerate() {
            if is_separator(ch) {
                if !cur.is_empty() {
                    tokens.push((start, std::mem::take(&mut cur)));
                }
                start = idx + 1;
            } else {
                if cur.is_empty() {
                    start = idx;
                }
                cur.push(ch);
            }
        }
        if !cur.is_empty() {
            tokens.push((start, cur));
        }

        Self {
            name_lower,
            name_chars,
            id_lower,
            desc_lower,
            tokens,
        }
    }
}

pub fn build_index(packages: &[Package]) -> Vec<SearchIndexEntry> {
    packages.iter().map(SearchIndexEntry::from_package).collect()
}

fn is_separator(c: char) -> bool {
    matches!(c, '-' | '_' | '.' | '/' | ' ' | '+')
}

pub fn passes_preset(pkg: &Package, preset: FilterPreset, queued_ids: &HashSet<&str>) -> bool {
    match preset {
        FilterPreset::All => true,
        FilterPreset::Explicit => pkg.install_reason == InstallReason::Explicit,
        FilterPreset::Orphans => pkg.is_orphan,
        FilterPreset::Foreign => pkg.is_foreign,
        FilterPreset::Risky => pkg.risk.level != RiskLevel::Normal,
        FilterPreset::Queued => queued_ids.contains(pkg.id.as_str()),
    }
}

/// Filters, scores, and sorts packages. When a query is active, results are ranked by
/// match relevance first; when query is empty, results follow `sort_field` and `sort_desc`.
pub fn query_packages(
    packages: &[Package],
    index: &[SearchIndexEntry],
    raw_query: &str,
    preset: FilterPreset,
    queued_ids: &[String],
    sort_field: SortField,
    sort_desc: bool,
) -> Vec<SearchMatch> {
    let queued_set: HashSet<&str> = queued_ids.iter().map(|s| s.as_str()).collect();
    let query = raw_query.trim().to_lowercase();

    if query.is_empty() {
        let mut results: Vec<SearchMatch> = packages
            .iter()
            .enumerate()
            .filter(|(_, pkg)| passes_preset(pkg, preset, &queued_set))
            .map(|(pkg_idx, _)| SearchMatch {
                pkg_idx,
                score: 0,
                kind: MatchKind::None,
                matched_chars: Vec::new(),
            })
            .collect();

        results.sort_by(|a, b| {
            let pa = &packages[a.pkg_idx];
            let pb = &packages[b.pkg_idx];
            let ord = match sort_field {
                SortField::Name => index[a.pkg_idx].name_lower.cmp(&index[b.pkg_idx].name_lower),
                SortField::Size => pa
                    .size_bytes
                    .cmp(&pb.size_bytes)
                    .then_with(|| index[b.pkg_idx].name_lower.cmp(&index[a.pkg_idx].name_lower)),
                SortField::Risk => pa
                    .risk
                    .level
                    .cmp(&pb.risk.level)
                    .then_with(|| pa.size_bytes.cmp(&pb.size_bytes)),
            };
            if sort_desc { ord.reverse() } else { ord }
        });

        return results;
    }

    let query_tokens: Vec<&str> = query.split_whitespace().collect();
    let mut results: Vec<SearchMatch> = Vec::new();

    if query_tokens.len() > 1 {
        for (pkg_idx, entry) in index.iter().enumerate() {
            if !passes_preset(&packages[pkg_idx], preset, &queued_set) {
                continue;
            }
            if let Some(m) = match_multi_token(pkg_idx, entry, &query_tokens) {
                results.push(m);
            }
        }
    } else {
        let q = query_tokens[0];
        let q_chars: Vec<char> = q.chars().collect();
        for (pkg_idx, entry) in index.iter().enumerate() {
            if !passes_preset(&packages[pkg_idx], preset, &queued_set) {
                continue;
            }
            if let Some(m) = match_single_token(pkg_idx, entry, q, &q_chars) {
                results.push(m);
            }
        }
    }

    results.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| {
                index[a.pkg_idx]
                    .name_lower
                    .len()
                    .cmp(&index[b.pkg_idx].name_lower.len())
            })
            .then_with(|| index[a.pkg_idx].name_lower.cmp(&index[b.pkg_idx].name_lower))
    });

    results
}

fn match_multi_token(
    pkg_idx: usize,
    entry: &SearchIndexEntry,
    tokens: &[&str],
) -> Option<SearchMatch> {
    let mut total_score = 0i32;
    let mut worst_kind = MatchKind::Exact;
    let mut matched_chars = Vec::new();

    for &tok in tokens {
        let t_chars: Vec<char> = tok.chars().collect();
        let m = match_single_token(pkg_idx, entry, tok, &t_chars)?;
        total_score += m.score;
        if rank_kind(m.kind) < rank_kind(worst_kind) {
            worst_kind = m.kind;
        }
        matched_chars.extend(m.matched_chars);
    }

    matched_chars.sort_unstable();
    matched_chars.dedup();

    Some(SearchMatch {
        pkg_idx,
        score: total_score / tokens.len() as i32 + 25,
        kind: worst_kind,
        matched_chars,
    })
}

fn rank_kind(k: MatchKind) -> u8 {
    match k {
        MatchKind::Exact => 6,
        MatchKind::Prefix => 5,
        MatchKind::Substring => 4,
        MatchKind::Subsequence => 3,
        MatchKind::Fuzzy => 2,
        MatchKind::Description => 1,
        MatchKind::None => 0,
    }
}

fn match_single_token(
    pkg_idx: usize,
    entry: &SearchIndexEntry,
    q: &str,
    q_chars: &[char],
) -> Option<SearchMatch> {
    let q_len = q_chars.len();
    let name_len = entry.name_chars.len();

    // 1. Exact match on name or ID
    if entry.name_lower == q {
        return Some(SearchMatch {
            pkg_idx,
            score: 1000,
            kind: MatchKind::Exact,
            matched_chars: (0..name_len).collect(),
        });
    }
    if entry.id_lower == q {
        return Some(SearchMatch {
            pkg_idx,
            score: 960,
            kind: MatchKind::Exact,
            matched_chars: Vec::new(),
        });
    }

    // 2. Prefix / Substring match on name
    if let Some(indices) = find_substring_chars(&entry.name_chars, q_chars) {
        let start = indices[0];
        if start == 0 {
            let len_bonus = (60 - name_len.min(60) as i32).max(0);
            return Some(SearchMatch {
                pkg_idx,
                score: 820 + len_bonus,
                kind: MatchKind::Prefix,
                matched_chars: indices,
            });
        }

        let boundary_bonus = if is_separator(entry.name_chars[start - 1]) {
            95
        } else {
            0
        };
        let pos_penalty = (start as i32).min(40);
        let len_penalty = (name_len.saturating_sub(q_len) as i32).min(40);
        return Some(SearchMatch {
            pkg_idx,
            score: 640 + boundary_bonus - pos_penalty - len_penalty,
            kind: MatchKind::Substring,
            matched_chars: indices,
        });
    }

    // 3. Substring match on ID (great for Flatpak reverse-DNS IDs)
    if entry.id_lower.contains(q) {
        let id_len = entry.id_lower.chars().count();
        let start = entry
            .id_lower
            .find(q)
            .map(|b| entry.id_lower[..b].chars().count())
            .unwrap_or(0);
        let boundary = start == 0
            || entry
                .id_lower
                .chars()
                .nth(start.saturating_sub(1))
                .map(is_separator)
                .unwrap_or(false);
        return Some(SearchMatch {
            pkg_idx,
            score: 540 + if boundary { 60 } else { 0 } - (id_len as i32).min(50),
            kind: MatchKind::Substring,
            matched_chars: Vec::new(),
        });
    }

    // 4. Ordered subsequence (fzf-style) match on name
    if q_len >= 2 {
        if let Some((sub_score, indices)) = match_subsequence(&entry.name_chars, q_chars) {
            let span = indices.last().copied().unwrap_or(0) - indices[0] + 1;
            if span <= q_len * 3 + 4 {
                return Some(SearchMatch {
                    pkg_idx,
                    score: 320 + sub_score,
                    kind: MatchKind::Subsequence,
                    matched_chars: indices,
                });
            }
        }
    }

    // 5. Typo-tolerant Damerau-Levenshtein match on name & segments
    if q_len >= 3 {
        let max_dist = max_edit_distance(q_len);
        let mut best: Option<(usize, Vec<usize>)> = None;

        if name_len.abs_diff(q_len) <= max_dist {
            let d = damerau_levenshtein(q_chars, &entry.name_chars, max_dist);
            if d <= max_dist {
                best = Some((d, common_char_indices(&entry.name_chars, q_chars, 0)));
            }
        }

        for (tok_start, tok) in &entry.tokens {
            let tok_chars: Vec<char> = tok.chars().collect();
            if tok_chars.len() < 3 {
                continue;
            }

            if tok_chars.len().abs_diff(q_len) <= max_dist {
                let d = damerau_levenshtein(q_chars, &tok_chars, max_dist);
                if d <= max_dist {
                    let replace = best.as_ref().map(|(bd, _)| d < *bd).unwrap_or(true);
                    if replace {
                        best = Some((d, common_char_indices(&tok_chars, q_chars, *tok_start)));
                    }
                }
            } else if tok_chars.len() > q_len + max_dist && q_len >= 4 {
                let prefix_len = q_len.min(tok_chars.len());
                let slice = &tok_chars[..prefix_len];
                let d = damerau_levenshtein(q_chars, slice, max_dist);
                let strict = if q_len <= 5 { d <= 1 } else { d <= 2 };
                if strict {
                    let replace = best.as_ref().map(|(bd, _)| d < *bd).unwrap_or(true);
                    if replace {
                        best = Some((d, common_char_indices(slice, q_chars, *tok_start)));
                    }
                }
            }
        }

        if let Some((dist, indices)) = best {
            let score = 220 - (dist as i32 * 55) - (name_len.saturating_sub(q_len) as i32).min(40);
            return Some(SearchMatch {
                pkg_idx,
                score,
                kind: MatchKind::Fuzzy,
                matched_chars: indices,
            });
        }
    }

    // 6. Description fallback match (e.g. searching "browser", "office", "audio" finds relevant apps)
    if q_len >= 3 && !entry.desc_lower.is_empty() {
        if let Some(byte_pos) = entry.desc_lower.find(q) {
            let word_start = byte_pos == 0
                || entry.desc_lower[..byte_pos]
                    .chars()
                    .last()
                    .map(|c| !c.is_alphanumeric())
                    .unwrap_or(true);
            return Some(SearchMatch {
                pkg_idx,
                score: if word_start { 110 } else { 70 },
                kind: MatchKind::Description,
                matched_chars: Vec::new(),
            });
        }
    }

    None
}

fn max_edit_distance(q_len: usize) -> usize {
    match q_len {
        0..=2 => 0,
        3..=4 => 1,
        5..=8 => 2,
        _ => (q_len / 4).min(3),
    }
}

fn find_substring_chars(haystack: &[char], needle: &[char]) -> Option<Vec<usize>> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    for start in 0..=(haystack.len() - needle.len()) {
        if &haystack[start..start + needle.len()] == needle {
            return Some((start..start + needle.len()).collect());
        }
    }
    None
}

fn match_subsequence(haystack: &[char], needle: &[char]) -> Option<(i32, Vec<usize>)> {
    let mut indices = Vec::with_capacity(needle.len());
    let mut hi = 0usize;
    let mut score = 0i32;
    let mut prev_match: Option<usize> = None;

    for &nc in needle {
        let mut found = None;
        for i in hi..haystack.len() {
            if haystack[i] == nc {
                let is_boundary = i == 0 || is_separator(haystack[i - 1]);
                if is_boundary || found.is_none() {
                    found = Some(i);
                    if is_boundary {
                        break;
                    }
                }
            }
        }
        let pos = found?;
        indices.push(pos);

        if pos == 0 || is_separator(haystack[pos - 1]) {
            score += 24;
        }
        if let Some(prev) = prev_match {
            if pos == prev + 1 {
                score += 20;
            } else {
                let gap = (pos - prev - 1) as i32;
                score -= gap.min(10) * 3;
            }
        } else {
            score -= (pos as i32).min(15);
        }

        prev_match = Some(pos);
        hi = pos + 1;
    }

    score -= (haystack.len().saturating_sub(needle.len()) as i32).min(40);
    Some((score, indices))
}

fn damerau_levenshtein(a: &[char], b: &[char], max_dist: usize) -> usize {
    let m = a.len();
    let n = b.len();
    if m.abs_diff(n) > max_dist {
        return max_dist + 1;
    }
    if m == 0 {
        return n;
    }
    if n == 0 {
        return m;
    }

    let mut prev_prev = vec![0usize; n + 1];
    let mut prev: Vec<usize> = (0..=n).collect();
    let mut curr = vec![0usize; n + 1];

    for i in 1..=m {
        curr[0] = i;
        let mut row_min = curr[0];

        for j in 1..=n {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut best = (prev[j] + 1)
                .min(curr[j - 1] + 1)
                .min(prev[j - 1] + cost);

            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                best = best.min(prev_prev[j - 2] + 1);
            }

            curr[j] = best;
            if best < row_min {
                row_min = best;
            }
        }

        if row_min > max_dist {
            return max_dist + 1;
        }

        std::mem::swap(&mut prev_prev, &mut prev);
        std::mem::swap(&mut prev, &mut curr);
    }

    prev[n]
}

fn common_char_indices(target: &[char], query: &[char], offset: usize) -> Vec<usize> {
    let mut out = Vec::new();
    let mut qi = 0usize;
    for (ti, &tc) in target.iter().enumerate() {
        if qi < query.len() && tc == query[qi] {
            out.push(offset + ti);
            qi += 1;
        } else if qi + 1 < query.len() && tc == query[qi + 1] {
            out.push(offset + ti);
            qi += 2;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::models::RiskInfo;

    fn mock_pkg(name: &str, desc: &str, size: u64) -> Package {
        Package {
            id: name.to_string(),
            name: name.to_string(),
            version: "1.0".to_string(),
            size_bytes: size,
            description: Some(desc.to_string()),
            repo: None,
            architecture: None,
            licenses: None,
            url: None,
            install_date: None,
            install_reason: InstallReason::Explicit,
            is_orphan: false,
            is_foreign: false,
            depends_on: Vec::new(),
            required_by: Vec::new(),
            optional_for: Vec::new(),
            risk: RiskInfo::default(),
        }
    }

    #[test]
    fn finds_typo_and_description_matches() {
        let pkgs = vec![
            mock_pkg("firefox", "Fast, private web browser", 250_000_000),
            mock_pkg("discord", "Voice and text chat app", 180_000_000),
            mock_pkg("libreoffice-fresh", "Full office productivity suite", 450_000_000),
        ];
        let index = build_index(&pkgs);

        let typo = query_packages(
            &pkgs,
            &index,
            "friefox",
            FilterPreset::All,
            &[],
            SortField::Size,
            true,
        );
        assert_eq!(pkgs[typo[0].pkg_idx].name, "firefox");
        assert_eq!(typo[0].kind, MatchKind::Fuzzy);

        let desc = query_packages(
            &pkgs,
            &index,
            "browser",
            FilterPreset::All,
            &[],
            SortField::Size,
            true,
        );
        assert_eq!(pkgs[desc[0].pkg_idx].name, "firefox");
        assert_eq!(desc[0].kind, MatchKind::Description);
    }

    #[test]
    fn sorts_by_size_descending() {
        let pkgs = vec![
            mock_pkg("small", "", 100),
            mock_pkg("huge", "", 9_000_000),
            mock_pkg("medium", "", 50_000),
        ];
        let index = build_index(&pkgs);
        let res = query_packages(
            &pkgs,
            &index,
            "",
            FilterPreset::All,
            &[],
            SortField::Size,
            true,
        );
        assert_eq!(pkgs[res[0].pkg_idx].name, "huge");
        assert_eq!(pkgs[res[1].pkg_idx].name, "medium");
        assert_eq!(pkgs[res[2].pkg_idx].name, "small");
    }
}
