use super::*;
use chrono::TimeZone;
use serde_json::Value;

mod dedupe_rows;
mod detail_parity;
mod discovery_parity;
mod discovery_ranking_parity;
mod index_path;
mod undone_filter;

pub(super) fn credit(external_id: i64, role: &str, name: &str) -> CreatorCredit {
    CreatorCredit {
        external_id,
        roles: vec![role.to_string()],
        display_name: name.to_string(),
    }
}

pub(super) fn fixture_library() -> CreatorLibrary {
    let issues = vec![
        OwnedIssue {
            id: 1,
            status: "read".into(),
            thread_id: 10,
            thread_title: "Series A".into(),
            issue_number: "1".into(),
            queue_position: 1,
            position: 1,
        },
        OwnedIssue {
            id: 2,
            status: "read".into(),
            thread_id: 10,
            thread_title: "Series A".into(),
            issue_number: "2".into(),
            queue_position: 1,
            position: 2,
        },
        OwnedIssue {
            id: 3,
            status: "read".into(),
            thread_id: 11,
            thread_title: "Series B".into(),
            issue_number: "1".into(),
            queue_position: 2,
            position: 1,
        },
        OwnedIssue {
            id: 4,
            status: "read".into(),
            thread_id: 11,
            thread_title: "Series B".into(),
            issue_number: "2".into(),
            queue_position: 2,
            position: 2,
        },
        OwnedIssue {
            id: 5,
            status: "unread".into(),
            thread_id: 12,
            thread_title: "Series C".into(),
            issue_number: "1".into(),
            queue_position: 3,
            position: 1,
        },
    ];
    let issue_index = issues
        .iter()
        .enumerate()
        .map(|(index, issue)| (issue.id, index))
        .collect();
    let both = vec![
        credit(7, "writer", "Writer Seven"),
        credit(12, "penciler", "Penciler Twelve"),
    ];
    let writer = vec![credit(7, "writer", "Writer Seven")];
    let credits = HashMap::from([
        (1, both.clone()),
        (2, writer.clone()),
        (3, both),
        (4, writer.clone()),
        (5, writer),
    ]);
    let ratings = HashMap::from([(1, 4.0), (2, 5.0), (3, 3.0)]);
    let rating_timestamps = HashMap::from([
        (1, Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap()),
        (2, Utc.with_ymd_and_hms(2026, 2, 1, 0, 0, 0).unwrap()),
        (3, Utc.with_ymd_and_hms(2026, 3, 1, 0, 0, 0).unwrap()),
    ]);
    let metadata_issues = HashSet::from([1, 2, 3, 4, 5]);
    CreatorLibrary {
        issues,
        issue_index,
        credits,
        ratings,
        rating_timestamps,
        metadata_issues,
        missing_rating_causes: HashMap::new(),
        coverage_override: None,
    }
}

#[test]
fn creator_and_series_keys_follow_the_python_contract() {
    assert_eq!(parse_creator_key("creator:117106"), Some(117106));
    assert_eq!(parse_creator_key("creator:007"), Some(7));
    assert_eq!(parse_creator_key("creator:abc"), None);
    assert_eq!(parse_creator_key("creator:1:2"), None);
    assert_eq!(parse_series_key("thread:10"), Some(10));
    assert_eq!(parse_series_key("creator:10"), None);
    assert_eq!(parse_series_key("thread:"), None);
}

/// Golden table measured from CPython 3.13 `round(value, places)`.
#[test]
fn rounding_matches_python_round_golden_table() {
    let golden: [(f64, i32, f64); 22] = [
        (83.5 / 20.0, 2, 4.17),
        (4.175, 2, 4.17),
        (0.125, 2, 0.12),
        (0.135, 2, 0.14),
        (2.675, 2, 2.67),
        (1.005, 2, 1.0),
        (2.5, 0, 2.0),
        (3.5, 0, 4.0),
        (0.5, 0, 0.0),
        (1.5, 0, 2.0),
        (8.345, 2, 8.35),
        (0.0005, 3, 0.001),
        (0.0015, 3, 0.002),
        (0.0025, 3, 0.003),
        (2.0 / 3.0, 3, 0.667),
        (1.0 / 3.0, 2, 0.33),
        (4.5, 0, 4.0),
        (1.23456, 2, 1.23),
        (0.875, 2, 0.88),
        (0.285, 2, 0.28),
        (1.115, 2, 1.11),
        (4.125, 2, 4.12),
    ];
    for (value, places, expected) in golden {
        assert_eq!(
            round_half_even(value, places),
            expected,
            "round({value:?}, {places})"
        );
    }
    assert_eq!(round2(0.625), 0.62);
    assert_eq!(round3(5.0 / 6.0), 0.833);
    assert_eq!(round2(4.0), 4.0);
    assert_eq!(median(&[3.0, 4.0, 5.0]), 4.0);
    assert_eq!(median(&[3.0, 5.0]), 4.0);
}

#[test]
fn discovery_trend_counts_only_headline_eligible_credits() {
    let mut library = fixture_library();
    let creator_id = 7;
    let issue_ids: Vec<i64> = library
        .credits
        .iter()
        .filter(|(_, credits)| credits.iter().any(|c| c.external_id == creator_id))
        .map(|(id, _)| *id)
        .collect();
    assert!(!issue_ids.is_empty());
    let stamp = Utc::now();
    for id in &issue_ids {
        library.ratings.insert(*id, 4.0);
        library.rating_timestamps.insert(*id, stamp);
        for credit in library.credits.get_mut(id).unwrap() {
            if credit.external_id == creator_id {
                credit.roles = vec!["cover".to_string()];
            }
        }
    }
    let profile = super::discovery::discovery_profile(&library, creator_id).expect("profile");
    assert_eq!(profile.trend_sample_count, 0);
    assert_eq!(profile.rated_issue_count, 0);
    for id in &issue_ids {
        for credit in library.credits.get_mut(id).unwrap() {
            if credit.external_id == creator_id {
                credit.roles = vec!["writer".to_string()];
            }
        }
    }
    let profile = super::discovery::discovery_profile(&library, creator_id).expect("profile");
    assert_eq!(profile.trend_sample_count as usize, issue_ids.len());
    assert_eq!(profile.rated_issue_count as usize, issue_ids.len());
}

#[test]
fn detail_partitions_rated_read_and_upcoming_issues() {
    let mut library = fixture_library();
    // Issue 5 is the fixture's only unread issue; rating it makes it both
    // rated and upcoming, the shape that used to be listed twice.
    library.ratings.insert(5, 4.5);
    library
        .rating_timestamps
        .insert(5, Utc.with_ymd_and_hms(2026, 4, 1, 0, 0, 0).unwrap());
    let detail = build_detail(
        &library,
        "creator:7",
        7,
        &attribution(&library, 7).unwrap(),
        50,
        DetailPage::Legacy(0),
    );

    let ids =
        |rows: &[CreatorIssueRow]| -> Vec<i64> { rows.iter().map(|row| row.issue_id).collect() };
    let rated = ids(&detail.rated_issues);
    let read_unrated = ids(&detail.read_unrated_issues);
    let upcoming = ids(&detail.upcoming_issues);

    // Issue 1 is read and rated: it is rated, never "read, not rated".
    assert!(rated.contains(&1));
    assert!(!read_unrated.contains(&1));
    // Issue 5 is unread and rated: the rated collection owns its single row.
    assert!(rated.contains(&5));
    assert!(!upcoming.contains(&5));
    assert_eq!(detail.summary.upcoming_count, 0);
    // Issue 4 is read and unrated: the only read-not-rated row.
    assert_eq!(read_unrated, vec![4]);
    // No issue appears in more than one collection.
    let mut all = rated.clone();
    all.extend(read_unrated);
    all.extend(upcoming);
    let unique: BTreeSet<i64> = all.iter().copied().collect();
    assert_eq!(all.len(), unique.len(), "{all:?}");
    // A rated row keeps its real read state instead of implying read.
    let unread_rated = detail
        .rated_issues
        .iter()
        .find(|row| row.issue_id == 5)
        .unwrap();
    assert_eq!(unread_rated.status, "unread");
    assert_eq!(unread_rated.effective_rating, Some(4.5));
}

#[test]
fn rating_distribution_exposes_every_bucket_and_rounded_statistics() {
    let distribution = rating_distribution(&[4.0, 5.0, 3.0]).expect("rated sample");
    assert_eq!(distribution.sample_count, 3);
    assert_eq!(distribution.buckets.len(), 10);
    assert_eq!(distribution.mean_rating, 4.0);
    assert_eq!(distribution.median_rating, 4.0);
    assert_eq!(distribution.min_rating, 3.0);
    assert_eq!(distribution.max_rating, 5.0);
    let filled: Vec<(f64, i64)> = distribution
        .buckets
        .iter()
        .filter(|bucket| bucket.count > 0)
        .map(|bucket| (bucket.rating, bucket.count))
        .collect();
    assert_eq!(filled, vec![(3.0, 1), (4.0, 1), (5.0, 1)]);
    assert!(rating_distribution(&[]).is_none());
    assert_eq!(distribution_key(4.0), "4");
    assert_eq!(distribution_key(3.5), "3.5");
}

#[test]
fn detail_preserves_headline_population_coverage_and_pagination() {
    let library = fixture_library();
    let detail = build_detail(
        &library,
        "creator:7",
        7,
        &attribution(&library, 7).unwrap(),
        50,
        DetailPage::Legacy(0),
    );
    assert_eq!(detail.summary.ratings_count, 3);
    assert_eq!(detail.summary.average_rating, Some(4.0));
    assert_eq!(detail.summary.read_unrated_count, 1);
    assert_eq!(detail.summary.upcoming_count, 1);
    assert_eq!(detail.coverage.rated_issues_total, 3);
    assert_eq!(detail.rated_issues.len(), 3);
    assert_eq!(detail.rated_issues[0].issue_id, 3);
    assert_eq!(
        detail.headline_roles,
        vec!["artist", "colorist", "inker", "letterer", "penciler", "writer"]
    );
    assert_eq!(detail.series_groups_total, 2);
    assert_eq!(detail.series_groups[0].thread_id, 10);
    assert_eq!(detail.series_groups[0].sort_key, "000000000010");
    assert_eq!(
        detail.series_groups[0].population_scope,
        CreatorSeriesPopulationScope::AllVerifiedCredits
    );
    assert_eq!(
        detail.rated_population_scope,
        CreatorRatedPopulationScope::HeadlineRolesOnly
    );
    assert_eq!(detail.next_cursor, None);
    let wire = serde_json::to_value(&detail).expect("serialize creator detail");
    assert_eq!(wire["rated_population_scope"], "headline_roles_only");
    assert_eq!(
        wire["series_groups"][0]["population_scope"],
        "all_verified_credits"
    );
    assert_eq!(wire.get("next_cursor"), Some(&Value::Null));
    let insights = detail.insights.expect("insights");
    assert_eq!(insights.individual_issue_limit, 6);
    assert_eq!(insights.highest_rated_issues[0].issue_id, 2);
    assert!(insights.series_message.is_some());
    let page = build_detail(
        &library,
        "creator:7",
        7,
        &attribution(&library, 7).unwrap(),
        1,
        DetailPage::Legacy(0),
    );
    assert_eq!(page.next_cursor, Some("1".to_string()));
}

#[test]
fn detail_cursor_pages_each_collection_once() {
    let library = fixture_library();
    let owner = attribution(&library, 7).unwrap();
    let full = build_detail(&library, "creator:7", 7, &owner, 50, DetailPage::Seek(None));
    let mut cursor = None;
    let mut groups = Vec::new();
    let mut rated = Vec::new();
    let mut read = Vec::new();
    let mut upcoming = Vec::new();
    for _ in 0..10 {
        let page = build_detail(
            &library,
            "creator:7",
            7,
            &owner,
            1,
            DetailPage::Seek(cursor),
        );
        groups.extend(page.series_groups.into_iter().map(|row| row.thread_id));
        rated.extend(page.rated_issues.into_iter().map(|row| row.issue_id));
        read.extend(page.read_unrated_issues.into_iter().map(|row| row.issue_id));
        upcoming.extend(page.upcoming_issues.into_iter().map(|row| row.issue_id));
        let Some(next) = page.next_cursor else { break };
        cursor = Some(page_cursor::DetailCursor::decode(&next).unwrap());
    }
    assert_eq!(
        groups,
        full.series_groups
            .iter()
            .map(|row| row.thread_id)
            .collect::<Vec<_>>()
    );
    assert_eq!(
        rated,
        full.rated_issues
            .iter()
            .map(|row| row.issue_id)
            .collect::<Vec<_>>()
    );
    assert_eq!(
        read,
        full.read_unrated_issues
            .iter()
            .map(|row| row.issue_id)
            .collect::<Vec<_>>()
    );
    assert_eq!(
        upcoming,
        full.upcoming_issues
            .iter()
            .map(|row| row.issue_id)
            .collect::<Vec<_>>()
    );
    let first = build_series_issues(&library, 7, 10, 1, IssuePage::Seek(None)).unwrap();
    let cursor = page_cursor::decode_issue_cursor(first.next_cursor.as_deref().unwrap()).unwrap();
    let second = build_series_issues(&library, 7, 10, 1, IssuePage::Seek(Some(cursor))).unwrap();
    let full = build_series_issues(&library, 7, 10, 50, IssuePage::Seek(None)).unwrap();
    assert_eq!(
        vec![first.issues[0].issue_id, second.issues[0].issue_id],
        full.issues
            .iter()
            .map(|row| row.issue_id)
            .collect::<Vec<_>>()
    );
    assert!(second.next_cursor.is_none());
}

#[test]
fn series_issue_drilldown_reports_all_verified_credit_population() {
    let library = fixture_library();
    let response = build_series_issues(&library, 7, 10, 50, IssuePage::Legacy(0)).expect("series");
    assert_eq!(response.series_key, "thread:10");
    assert_eq!(response.rated_issue_count, 2);
    assert_eq!(response.total, 2);
    assert_eq!(
        response.population_scope,
        CreatorSeriesPopulationScope::AllVerifiedCredits
    );
    assert_eq!(
        response
            .issues
            .iter()
            .map(|row| row.issue_id)
            .collect::<Vec<_>>(),
        vec![2, 1]
    );
    assert!(build_series_issues(&library, 7, 999, 50, IssuePage::Legacy(0)).is_none());
}

#[test]
fn list_summaries_and_comparison_share_one_owner_scope() {
    let library = fixture_library();
    let list = build_list(&library, None, "name", 20, 0, 0);
    assert_eq!(list.total, 2);
    assert!(list
        .items
        .iter()
        .any(|item| item.canonical_creator_key == "creator:7"));
    let filtered = build_list(&library, Some("Penciler"), "ratings_count", 20, 0, 2);
    assert_eq!(filtered.total, 1);
    assert_eq!(filtered.items[0].canonical_creator_key, "creator:12");
    let summaries = build_summaries(
        &library,
        &["creator:7".to_string(), "creator:999".to_string()],
    );
    assert_eq!(summaries.summaries.len(), 1);
    assert_eq!(summaries.summaries["creator:7"].ratings_count, 3);
    let comparison = build_comparison(
        &library,
        &["creator:7".to_string(), "creator:12".to_string()],
    );
    assert_eq!(
        comparison.comparisons["creator:7"].average_rating,
        Some(4.0)
    );
    assert_eq!(comparison.comparisons["creator:7"].median_rating, Some(4.0));
    assert_eq!(
        comparison.comparisons["creator:7"].rating_distribution["4"],
        1
    );
    assert_eq!(comparison.comparisons["creator:12"].ratings_count, 2);
    assert_eq!(
        comparison.insufficient_data_keys,
        vec!["creator:7", "creator:12"]
    );
    assert_eq!(comparison.coverage.rated_issues_total, 3);
}

#[test]
fn discovery_and_team_chemistry_are_bounded_and_deterministic() {
    let library = fixture_library();
    let discoveries = super::discovery::build_discoveries(&library);
    assert_eq!(discoveries.views.len(), 7);
    assert_eq!(discoveries.minimum_reliable_sample, 5);
    assert_eq!(discoveries.max_entries_per_view, 10);
    let most_read = discoveries
        .views
        .iter()
        .find(|view| view.mode == "most_read")
        .expect("view");
    assert_eq!(most_read.entries[0].canonical_creator_key, "creator:7");
    let loved_unread = discoveries
        .views
        .iter()
        .find(|view| view.mode == "loved_with_unread")
        .expect("view");
    assert_eq!(loved_unread.entries[0].canonical_creator_key, "creator:7");
    // Two shared rated issues are below the three-issue ranking floor.
    let team = build_team_chemistry(&library);
    assert!(team.pairs.is_empty());
    assert_eq!(team.pairs_total, 0);
    // A third shared rated issue promotes the pair.
    let mut team_library = fixture_library();
    team_library.issues.push(OwnedIssue {
        id: 6,
        status: "read".into(),
        thread_id: 13,
        thread_title: "Series D".into(),
        issue_number: "1".into(),
        queue_position: 4,
        position: 1,
    });
    team_library.issue_index.insert(6, 5);
    team_library.credits.insert(
        6,
        vec![
            credit(7, "writer", "Writer Seven"),
            credit(12, "penciler", "Penciler Twelve"),
        ],
    );
    team_library.ratings.insert(6, 4.5);
    team_library.metadata_issues.insert(6);
    let team = build_team_chemistry(&team_library);
    assert_eq!(team.pairs_total, 1);
    assert_eq!(team.pairs[0].pair_key, "creator:7|creator:12");
    assert_eq!(team.pairs[0].shared_rated_issue_count, 3);
    assert_eq!(team.min_shared_team_sample, 3);
    assert_eq!(team.max_ranked_pairs, 10);
}
