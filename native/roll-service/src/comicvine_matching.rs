//! ComicVine candidate discovery and explainable matching.
//!
//! This module owns the matching heuristics described in #5434: title-tolerant
//! candidate discovery, explainable scoring, and partial series-level match
//! planning; the shared issue-label normalization lives in the [`labels`]
//! submodule. It is pure logic over in-memory fixtures so tests can exercise
//! the acceptance contract without provider I/O.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

mod labels;

pub use labels::{
    compare_issue_labels, compare_normalized_issue_labels, normalize_issue_label, LabelKind,
    LabelMatch, NormalizedIssueLabel,
};

/// A locally owned issue that needs a ComicVine candidate.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MatchIssue {
    pub issue_id: i32,
    pub series_name: String,
    pub issue_number: String,
    pub publisher: Option<String>,
    pub start_year: Option<i32>,
    /// Optional explicit hints. These never restrict explicit user confirmation;
    /// they only help discovery rank candidates.
    pub volume_hint_ids: Vec<i32>,
    pub aliases: Vec<String>,
    /// CBL/source volume IDs known to belong to this series.
    pub source_volume_ids: Vec<i32>,
}

/// A ComicVine issue row available for matching.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProviderIssue {
    pub comicvine_issue_id: i32,
    pub comicvine_volume_id: i32,
    pub volume_name: String,
    pub publisher: Option<String>,
    pub start_year: Option<i32>,
    pub issue_number: Option<String>,
    pub issue_name: Option<String>,
    pub aliases: Vec<String>,
}

/// A volume-level candidate discovered for a series.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct VolumeCandidate {
    pub comicvine_volume_id: i32,
    pub volume_name: String,
    pub publisher: Option<String>,
    pub start_year: Option<i32>,
    pub score: f64,
    pub evidence: Vec<String>,
}

/// A match decision for one issue against a provider issue.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct IssueMatch {
    pub issue_id: i32,
    pub comicvine_issue_id: i32,
    pub comicvine_volume_id: i32,
    pub score: f64,
    pub evidence: Vec<String>,
}

/// An issue that could not be matched unambiguously.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct UnmatchedIssue {
    pub issue_id: i32,
    pub issue_number: String,
    pub reason: String,
    pub next_steps: Vec<String>,
}

/// Partial series-level match result for one volume.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PartialSeriesMatch {
    pub volume: VolumeCandidate,
    pub matched: Vec<IssueMatch>,
    pub unmatched: Vec<UnmatchedIssue>,
    pub actionable_reason: String,
}

const EXACT_TITLE_BONUS: f64 = 0.22;
const FUZZY_TITLE_WEIGHT: f64 = 0.22;
const ISSUE_LABEL_EXACT: f64 = 0.34;
const ISSUE_LABEL_EQUIVALENT: f64 = 0.28;
const PUBLISHER_MATCH: f64 = 0.08;
const YEAR_MATCH: f64 = 0.05;
const YEAR_ADJACENT: f64 = 0.02;
const SIBLING_VOLUME_BONUS: f64 = 0.25;
const SOURCE_VOLUME_BONUS: f64 = 0.20;
const ALIAS_BONUS: f64 = 0.12;
const PUBLISHER_CONFLICT: f64 = -0.10;
const AMBIGUITY_MARGIN: f64 = 0.08;

fn normalize_ws(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn normalize_title(value: &str) -> String {
    let lowered = normalize_ws(&value.to_lowercase().replace('&', " and "));
    let mut out = String::with_capacity(lowered.len());
    let mut prev_space = false;
    for ch in lowered.chars() {
        let mapped = if ch.is_alphanumeric() { ch } else { ' ' };
        if mapped == ' ' {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(mapped);
            prev_space = false;
        }
    }
    let spaced = out.trim().to_string();
    compact_acronym_tokens(&spaced)
}

/// Collapse runs of single-character tokens produced by punctuation-separated
/// acronyms: "b p r d" -> "bprd", but keep normal words separated.
fn compact_acronym_tokens(value: &str) -> String {
    let tokens: Vec<&str> = value.split_whitespace().collect();
    if tokens.is_empty() {
        return String::new();
    }
    let mut out = String::new();
    let mut i = 0;
    while i < tokens.len() {
        let is_single = tokens[i].chars().count() == 1;
        if is_single {
            let start = i;
            while i < tokens.len() && tokens[i].chars().count() == 1 {
                i += 1;
            }
            let run_len = i - start;
            if run_len >= 2 {
                if !out.is_empty() {
                    out.push(' ');
                }
                for t in &tokens[start..i] {
                    out.push_str(t);
                }
            } else {
                if !out.is_empty() {
                    out.push(' ');
                }
                out.push_str(tokens[start]);
            }
        } else {
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(tokens[i]);
            i += 1;
        }
    }
    out
}

fn compact_title(value: &str) -> String {
    normalize_title(value).replace(' ', "")
}

fn title_tokens(value: &str) -> BTreeSet<String> {
    normalize_title(value)
        .split_whitespace()
        .filter(|t| !t.is_empty())
        .map(|t| t.to_string())
        .collect()
}

/// Explainable token/character similarity for two series titles.
///
/// Public so callers that already hold provider JSON (for example ComicVine
/// discovery results) can report the same similarity the discovery scorer
/// uses, instead of reimplementing a second, drifting comparison.
pub fn title_similarity(a: &str, b: &str) -> f64 {
    dice_coefficient(a, b)
}

fn dice_coefficient(a: &str, b: &str) -> f64 {
    let na = normalize_title(a);
    let nb = normalize_title(b);
    if na.is_empty() || nb.is_empty() {
        return 0.0;
    }
    if na == nb {
        return 1.0;
    }
    let ca = compact_title(a);
    let cb = compact_title(b);
    if !ca.is_empty() && ca == cb {
        return 1.0;
    }
    let ta = title_tokens(a);
    let tb = title_tokens(b);
    if ta.is_empty() || tb.is_empty() {
        return 0.0;
    }
    let intersection = ta.intersection(&tb).count() as f64;
    let token_score = (2.0 * intersection) / (ta.len() as f64 + tb.len() as f64);
    // Also score by character bigrams on compact form for acronym/punctuation variance.
    let bigram_score = bigram_dice(&ca, &cb);
    token_score.max(bigram_score)
}

fn bigram_dice(a: &str, b: &str) -> f64 {
    fn bigrams(s: &str) -> Vec<String> {
        let chars: Vec<char> = s.chars().collect();
        if chars.len() < 2 {
            return vec![s.to_string()];
        }
        chars.windows(2).map(|w| w.iter().collect()).collect()
    }
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    if a == b {
        return 1.0;
    }
    let ba = bigrams(a);
    let bb = bigrams(b);
    let ba_owned = ba;
    let bb_owned = bb;
    let mut map: BTreeMap<String, usize> = BTreeMap::new();
    for bg in &ba_owned {
        *map.entry(bg.clone()).or_insert(0) += 1;
    }
    let mut inter = 0usize;
    for bg in &bb_owned {
        if let Some(c) = map.get_mut(bg) {
            if *c > 0 {
                *c -= 1;
                inter += 1;
            }
        }
    }
    (2.0 * inter as f64) / (ba_owned.len() as f64 + bb_owned.len() as f64)
}

fn normalized_publisher(value: &str) -> String {
    normalize_title(value)
}

pub fn discover_volume_candidates(
    issue: &MatchIssue,
    provider_issues: &[ProviderIssue],
) -> Vec<VolumeCandidate> {
    let mut by_volume: BTreeMap<i32, Vec<&ProviderIssue>> = BTreeMap::new();
    for row in provider_issues {
        by_volume
            .entry(row.comicvine_volume_id)
            .or_default()
            .push(row);
    }
    let mut out = Vec::new();
    for (volume_id, rows) in by_volume {
        let Some(first) = rows.first() else { continue };
        let mut score = 0.0;
        let mut evidence = Vec::new();

        let mut best_title = 0.0f64;
        let mut best_title_name = first.volume_name.clone();
        let mut title_exact = false;
        let names_to_check: Vec<String> = std::iter::once(first.volume_name.clone())
            .chain(first.aliases.clone())
            .collect();
        for name in &names_to_check {
            let sim = dice_coefficient(&issue.series_name, name);
            if sim > best_title {
                best_title = sim;
                best_title_name = name.clone();
            }
            if normalize_title(&issue.series_name) == normalize_title(name) {
                title_exact = true;
            }
        }
        for alias in &issue.aliases {
            for name in &names_to_check {
                let sim = dice_coefficient(alias, name);
                if sim > best_title {
                    best_title = sim;
                    best_title_name = name.clone();
                }
                if normalize_title(alias) == normalize_title(name) {
                    title_exact = true;
                }
            }
        }

        if title_exact {
            score += EXACT_TITLE_BONUS;
            evidence.push(format!("exact title match: {}", best_title_name));
        } else if best_title >= 0.45 {
            let bonus = FUZZY_TITLE_WEIGHT * best_title;
            score += bonus;
            evidence.push(format!(
                "fuzzy title match {:.0}%: {}",
                best_title * 100.0,
                best_title_name
            ));
        }

        if issue.volume_hint_ids.contains(&volume_id) {
            score += SIBLING_VOLUME_BONUS;
            evidence.push("confirmed sibling issue is in this volume".to_string());
        }
        if issue.source_volume_ids.contains(&volume_id) {
            score += SOURCE_VOLUME_BONUS;
            evidence.push("CBL/source volume hint matches".to_string());
        }
        let alias_hit = issue.aliases.iter().any(|a| {
            names_to_check
                .iter()
                .any(|n| normalize_title(a) == normalize_title(n))
        });
        if alias_hit {
            score += ALIAS_BONUS;
            evidence.push("known alias matches volume name".to_string());
        }

        if let (Some(lp), Some(pp)) = (&issue.publisher, &first.publisher) {
            if normalized_publisher(lp) == normalized_publisher(pp) {
                score += PUBLISHER_MATCH;
                evidence.push(format!("publisher matches: {}", pp));
            } else if best_title < 0.80 {
                score += PUBLISHER_CONFLICT;
                evidence.push(format!("publisher differs: local={} provider={}", lp, pp));
            }
        }
        if let (Some(ly), Some(py)) = (issue.start_year, first.start_year) {
            if ly == py {
                score += YEAR_MATCH;
                evidence.push(format!("start year matches: {py}"));
            } else if (ly - py).abs() <= 1 {
                score += YEAR_ADJACENT;
                evidence.push(format!("start year adjacent: local={ly} provider={py}"));
            }
        }

        let has_issue_label_evidence = rows.iter().any(|r| {
            let Some(pn) = r.issue_number.as_deref().or(r.issue_name.as_deref()) else {
                return false;
            };
            compare_issue_labels(&issue.issue_number, pn) != LabelMatch::None
        });
        if has_issue_label_evidence {
            evidence.push(format!(
                "issue label {} present on volume",
                issue.issue_number
            ));
        }

        // Do not surface volumes with no meaningful evidence.
        if score <= 0.0 && !has_issue_label_evidence {
            continue;
        }
        // If only issue label matched but title/publisher/year/hints gave nothing,
        // keep it only when there is at least some series-title signal.
        if score <= 0.0 && has_issue_label_evidence {
            if best_title >= 0.35 {
                score = 0.05;
                evidence.push(
                    "weak candidate: issue label exists but series evidence is weak".to_string(),
                );
            } else {
                continue;
            }
        }

        out.push(VolumeCandidate {
            comicvine_volume_id: volume_id,
            volume_name: first.volume_name.clone(),
            publisher: first.publisher.clone(),
            start_year: first.start_year,
            score: (score * 10000.0).round() / 10000.0,
            evidence,
        });
    }
    out.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.comicvine_volume_id.cmp(&b.comicvine_volume_id))
    });
    out
}

pub fn match_issue_in_volume(
    issue: &MatchIssue,
    volume_id: i32,
    provider_issues: &[ProviderIssue],
) -> Result<IssueMatch, UnmatchedIssue> {
    let mut candidates: Vec<IssueMatch> = Vec::new();
    for row in provider_issues
        .iter()
        .filter(|r| r.comicvine_volume_id == volume_id)
    {
        let mut best = LabelMatch::None;
        let mut evidence = Vec::new();
        if let Some(num) = row.issue_number.as_deref() {
            let m = compare_issue_labels(&issue.issue_number, num);
            if m != LabelMatch::None {
                best = m;
                evidence.push(format!(
                    "issue number match: local={} provider={}",
                    issue.issue_number, num
                ));
            }
        }
        if best == LabelMatch::None {
            if let Some(name) = row.issue_name.as_deref() {
                let m = compare_issue_labels(&issue.issue_number, name);
                if m != LabelMatch::None {
                    best = m;
                    evidence.push(format!(
                        "issue name match: local={} provider={}",
                        issue.issue_number, name
                    ));
                }
            }
        }
        let score = match best {
            LabelMatch::Exact => ISSUE_LABEL_EXACT,
            LabelMatch::Equivalent => ISSUE_LABEL_EQUIVALENT,
            LabelMatch::None => continue,
        };
        if best == LabelMatch::Equivalent {
            evidence.push("equivalent issue label normalization".to_string());
        }
        candidates.push(IssueMatch {
            issue_id: issue.issue_id,
            comicvine_issue_id: row.comicvine_issue_id,
            comicvine_volume_id: volume_id,
            score,
            evidence,
        });
    }
    candidates.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.comicvine_issue_id.cmp(&b.comicvine_issue_id))
    });
    match candidates.as_slice() {
        [] => {
            let reason = format!(
                "volume {} found but issue {} not on it",
                volume_id, issue.issue_number
            );
            Err(UnmatchedIssue {
                issue_id: issue.issue_id,
                issue_number: issue.issue_number.clone(),
                reason,
                next_steps: default_next_steps(&issue.series_name),
            })
        }
        [one] => Ok(one.clone()),
        [first, second, ..] => {
            if first.score - second.score >= AMBIGUITY_MARGIN {
                Ok(first.clone())
            } else {
                Err(UnmatchedIssue {
                    issue_id: issue.issue_id,
                    issue_number: issue.issue_number.clone(),
                    reason: format!(
                        "ambiguous issue match for {} in volume {}: candidates {} and {}",
                        issue.issue_number,
                        volume_id,
                        first.comicvine_issue_id,
                        second.comicvine_issue_id
                    ),
                    next_steps: default_next_steps(&issue.series_name),
                })
            }
        }
    }
}

fn default_next_steps(series_name: &str) -> Vec<String> {
    vec![
        format!(
            "Search by a different name (try an alias for \"{}\")",
            series_name
        ),
        "Paste a ComicVine volume or issue URL".to_string(),
        "Map the issue manually from its exact comic in Queue".to_string(),
    ]
}

pub fn plan_partial_series_match(
    issues: &[MatchIssue],
    provider_issues: &[ProviderIssue],
) -> Vec<PartialSeriesMatch> {
    if issues.is_empty() {
        return Vec::new();
    }
    let representative = &issues[0];
    let volume_candidates = discover_volume_candidates(representative, provider_issues);
    let mut plans = Vec::new();
    for volume in volume_candidates {
        let mut matched = Vec::new();
        let mut unmatched = Vec::new();
        for issue in issues {
            match match_issue_in_volume(issue, volume.comicvine_volume_id, provider_issues) {
                Ok(m) => matched.push(m),
                Err(u) => unmatched.push(u),
            }
        }
        if matched.is_empty()
            && unmatched.iter().all(|u| u.reason.contains("not on it"))
            && volume.score < 0.15
        {
            continue;
        }
        let actionable_reason = if unmatched.is_empty() {
            format!(
                "All {} issue(s) matched unambiguously in {} (volume {}).",
                matched.len(),
                volume.volume_name,
                volume.comicvine_volume_id
            )
        } else if !matched.is_empty() {
            format!(
                "Partial match in {} (volume {}): {} matched, {} need review.",
                volume.volume_name,
                volume.comicvine_volume_id,
                matched.len(),
                unmatched.len()
            )
        } else {
            format!(
                "No unambiguous issue matches in {} (volume {}): {} issue(s) need review.",
                volume.volume_name,
                volume.comicvine_volume_id,
                unmatched.len()
            )
        };
        plans.push(PartialSeriesMatch {
            volume,
            matched,
            unmatched,
            actionable_reason,
        });
    }
    plans
}

/// Evidence that makes one volume safe to present as a clear match.
///
/// Fuzzy title similarity, publisher/year and issue labels are partial evidence:
/// they narrow the list but still require the reader to choose deliberately.
fn has_strong_discovery_evidence(candidate: &VolumeCandidate) -> bool {
    candidate.evidence.iter().any(|token| {
        token.starts_with("exact title match")
            || token.contains("confirmed sibling issue")
            || token.contains("CBL/source volume")
            || token.contains("known alias matches")
    })
}

/// Explain a ranked discovery result for a mapping surface.
///
/// Returns `None` only when one candidate carries strong evidence and the
/// reader may select it. When discovery found nothing, when the top two
/// candidates are effectively tied, or when the only candidate is a partial
/// (fuzzy title, publisher/year, or issue-label) match, the returned
/// [`UnmatchedIssue`] names the reason and the next steps. A tie can only be
/// resolved by an explicit reader selection, never by auto-confirmation.
pub fn explain_discovery(
    issue: &MatchIssue,
    candidates: &[VolumeCandidate],
) -> Option<UnmatchedIssue> {
    match candidates {
        [] => Some(UnmatchedIssue {
            issue_id: issue.issue_id,
            issue_number: issue.issue_number.clone(),
            reason: format!(
                "no ComicVine volume was found for \"{}\" from the title, known aliases, CBL source volume IDs, publisher/start year, or a confirmed sibling volume",
                issue.series_name
            ),
            next_steps: default_next_steps(&issue.series_name),
        }),
        [first, second, ..] if first.score - second.score < AMBIGUITY_MARGIN => {
            Some(UnmatchedIssue {
                issue_id: issue.issue_id,
                issue_number: issue.issue_number.clone(),
                reason: format!(
                    "two equally plausible volume candidates for \"{}\": {} (volume {}) and {} (volume {}); choose one explicitly",
                    issue.series_name,
                    first.volume_name,
                    first.comicvine_volume_id,
                    second.volume_name,
                    second.comicvine_volume_id
                ),
                next_steps: vec![
                    "Select the intended volume deliberately; equally plausible candidates are never confirmed automatically".to_string(),
                    "Search by a different name or paste a ComicVine volume URL to disambiguate".to_string(),
                ],
            })
        }
        [first] if !has_strong_discovery_evidence(first) => Some(UnmatchedIssue {
            issue_id: issue.issue_id,
            issue_number: issue.issue_number.clone(),
            reason: format!(
                "only a partial volume candidate was found for \"{}\": {} (volume {}) is ranked by {}; review it before confirming",
                issue.series_name,
                first.volume_name,
                first.comicvine_volume_id,
                if first.evidence.is_empty() {
                    "weak evidence".to_string()
                } else {
                    first.evidence.join("; ")
                }
            ),
            next_steps: default_next_steps(&issue.series_name),
        }),
        _ => None,
    }
}

pub fn explain_no_match(issue: &MatchIssue, provider_issues: &[ProviderIssue]) -> UnmatchedIssue {
    let volumes = discover_volume_candidates(issue, provider_issues);
    if volumes.is_empty() {
        return UnmatchedIssue {
            issue_id: issue.issue_id,
            issue_number: issue.issue_number.clone(),
            reason: format!("no volume found for title \"{}\"", issue.series_name),
            next_steps: default_next_steps(&issue.series_name),
        };
    }
    let best = &volumes[0];
    match match_issue_in_volume(issue, best.comicvine_volume_id, provider_issues) {
        Ok(_) => UnmatchedIssue {
            issue_id: issue.issue_id,
            issue_number: issue.issue_number.clone(),
            reason: "candidate found but requires explicit confirmation".to_string(),
            next_steps: default_next_steps(&issue.series_name),
        },
        Err(u) => u,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn issue(id: i32, series: &str, number: &str) -> MatchIssue {
        MatchIssue {
            issue_id: id,
            series_name: series.to_string(),
            issue_number: number.to_string(),
            publisher: None,
            start_year: None,
            volume_hint_ids: vec![],
            aliases: vec![],
            source_volume_ids: vec![],
        }
    }

    fn provider(id: i32, volume_id: i32, volume: &str, number: &str) -> ProviderIssue {
        ProviderIssue {
            comicvine_issue_id: id,
            comicvine_volume_id: volume_id,
            volume_name: volume.to_string(),
            publisher: None,
            start_year: None,
            issue_number: Some(number.to_string()),
            issue_name: None,
            aliases: vec![],
        }
    }

    #[test]
    fn mismatched_series_name_uses_fuzzy_title_and_alias() {
        let mut local = issue(1, "BPRD", "1");
        local.aliases.push("B.P.R.D.".to_string());
        let providers = vec![provider(100, 10, "B.P.R.D.", "1")];
        let volumes = discover_volume_candidates(&local, &providers);
        assert!(!volumes.is_empty());
        assert_eq!(volumes[0].comicvine_volume_id, 10);
        assert!(volumes[0]
            .evidence
            .iter()
            .any(|e| e.contains("fuzzy title") || e.contains("alias")));
    }

    #[test]
    fn variant_label_matches_in_volume() {
        let local = issue(1, "Hulk", "1.MU");
        let providers = vec![provider(200, 20, "Hulk", "1.MU")];
        let m = match_issue_in_volume(&local, 20, &providers).expect("match");
        assert_eq!(m.comicvine_issue_id, 200);
    }

    #[test]
    fn mixed_volume_series_produces_partial_match() {
        let issues = vec![
            issue(1, "Saga", "1"),
            issue(2, "Saga", "2"),
            issue(3, "Saga", "3"),
        ];
        let providers = vec![
            provider(101, 30, "Saga", "1"),
            provider(102, 30, "Saga", "2"),
            // issue 3 missing from volume 30
        ];
        let plans = plan_partial_series_match(&issues, &providers);
        assert!(!plans.is_empty());
        let plan = &plans[0];
        assert_eq!(plan.matched.len(), 2);
        assert_eq!(plan.unmatched.len(), 1);
        assert!(plan.actionable_reason.contains("Partial match"));
        assert!(plan.unmatched[0].reason.contains("not on it"));
    }

    #[test]
    fn ambiguous_issue_match_is_never_returned() {
        // #5434 safety rule: two equally plausible provider issues must stay
        // in the review bucket instead of being auto-confirmed.
        let local = issue(1, "Saga", "1");
        let providers = vec![
            provider(101, 30, "Saga", "1"),
            provider(102, 30, "Saga", "1"),
        ];

        let unmatched = match_issue_in_volume(&local, 30, &providers)
            .expect_err("equal-label candidates must stay ambiguous");
        assert!(unmatched.reason.contains("ambiguous"));

        let plans = plan_partial_series_match(&[local], &providers);
        let plan = plans.first().expect("volume candidate is discovered");
        assert!(plan.matched.is_empty());
        assert_eq!(plan.unmatched.len(), 1);
        assert!(plan.unmatched[0].reason.contains("ambiguous"));
    }

    #[test]
    fn explain_no_match_is_actionable() {
        let local = issue(1, "Totally Unknown Series", "1");
        let providers = vec![provider(100, 10, "Different", "1")];
        let u = explain_no_match(&local, &providers);
        assert!(u.reason.contains("no volume found"));
        assert!(!u.next_steps.is_empty());
        assert!(u
            .next_steps
            .iter()
            .any(|s| s.to_lowercase().contains("different name")));
        assert!(u
            .next_steps
            .iter()
            .any(|s| s.to_lowercase().contains("url")));
        assert!(u
            .next_steps
            .iter()
            .any(|s| s.to_lowercase().contains("manual")));
    }

    #[test]
    fn volume_found_but_issue_missing_gives_actionable_reason() {
        let local = issue(1, "Saga", "1.MU");
        let providers = vec![
            provider(101, 30, "Saga", "1"),
            provider(102, 30, "Saga", "2"),
        ];
        let u = explain_no_match(&local, &providers);
        assert!(u.reason.contains("volume"));
        assert!(u.reason.contains("1.MU"));
        assert!(u.reason.contains("not on it"));
        assert!(!u.next_steps.is_empty());
    }

    #[test]
    fn bprd_hellboy_real_case_mismatched_name_maps() {
        // #4667/#4651 real cases: local naming often differs from ComicVine.
        // B.P.R.D. Hell on Earth #105-106 are A Cold Day in Hell parts 1-2.
        let mut i105 = issue(1051, "B.P.R.D. Hell on Earth", "105");
        i105.aliases = vec![
            "BPRD: Hell on Earth".to_string(),
            "B.P.R.D.: Hell on Earth".to_string(),
        ];
        let mut i106 = issue(1052, "B.P.R.D. Hell on Earth", "106");
        i106.aliases = i105.aliases.clone();
        let providers = vec![
            ProviderIssue {
                comicvine_issue_id: 391845,
                comicvine_volume_id: 4050_31409,
                volume_name: "B.P.R.D.: Hell on Earth".to_string(),
                publisher: Some("Dark Horse Comics".to_string()),
                start_year: Some(2010),
                issue_number: Some("105".to_string()),
                issue_name: Some("A Cold Day in Hell, Part 1".to_string()),
                aliases: vec![],
            },
            ProviderIssue {
                comicvine_issue_id: 397545,
                comicvine_volume_id: 4050_31409,
                volume_name: "B.P.R.D.: Hell on Earth".to_string(),
                publisher: Some("Dark Horse Comics".to_string()),
                start_year: Some(2010),
                issue_number: Some("106".to_string()),
                issue_name: Some("A Cold Day in Hell, Part 2".to_string()),
                aliases: vec![],
            },
        ];
        let plans = plan_partial_series_match(&[i105, i106], &providers);
        assert!(!plans.is_empty(), "should find a volume candidate");
        let plan = plans
            .iter()
            .find(|p| p.volume.comicvine_volume_id == 4050_31409)
            .expect("BPRD volume");
        assert_eq!(
            plan.matched.len(),
            2,
            "both issues should match: {:?}",
            plan.unmatched
        );
        assert!(plan.unmatched.is_empty());
    }

    #[test]
    fn hellboy_mismatched_series_name_alias_maps() {
        let mut local = issue(1, "Hellboy", "1");
        local
            .aliases
            .push("Hellboy: Seed of Destruction".to_string());
        let providers = vec![ProviderIssue {
            comicvine_issue_id: 9001,
            comicvine_volume_id: 501,
            volume_name: "Hellboy: Seed of Destruction".to_string(),
            publisher: Some("Dark Horse Comics".to_string()),
            start_year: Some(1994),
            issue_number: Some("1".to_string()),
            issue_name: None,
            aliases: vec![],
        }];
        let volumes = discover_volume_candidates(&local, &providers);
        assert!(!volumes.is_empty());
        assert_eq!(volumes[0].comicvine_volume_id, 501);
        let m = match_issue_in_volume(&local, 501, &providers).expect("issue match");
        assert_eq!(m.comicvine_issue_id, 9001);
    }

    #[test]
    fn confirmed_sibling_volume_outranks_an_unrelated_title() {
        // #6348: the local series name does not resemble the provider volume,
        // but an already-confirmed sibling issue points at it.
        let mut local = issue(1, "My X-Men reading run", "1");
        local.volume_hint_ids = vec![777];
        let providers = vec![
            ProviderIssue {
                comicvine_issue_id: 1,
                comicvine_volume_id: 777,
                volume_name: "Uncanny X-Men".to_string(),
                publisher: Some("Marvel".to_string()),
                start_year: Some(1981),
                issue_number: Some("1".to_string()),
                issue_name: None,
                aliases: vec![],
            },
            provider(2, 888, "Completely Different", "1"),
        ];
        let candidates = discover_volume_candidates(&local, &providers);
        assert_eq!(candidates[0].comicvine_volume_id, 777);
        assert!(candidates[0]
            .evidence
            .iter()
            .any(|e| e.contains("confirmed sibling")));
    }

    #[test]
    fn cbl_source_volume_id_and_publisher_year_are_explainable() {
        let mut local = issue(1, "X-Men — Legacy", "1");
        local.source_volume_ids = vec![4050];
        local.publisher = Some("Marvel".to_string());
        local.start_year = Some(2008);
        let providers = vec![ProviderIssue {
            comicvine_issue_id: 1,
            comicvine_volume_id: 4050,
            volume_name: "X-Men: Legacy".to_string(),
            publisher: Some("Marvel".to_string()),
            start_year: Some(2008),
            issue_number: Some("1".to_string()),
            issue_name: None,
            aliases: vec![],
        }];
        let candidates = discover_volume_candidates(&local, &providers);
        let candidate = &candidates[0];
        assert!(candidate
            .evidence
            .iter()
            .any(|e| e.contains("CBL/source volume")));
        assert!(candidate
            .evidence
            .iter()
            .any(|e| e.contains("publisher matches")));
        assert!(candidate
            .evidence
            .iter()
            .any(|e| e.contains("start year matches")));
        // Punctuation differences still produce fuzzy title credit.
        assert!(candidate
            .evidence
            .iter()
            .any(|e| e.contains("fuzzy title match") || e.contains("exact title")));
    }

    #[test]
    fn fuzzy_title_credit_is_partial_and_explained() {
        let local = issue(1, "Saga Deluxe", "1");
        let providers = vec![provider(1, 30, "Saga", "1")];
        let candidates = discover_volume_candidates(&local, &providers);
        let candidate = candidates.first().expect("fuzzy candidate");
        assert!(candidate.score > 0.0);
        assert!(candidate.score < EXACT_TITLE_BONUS);
        assert!(candidate
            .evidence
            .iter()
            .any(|e| e.contains("fuzzy title match")));
    }

    #[test]
    fn discovery_explanation_is_actionable_and_never_ties_silently() {
        let local = issue(1, "Mystery", "1");
        let empty = explain_discovery(&local, &[]).expect("no-match explanation");
        assert!(empty.reason.contains("no ComicVine volume"));
        assert!(empty
            .next_steps
            .iter()
            .any(|step| step.to_lowercase().contains("url")));

        let tie = vec![
            VolumeCandidate {
                comicvine_volume_id: 1,
                volume_name: "Mystery".to_string(),
                publisher: None,
                start_year: None,
                score: 0.5,
                evidence: vec![],
            },
            VolumeCandidate {
                comicvine_volume_id: 2,
                volume_name: "Mystery".to_string(),
                publisher: None,
                start_year: None,
                score: 0.45,
                evidence: vec![],
            },
        ];
        let explained = explain_discovery(&local, &tie).expect("tie explanation");
        assert!(explained.reason.contains("equally plausible"));
        assert!(explained
            .next_steps
            .iter()
            .any(|step| step.contains("never confirmed automatically")));

        let clear = vec![VolumeCandidate {
            comicvine_volume_id: 1,
            volume_name: "Mystery".to_string(),
            publisher: None,
            start_year: None,
            score: 0.9,
            evidence: vec!["exact title match: Mystery".to_string()],
        }];
        assert!(explain_discovery(&local, &clear).is_none());
    }

    #[test]
    fn single_partial_candidate_is_explained_but_still_selectable() {
        let local = issue(1, "Saga Deluxe", "1");
        let partial = vec![VolumeCandidate {
            comicvine_volume_id: 30,
            volume_name: "Saga".to_string(),
            publisher: Some("Image Comics".to_string()),
            start_year: Some(2012),
            score: 0.15,
            evidence: vec!["fuzzy title match 55%: Saga".to_string()],
        }];
        let explained = explain_discovery(&local, &partial)
            .expect("a fuzzy-only candidate is a partial result, not a safe match");
        assert!(explained.reason.contains("partial volume candidate"));
        assert!(explained.reason.contains("Saga"));
        assert!(explained
            .next_steps
            .iter()
            .any(|step| step.to_lowercase().contains("different name")));
        assert!(explained
            .next_steps
            .iter()
            .any(|step| step.to_lowercase().contains("url")));
        assert!(explained
            .next_steps
            .iter()
            .any(|step| step.to_lowercase().contains("manual")));
    }

    #[test]
    fn variant_label_fixture_point_one_fraction_annual() {
        let providers = vec![
            provider(201, 40, "Spider-Man", "1.MU"),
            provider(202, 40, "Spider-Man", "0.5"),
            provider(203, 40, "Spider-Man", "Annual 1"),
        ];
        let m1 = match_issue_in_volume(&issue(1, "Spider-Man", "1.MU"), 40, &providers)
            .expect("point one");
        assert_eq!(m1.comicvine_issue_id, 201);
        let m2 =
            match_issue_in_volume(&issue(2, "Spider-Man", "½"), 40, &providers).expect("fraction");
        assert_eq!(m2.comicvine_issue_id, 202);
        let m3 = match_issue_in_volume(&issue(3, "Spider-Man", "Annual #1"), 40, &providers)
            .expect("annual");
        assert_eq!(m3.comicvine_issue_id, 203);
    }
}
