//! What the reader's Queue shows for each series beyond its stored row.
//!
//! [`ReadingProjection`] holds the evaluated reading order. The compact
//! snapshot (#7785) is enough to build it. Titles, issue numbers, unread
//! counts and future on-sale days are [`PageFacts`]: one owner-scoped
//! statement reads them for the series on the page only (#7787).
use super::thread_upcoming::{self, ThreadUpcomingSummary};
use super::ListName;
use crate::reading_inputs::{CoreReadingInputs, ReadingIssue};
use crate::reading_snapshot_sql::CONFIRMED_PROVIDER_STORE_DATE_SQL;
use crate::{db, reading_eligibility, ApiError, AppState};
use chrono::NaiveDate;
use serde::Deserialize;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::OnceLock;

/// How the kind of a series' own order edge ends; the series name precedes it.
const SERIES_ORDER: &str = " series order";

/// One described blocker gate, detached from the evaluated snapshot.
struct BlockerGate {
    kind: String,
    origin: String,
    list_id: Option<i32>,
    issue_ids: Vec<i32>,
    release_date: Option<String>,
}

/// Evaluated reading order for the reader's series.
pub(crate) struct ReadingProjection {
    pub(crate) candidates: HashSet<i32>,
    /// Sorted queued series that have a next issue but are not candidates.
    /// The Blocked filter selects on this set, never on "not a candidate"
    /// alone, so a series with no next issue belongs to neither filter.
    pub(crate) blocked_thread_ids: Vec<i32>,
    pub(super) frontiers: HashMap<i32, Option<i32>>,
    gates: HashMap<i32, Vec<BlockerGate>>,
    excluded_issue_ids: BTreeSet<i32>,
    as_of_date: Option<NaiveDate>,
}

/// Display facts for the series on one page.
pub(crate) struct PageFacts {
    pub(crate) unread_counts: HashMap<i32, i32>,
    /// Series title and issue number for each next or blocking issue.
    issue_labels: HashMap<i32, (String, String)>,
    pub(crate) upcoming: HashMap<i32, ThreadUpcomingSummary>,
}

#[derive(Deserialize)]
struct FactsPayload {
    unread: Vec<(i32, i32)>,
    labels: Vec<(i32, String, String)>,
    upcoming: Vec<UpcomingRow>,
}

/// Issue id, thread id, position, number, reader date and provider date.
type UpcomingRow = (i32, i32, i32, String, Option<String>, Option<String>);

/// Unread issues of `$1`'s series `$2` (every series when NULL) that may go on
/// sale after `$3`. It errs towards returning more: `summarize` decides.
fn upcoming_rows_sql() -> String {
    format!(
        "SELECT i.id, i.thread_id, i.position, i.issue_number,
                to_char(i.on_sale_date, 'YYYY-MM-DD') AS reader_date, p.provider_date
         FROM threads t
         JOIN issues i ON i.thread_id = t.id
         CROSS JOIN LATERAL (SELECT CASE WHEN i.on_sale_date IS NULL
             THEN {CONFIRMED_PROVIDER_STORE_DATE_SQL} END AS provider_date) p
         WHERE t.user_id = $1::int AND ($2::int[] IS NULL OR t.id = ANY($2::int[]))
           AND i.merged_into_issue_id IS NULL AND i.status = 'unread'
           AND (i.on_sale_date > ($3::text)::date
             OR (p.provider_date IS NOT NULL
                 AND NOT (btrim(p.provider_date) ~ '^[0-9]{{4}}-[0-9]{{2}}-[0-9]{{2}}'
                          AND left(btrim(p.provider_date), 10) <= $3::text)))"
    )
}

const UPCOMING_JSON: &str = "COALESCE((SELECT jsonb_agg(jsonb_build_array(
    id, thread_id, position, issue_number, reader_date, provider_date)) FROM upcoming),
    '[]'::jsonb)";

fn facts_statement() -> &'static str {
    static SQL: OnceLock<String> = OnceLock::new();
    SQL.get_or_init(|| {
        format!(
            "WITH upcoming AS ({})
             SELECT jsonb_build_object(
                 'unread', COALESCE((SELECT jsonb_agg(jsonb_build_array(u.thread_id, u.unread))
                     FROM (SELECT i.thread_id, count(*)::int AS unread
                           FROM threads t JOIN issues i ON i.thread_id = t.id
                           WHERE t.user_id = $1::int AND t.id = ANY($2::int[])
                             AND i.merged_into_issue_id IS NULL AND i.status <> 'read'
                             AND i.id <> ALL($4::int[])
                           GROUP BY i.thread_id) u), '[]'::jsonb),
                 'labels', COALESCE((SELECT jsonb_agg(
                         jsonb_build_array(i.id, t.title, i.issue_number))
                     FROM issues i JOIN threads t ON t.id = i.thread_id
                     WHERE i.id = ANY($5::int[]) AND t.user_id = $1::int
                       AND i.merged_into_issue_id IS NULL), '[]'::jsonb),
                 'upcoming', {UPCOMING_JSON}
             )::text",
            upcoming_rows_sql()
        )
    })
}

fn upcoming_statement() -> &'static str {
    static SQL: OnceLock<String> = OnceLock::new();
    SQL.get_or_init(|| {
        format!(
            "WITH upcoming AS ({}) SELECT ({UPCOMING_JSON})::text",
            upcoming_rows_sql()
        )
    })
}

/// Run one single-row statement and decode its JSON text column.
async fn read_json<T: serde::de::DeserializeOwned>(
    state: &AppState,
    sql: &str,
    bindings: &[&(dyn tokio_postgres::types::ToSql + Sync)],
) -> Result<T, ApiError> {
    let connection = db::checkout(state).await?;
    let row = db::query_one_optional(state, connection, sql, bindings)
        .await?
        .ok_or_else(|| ApiError::Internal("Internal Server Error".to_string()))?;
    let encoded: String = row.try_get(0).map_err(db::query_error)?;
    serde_json::from_str(&encoded).map_err(|error| {
        tracing::error!(%error, "Invalid Queue page facts");
        ApiError::Internal("Internal Server Error".to_string())
    })
}

impl ReadingProjection {
    pub(crate) fn build(
        validated: &crate::reading_constraints::ValidatedReadingInputs,
    ) -> Result<Self, ApiError> {
        let inputs = validated.inputs();
        let evaluated = reading_eligibility::evaluate(validated)?;
        let queued: HashSet<i32> = inputs
            .core
            .stored
            .iter()
            .filter(|row| row.queue_position > 0)
            .map(|row| row.thread_id)
            .collect();
        let candidates: HashSet<i32> = evaluated
            .iter()
            .filter(|(thread_id, state)| state.eligible && queued.contains(thread_id))
            .map(|(thread_id, _)| *thread_id)
            .collect();
        let mut frontiers = HashMap::new();
        let mut gates = HashMap::new();
        for (thread_id, state) in &evaluated {
            frontiers.insert(*thread_id, state.next_issue_id);
            gates.insert(
                *thread_id,
                crate::reading_blocker_projection::describe_blocker_gates(state.blockers.clone())
                    .into_iter()
                    .map(|gate| BlockerGate {
                        kind: gate.blocker.kind,
                        origin: gate.blocker.origin.unwrap_or_default(),
                        list_id: gate.blocker.list_id,
                        issue_ids: gate.described_issue_ids,
                        release_date: gate.blocker.release_date,
                    })
                    .collect(),
            );
        }
        let mut blocked_thread_ids: Vec<i32> = queued
            .iter()
            .copied()
            .filter(|thread_id| {
                !candidates.contains(thread_id)
                    && frontiers.get(thread_id).is_some_and(Option::is_some)
            })
            .collect();
        blocked_thread_ids.sort_unstable();
        Ok(Self {
            candidates,
            blocked_thread_ids,
            frontiers,
            gates,
            excluded_issue_ids: inputs.excluded_issue_ids.clone(),
            as_of_date: inputs.as_of_date,
        })
    }

    fn summarize(&self, rows: Vec<UpcomingRow>) -> HashMap<i32, ThreadUpcomingSummary> {
        let issues = rows
            .into_iter()
            .map(
                |(id, thread_id, position, issue_number, reader, provider)| ReadingIssue {
                    id,
                    thread_id,
                    position,
                    status: "unread".to_string(),
                    issue_number,
                    on_sale_date: crate::issue_on_sale_date::effective_on_sale_date(
                        reader.as_deref(),
                        provider.as_deref(),
                    ),
                },
            )
            .collect();
        let core = CoreReadingInputs {
            threads: vec![],
            issues,
            stored: vec![],
        };
        thread_upcoming::summarize(&core, &self.excluded_issue_ids, self.as_of_date)
    }

    /// Sorted ids of every series with an upcoming release, for the filter
    /// that selects on them before the page is known.
    pub(crate) async fn upcoming_thread_ids(
        &self,
        state: &AppState,
        user_id: i32,
    ) -> Result<Vec<i32>, ApiError> {
        let as_of = self.as_of_date.map(|day| day.to_string());
        let every_thread: Option<Vec<i32>> = None;
        let rows: Vec<UpcomingRow> = read_json(
            state,
            upcoming_statement(),
            &[&user_id, &every_thread, &as_of],
        )
        .await?;
        let mut ids: Vec<i32> = self.summarize(rows).into_keys().collect();
        ids.sort_unstable();
        Ok(ids)
    }

    /// Read the display facts for the series on one page.
    pub(crate) async fn page_facts(
        &self,
        state: &AppState,
        user_id: i32,
        thread_ids: Vec<i32>,
    ) -> Result<PageFacts, ApiError> {
        let excluded: Vec<i32> = self.excluded_issue_ids.iter().copied().collect();
        let mut labelled = BTreeSet::new();
        for thread_id in &thread_ids {
            labelled.extend(self.frontiers.get(thread_id).copied().flatten());
            for gate in self.gates.get(thread_id).into_iter().flatten() {
                labelled.extend(gate.issue_ids.iter().copied());
            }
        }
        let labelled: Vec<i32> = labelled.into_iter().collect();
        let as_of = self.as_of_date.map(|day| day.to_string());
        let thread_ids_len = thread_ids.len();
        let labelled_len = labelled.len();
        let labelled_sample: Vec<i32> = labelled.iter().cloned().take(10).collect();
        let frontiers_sample: Vec<Option<i32>> = thread_ids
            .iter()
            .take(10)
            .map(|tid| self.frontiers.get(tid).copied().flatten())
            .collect();
        let gates_sample: Vec<usize> = thread_ids
            .iter()
            .take(10)
            .map(|tid| self.gates.get(tid).map(|g| g.len()).unwrap_or(0))
            .collect();
        let (facts_result, facts_inner_bytes) = crate::db::transfer::measure(read_json(
            state,
            facts_statement(),
            &[&user_id, &Some(thread_ids), &as_of, &excluded, &labelled],
        ))
        .await;
        let facts: FactsPayload = facts_result?;
        let _ = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open("/tmp/opencode/thread_facts_inner.txt")
            .and_then(|mut file| {
                use std::io::Write;
                writeln!(
                    file,
                    "FACTS thread_ids_len={} labelled_len={} labelled_sample={:?} unread={} labels={} upcoming={} bytes={} frontiers_sample={:?} gates_sample={:?}",
                    thread_ids_len,
                    labelled_len,
                    labelled_sample,
                    facts.unread.len(),
                    facts.labels.len(),
                    facts.upcoming.len(),
                    facts_inner_bytes,
                    frontiers_sample,
                    gates_sample,
                )
            });
        Ok(PageFacts {
            unread_counts: facts.unread.into_iter().collect(),
            issue_labels: facts
                .labels
                .into_iter()
                .map(|(id, title, number)| (id, (title, number)))
                .collect(),
            upcoming: self.summarize(facts.upcoming),
        })
    }

    /// The number of the series' next issue, when it has one.
    pub(super) fn next_issue_number(&self, thread_id: i32, facts: &PageFacts) -> Option<String> {
        let issue_id = self.frontiers.get(&thread_id).copied().flatten()?;
        facts
            .issue_labels
            .get(&issue_id)
            .map(|(_, number)| number.clone())
    }

    /// Why the series waits, in the reader's words.
    pub(crate) fn reasons(
        &self,
        thread_id: i32,
        facts: &PageFacts,
        list_names: &[ListName],
    ) -> Vec<String> {
        let mut reasons = Vec::new();
        for gate in self.gates.get(&thread_id).into_iter().flatten() {
            if gate.kind == "release_date" {
                reasons.push(match gate.release_date.as_deref() {
                    Some(date) => format!("Not released until {date}."),
                    None => "Not released yet.".to_string(),
                });
                continue;
            }
            let labels = gate.issue_ids.iter().map(|issue_id| {
                facts
                    .issue_labels
                    .get(issue_id)
                    .map(|(title, number)| format!("{title} #{number}"))
            });
            if gate.kind == "reading_cycle" {
                let names: Vec<String> = labels.flatten().take(3).collect();
                let detail = if names.is_empty() {
                    "Reading constraint cycle".to_string()
                } else {
                    format!("Reading constraint cycle involving {}", names.join(", "))
                };
                reasons.push(format!("{detail}. Open Reading Graph to repair."));
                continue;
            }
            // The compact load has no titles, so name the series here.
            let series = gate
                .issue_ids
                .iter()
                .find_map(|id| facts.issue_labels.get(id));
            let origin = match series {
                Some((title, _)) if gate.kind.ends_with(SERIES_ORDER) => {
                    format!(
                        "Thread {title}{SERIES_ORDER} in {}",
                        list_name(gate, list_names)
                    )
                }
                _ => blocker_origin(gate, list_names),
            };
            for label in labels {
                let label = label.unwrap_or_else(|| "required issue".to_string());
                reasons.push(format!("{origin}: waiting on {label}"));
            }
        }
        if self.frontiers.get(&thread_id).copied().flatten().is_none() {
            reasons.push("No available unread issue".to_string());
        }
        reasons
    }
}

fn blocker_origin(gate: &BlockerGate, list_names: &[ListName]) -> String {
    if gate.kind == "prerequisite" {
        return if gate.origin == "reader" {
            "Reader prerequisite".to_string()
        } else {
            "Converted prerequisite".to_string()
        };
    }
    let kind = match gate.kind.as_str() {
        "strict_order" => "Strict order",
        "hold" => "Hold",
        "after_previous" => "Wait for previous",
        other => other,
    };
    format!("{kind} in {}", list_name(gate, list_names))
}

fn list_name<'a>(gate: &BlockerGate, list_names: &'a [ListName]) -> &'a str {
    gate.list_id
        .and_then(|list_id| list_names.iter().find(|list| list.id == list_id))
        .map(|list| list.name.as_str())
        .unwrap_or("Reading List")
}
