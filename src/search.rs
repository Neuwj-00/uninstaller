#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MatchKind {
    None,
    Exact,
    Prefix,
    Substring,
    Subsequence,
    Fuzzy,
}

#[derive(Clone, Debug)]
pub struct SearchMatch {
    pub pkg_idx: usize,
    pub score: i32,
    pub kind: MatchKind,
    /// Character indices inside `pkg.name` that matched the query (for UI highlighting).
    pub matched_chars: Vec<usize>,
}

/// Precomputed searchable metadata for a package so queries stay instantaneous.
#[derive(Clone, Debug)]
pub struct SearchIndexEntry {
    pub name_lower: String,
    pub name_chars: Vec<char>,
    pub id_lower: String,
    /// Segments split by '-', '_', '.', '/' with their starting char offsets in `name_chars`.
    pub tokens: Vec<(usize, String)>,
}

impl SearchIndexEntry {
    pub fn new(name: &str, id: &str) -> Self {
        let name_lower = name.to_lowercase();
        let name_chars: Vec<char> = name_lower.chars().collect();
        let id_lower = id.to_lowercase();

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
            tokens,
        }
    }
}

fn is_separator(c: char) -> bool {
    matches!(c, '-' | '_' | '.' | '/' | ' ' | '+')
}

/// Searches pre-indexed packages with layered exact, prefix, substring, multi-token,
/// subsequence (fzf-style), and typo-tolerant Damerau-Levenshtein matching.
pub fn search_packages(entries: &[SearchIndexEntry], raw_query: &str) -> Vec<SearchMatch> {
    let query = raw_query.trim().to_lowercase();
    if query.is_empty() {
        return entries
            .iter()
            .enumerate()
            .map(|(pkg_idx, _)| SearchMatch {
                pkg_idx,
                score: 0,
                kind: MatchKind::None,
                matched_chars: Vec::new(),
            })
            .collect();
    }

    let query_tokens: Vec<&str> = query.split_whitespace().collect();
    let mut results: Vec<SearchMatch> = Vec::new();

    if query_tokens.len() > 1 {
        for (pkg_idx, entry) in entries.iter().enumerate() {
            if let Some(m) = match_multi_token(pkg_idx, entry, &query_tokens) {
                results.push(m);
            }
        }
    } else {
        let q = query_tokens[0];
        let q_chars: Vec<char> = q.chars().collect();
        for (pkg_idx, entry) in entries.iter().enumerate() {
            if let Some(m) = match_single_token(pkg_idx, entry, q, &q_chars) {
                results.push(m);
            }
        }
    }

    results.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| entries[a.pkg_idx].name_lower.len().cmp(&entries[b.pkg_idx].name_lower.len()))
            .then_with(|| entries[a.pkg_idx].name_lower.cmp(&entries[b.pkg_idx].name_lower))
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
        score: total_score / tokens.len() as i32 + 20,
        kind: worst_kind,
        matched_chars,
    })
}

fn rank_kind(k: MatchKind) -> u8 {
    match k {
        MatchKind::Exact => 5,
        MatchKind::Prefix => 4,
        MatchKind::Substring => 3,
        MatchKind::Subsequence => 2,
        MatchKind::Fuzzy => 1,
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

    // 2. Prefix match on name
    if let Some(indices) = find_substring_chars(&entry.name_chars, q_chars) {
        let start = indices[0];
        if start == 0 {
            let len_bonus = (60 - name_len.min(60) as i32).max(0);
            return Some(SearchMatch {
                pkg_idx,
                score: 800 + len_bonus,
                kind: MatchKind::Prefix,
                matched_chars: indices,
            });
        }

        // 3. Substring match on name (boost segment boundary)
        let boundary_bonus = if is_separator(entry.name_chars[start - 1]) {
            90
        } else {
            0
        };
        let pos_penalty = (start as i32).min(40);
        let len_penalty = (name_len.saturating_sub(q_len) as i32).min(40);
        return Some(SearchMatch {
            pkg_idx,
            score: 620 + boundary_bonus - pos_penalty - len_penalty,
            kind: MatchKind::Substring,
            matched_chars: indices,
        });
    }

    // 4. Substring match on ID (great for Flatpak app IDs like org.mozilla.firefox)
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
            score: 520 + if boundary { 60 } else { 0 } - (id_len as i32).min(50),
            kind: MatchKind::Substring,
            matched_chars: Vec::new(),
        });
    }

    // 5. Ordered subsequence (fzf-style) match on name
    if q_len >= 2 {
        if let Some((sub_score, indices)) = match_subsequence(&entry.name_chars, q_chars) {
            // Avoid matching overly scattered characters on very long names
            let span = indices.last().copied().unwrap_or(0) - indices[0] + 1;
            if span <= q_len * 3 + 4 {
                return Some(SearchMatch {
                    pkg_idx,
                    score: 300 + sub_score,
                    kind: MatchKind::Subsequence,
                    matched_chars: indices,
                });
            }
        }
    }

    // 6. Typo-tolerant Damerau-Levenshtein match (for queries >= 3 chars)
    if q_len >= 3 {
        let max_dist = max_edit_distance(q_len);
        let mut best: Option<(usize, Vec<usize>)> = None;

        // Compare against entire name if lengths are reasonably close
        if name_len.abs_diff(q_len) <= max_dist {
            let d = damerau_levenshtein(q_chars, &entry.name_chars, max_dist);
            if d <= max_dist {
                best = Some((d, common_char_indices(&entry.name_chars, q_chars, 0)));
            }
        }

        // Compare against each token segment (e.g., "friefox" vs "firefox" in "firefox-esr")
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
                // Also allow typo-tolerant prefix match on long token (e.g. "pyton" -> "python3")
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
            let score = 200 - (dist as i32 * 55) - (name_len.saturating_sub(q_len) as i32).min(40);
            return Some(SearchMatch {
                pkg_idx,
                score,
                kind: MatchKind::Fuzzy,
                matched_chars: indices,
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
        // Prefer boundary matches when multiple occurrences exist nearby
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

/// Optimal String Alignment (restricted Damerau-Levenshtein) with early cutoff.
/// Supports insertions, deletions, substitutions, and adjacent transpositions.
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

    fn idx(names: &[&str]) -> Vec<SearchIndexEntry> {
        names
            .iter()
            .map(|n| SearchIndexEntry::new(n, n))
            .collect()
    }

    #[test]
    fn finds_exact_and_prefix_first() {
        let entries = idx(&["python-pip", "python", "ipython", "libpython"]);
        let res = search_packages(&entries, "python");
        assert_eq!(entries[res[0].pkg_idx].name_lower, "python");
        assert_eq!(res[0].kind, MatchKind::Exact);
        assert_eq!(entries[res[1].pkg_idx].name_lower, "python-pip");
        assert_eq!(res[1].kind, MatchKind::Prefix);
    }

    #[test]
    fn handles_typos_and_transpositions() {
        let entries = idx(&["firefox", "discord", "obsidian", "neovim", "htop"]);
        let r1 = search_packages(&entries, "friefox");
        assert_eq!(entries[r1[0].pkg_idx].name_lower, "firefox");
        assert_eq!(r1[0].kind, MatchKind::Fuzzy);

        let r2 = search_packages(&entries, "discrod");
        assert_eq!(entries[r2[0].pkg_idx].name_lower, "discord");

        let r3 = search_packages(&entries, "pyton");
        assert!(r3.is_empty());

        let r4 = search_packages(&entries, "obsidain");
        assert_eq!(entries[r4[0].pkg_idx].name_lower, "obsidian");
    }

    #[test]
    fn handles_subsequence_and_multi_token() {
        let entries = idx(&["firefox-esr", "libgtk-3", "gtk4-docs", "pacman"]);
        let r1 = search_packages(&entries, "pmn");
        assert_eq!(entries[r1[0].pkg_idx].name_lower, "pacman");

        let r2 = search_packages(&entries, "lib gtk");
        assert_eq!(entries[r2[0].pkg_idx].name_lower, "libgtk-3");
    }
}
