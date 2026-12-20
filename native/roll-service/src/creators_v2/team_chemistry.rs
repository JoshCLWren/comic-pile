//! Creator team chemistry.

use super::*;

// ---------------------------------------------------------------------------
// Team chemistry
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub(super) struct TeamInputs {
    pub(super) eligible_issue_creators: BTreeMap<i64, BTreeMap<i64, BTreeSet<String>>>,
    pub(super) display_names: HashMap<i64, String>,
    pub(super) baseline_ratings: HashMap<i64, BTreeMap<i64, f64>>,
}

pub(super) fn team_inputs(library: &CreatorLibrary) -> TeamInputs {
    let mut eligible_issue_creators: BTreeMap<i64, BTreeMap<i64, BTreeSet<String>>> =
        BTreeMap::new();
    let mut display_names: HashMap<i64, String> = HashMap::new();
    let mut baseline_ratings: HashMap<i64, BTreeMap<i64, f64>> = HashMap::new();
    for issue in &library.issues {
        let Some(rating) = library.ratings.get(&issue.id).copied() else {
            continue;
        };
        let Some(credits) = library.credits.get(&issue.id) else {
            continue;
        };
        let mut members: BTreeMap<i64, BTreeSet<String>> = BTreeMap::new();
        for credit in credits {
            display_names
                .entry(credit.external_id)
                .or_insert_with(|| credit.display_name.clone());
            if credit
                .roles
                .iter()
                .any(|role| HEADLINE_ROLES.contains(&role.as_str()))
            {
                baseline_ratings
                    .entry(credit.external_id)
                    .or_default()
                    .entry(issue.id)
                    .or_insert(rating);
            }
            let eligible: BTreeSet<String> = credit
                .roles
                .iter()
                .filter(|role| TEAM_ELIGIBLE_ROLES.contains(&role.as_str()))
                .cloned()
                .collect();
            if !eligible.is_empty() {
                members
                    .entry(credit.external_id)
                    .or_default()
                    .extend(eligible);
            }
        }
        if members.len() >= 2 {
            eligible_issue_creators.insert(issue.id, members);
        }
    }
    TeamInputs {
        eligible_issue_creators,
        display_names,
        baseline_ratings,
    }
}

pub(super) fn team_distribution(ratings: &[f64]) -> BTreeMap<String, i64> {
    let mut counts: Vec<(String, i64)> = Vec::new();
    for rating in ratings {
        let key = distribution_key(*rating);
        if let Some(entry) = counts.iter_mut().find(|entry| entry.0 == key) {
            entry.1 += 1;
        } else {
            counts.push((key, 1));
        }
    }
    counts.sort_by(|a, b| {
        let a_value: f64 = a.0.parse().unwrap_or(0.0);
        let b_value: f64 = b.0.parse().unwrap_or(0.0);
        b_value.partial_cmp(&a_value).unwrap_or(Ordering::Equal)
    });
    counts.into_iter().collect()
}

pub(super) fn team_issue_refs(
    library: &CreatorLibrary,
    issue_ids: &BTreeSet<i64>,
) -> Vec<CreatorTeamIssueRef> {
    let mut entries: Vec<(String, String, i64, i64, CreatorTeamIssueRef)> = issue_ids
        .iter()
        .copied()
        .filter_map(|id| library.issue(id).map(|issue| (id, issue)))
        .map(|(id, issue)| {
            (
                issue.thread_title.to_lowercase(),
                issue.thread_title.clone(),
                issue.thread_id,
                id,
                CreatorTeamIssueRef {
                    issue_id: id,
                    thread_id: issue.thread_id,
                    thread_title: issue.thread_title.clone(),
                    issue_number: issue.issue_number.clone(),
                    effective_rating: library.ratings.get(&id).copied(),
                    status: if library.ratings.contains_key(&id) {
                        "read"
                    } else {
                        "unread"
                    }
                    .to_string(),
                },
            )
        })
        .collect();
    entries.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then(a.1.cmp(&b.1))
            .then(a.2.cmp(&b.2))
            .then(a.3.cmp(&b.3))
    });
    entries
        .into_iter()
        .take(MAX_ISSUE_REFS)
        .map(|entry| entry.4)
        .collect()
}

pub(super) type RankedTeamPair<'a> = (f64, usize, (i64, i64), &'a BTreeSet<i64>);

pub(super) fn build_team_chemistry(library: &CreatorLibrary) -> CreatorTeamChemistryResponse {
    let inputs = team_inputs(library);
    let mut pair_issues: BTreeMap<(i64, i64), BTreeSet<i64>> = BTreeMap::new();
    for (issue_id, members) in &inputs.eligible_issue_creators {
        let ids: Vec<i64> = members.keys().copied().collect();
        for first in 0..ids.len() {
            for second in (first + 1)..ids.len() {
                pair_issues
                    .entry((ids[first], ids[second]))
                    .or_default()
                    .insert(*issue_id);
            }
        }
    }
    let qualifying: Vec<(&(i64, i64), &BTreeSet<i64>)> = pair_issues
        .iter()
        .filter(|(_, issues)| issues.len() >= MIN_SHARED_TEAM_SAMPLE)
        .collect();

    let mut ranked: Vec<RankedTeamPair<'_>> = qualifying
        .iter()
        .map(|(pair, issues)| {
            let ratings: Vec<f64> = issues
                .iter()
                .filter_map(|id| library.ratings.get(id).copied())
                .collect();
            (round2(mean(&ratings)), issues.len(), **pair, *issues)
        })
        .collect();
    ranked.sort_by(|a, b| {
        b.0.partial_cmp(&a.0)
            .unwrap_or(Ordering::Equal)
            .then(b.1.cmp(&a.1))
            .then(a.2.cmp(&b.2))
    });

    let pairs: Vec<CreatorTeamPair> = ranked
        .into_iter()
        .take(MAX_RANKED_TEAM_PAIRS)
        .map(|(shared_average, _, pair, issues)| {
            let mut members: Vec<CreatorTeamMember> = Vec::new();
            for creator_id in [pair.0, pair.1] {
                let baseline: Vec<f64> = inputs
                    .baseline_ratings
                    .get(&creator_id)
                    .into_iter()
                    .flat_map(|ratings| ratings.values().copied())
                    .collect();
                let baseline_average = (!baseline.is_empty()).then(|| round2(mean(&baseline)));
                let roles: BTreeSet<String> = issues
                    .iter()
                    .filter_map(|id| inputs.eligible_issue_creators.get(id))
                    .filter_map(|members| members.get(&creator_id))
                    .flatten()
                    .cloned()
                    .collect();
                members.push(CreatorTeamMember {
                    canonical_creator_key: format!("creator:{creator_id}"),
                    display_name: inputs
                        .display_names
                        .get(&creator_id)
                        .cloned()
                        .unwrap_or_default(),
                    roles: roles.into_iter().collect(),
                    baseline_rated_count: baseline.len() as i64,
                    difference_from_baseline: baseline_average
                        .map(|average| round2(shared_average - average)),
                    baseline_average_rating: baseline_average,
                });
            }
            let ratings: Vec<f64> = issues
                .iter()
                .filter_map(|id| library.ratings.get(id).copied())
                .collect();
            let mut series_counts: BTreeMap<i64, (String, i64)> = BTreeMap::new();
            for issue_id in issues.iter().copied() {
                if let Some(issue) = library.issue(issue_id) {
                    let entry = series_counts
                        .entry(issue.thread_id)
                        .or_insert_with(|| (issue.thread_title.clone(), 0));
                    entry.1 += 1;
                }
            }
            let mut shared_series: Vec<CreatorTeamSeriesRef> = series_counts
                .into_iter()
                .map(
                    |(thread_id, (thread_title, shared_issue_count))| CreatorTeamSeriesRef {
                        thread_id,
                        thread_title,
                        shared_issue_count,
                    },
                )
                .collect();
            shared_series.sort_by(|a, b| {
                b.shared_issue_count
                    .cmp(&a.shared_issue_count)
                    .then(
                        a.thread_title
                            .to_lowercase()
                            .cmp(&b.thread_title.to_lowercase()),
                    )
                    .then(a.thread_id.cmp(&b.thread_id))
            });
            shared_series.truncate(MAX_SHARED_SERIES);
            CreatorTeamPair {
                pair_key: format!("creator:{}|creator:{}", pair.0, pair.1),
                creators: members,
                shared_rated_issue_count: issues.len() as i64,
                shared_average_rating: Some(shared_average),
                shared_median_rating: (!ratings.is_empty()).then(|| round2(median(&ratings))),
                shared_rating_distribution: team_distribution(&ratings),
                shared_series,
                shared_issue_refs: team_issue_refs(library, issues),
                max_shared_issue_refs: MAX_ISSUE_REFS as i64,
            }
        })
        .collect();

    let rated_ids: HashSet<i64> = library.ratings.keys().copied().collect();
    let with_metadata = rated_ids
        .iter()
        .filter(|id| library.metadata_issues.contains(id))
        .count() as i64;
    CreatorTeamChemistryResponse {
        pairs,
        pairs_total: qualifying.len() as i64,
        min_shared_team_sample: MIN_SHARED_TEAM_SAMPLE as i64,
        max_ranked_pairs: MAX_RANKED_TEAM_PAIRS as i64,
        coverage: CreatorTeamCoverage {
            rated_issues_total: rated_ids.len() as i64,
            rated_issues_with_creator_metadata: with_metadata,
            ratings_complete: with_metadata >= rated_ids.len() as i64,
        },
    }
}
