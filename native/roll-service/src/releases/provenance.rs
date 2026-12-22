use crate::{db, ApiError};
use serde_json::{json, Map, Value};
use deadpool_postgres::GenericClient;
use tokio_postgres::Row;

use super::unprocessable;

// ---------------------------------------------------------------------------
// Typed release provenance (#7645)
// ---------------------------------------------------------------------------

/// Every key the legacy `releases.provenance_json` object can carry. The
/// migration CHECK, the parser and the reader below share this inventory; the
/// drop issue removes it once readers consume typed fields directly.
const PROVENANCE_KEYS: [&str; 24] = [
    "changed_files",
    "classification",
    "classification_reason",
    "closes",
    "contradicting_evidence",
    "importer_version",
    "inspected_issue_numbers",
    "internal_engineering_terms",
    "linked_issue",
    "linked_issues",
    "raw_source",
    "reader_reachable",
    "reader_reachable_path",
    "readers_benefit",
    "reason",
    "scope_fences",
    "source",
    "source_checksum",
    "source_date",
    "source_merge_sha",
    "source_order",
    "source_path",
    "source_pr_number",
    "user_visible_evidence",
];

/// Typed projection of the legacy provenance object. `present_keys` and
/// `null_keys` preserve the exact legacy shape (absent vs null vs empty list)
/// while the values themselves live in typed columns and child tables.
#[derive(Debug, Default)]
pub(super) struct TypedProvenance {
    present_keys: Vec<String>,
    null_keys: Vec<String>,
    classification: Option<String>,
    classification_reason: Option<String>,
    reason: Option<String>,
    reader_reachable: Option<bool>,
    reader_reachable_path: Option<String>,
    user_visible_evidence: Option<String>,
    readers_benefit: Option<String>,
    source: Option<String>,
    source_path: Option<String>,
    source_date: Option<String>,
    source_checksum: Option<String>,
    source_order: Option<i64>,
    importer_version: Option<String>,
    raw_source: Option<String>,
    provenance_source_pr_number: Option<i64>,
    provenance_source_merge_sha: Option<String>,
    linked_issue: Option<i64>,
    inspected_issue_numbers: Vec<i64>,
    scope_fences: Vec<String>,
    contradicting_evidence: Vec<String>,
    linked_issues: Vec<i64>,
    closes: Vec<i64>,
    changed_files: Vec<String>,
    internal_engineering_terms: Vec<String>,
}

impl TypedProvenance {
    #[cfg(test)]
    pub(super) fn present_keys(&self) -> &[String] {
        &self.present_keys
    }

    #[cfg(test)]
    pub(super) fn null_keys(&self) -> &[String] {
        &self.null_keys
    }

    #[cfg(test)]
    pub(super) fn inspected_issue_numbers(&self) -> &[i64] {
        &self.inspected_issue_numbers
    }

    #[cfg(test)]
    pub(super) fn source_date(&self) -> Option<&str> {
        self.source_date.as_deref()
    }
}

fn provenance_type_error(key: &str, expected: &str) -> ApiError {
    unprocessable(format!("provenance_json.{key} must be {expected}"))
}

fn optional_provenance_text(
    map: &Map<String, Value>,
    key: &str,
) -> Result<Option<String>, ApiError> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(value)) => Ok(Some(value.clone())),
        Some(_) => Err(provenance_type_error(key, "a string or null")),
    }
}

fn optional_provenance_bool(map: &Map<String, Value>, key: &str) -> Result<Option<bool>, ApiError> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(value)) => Ok(Some(*value)),
        Some(_) => Err(provenance_type_error(key, "a boolean or null")),
    }
}

fn optional_provenance_integer(
    map: &Map<String, Value>,
    key: &str,
) -> Result<Option<i64>, ApiError> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(value)) => value
            .as_i64()
            .map(Some)
            .ok_or_else(|| provenance_type_error(key, "an integer or null")),
        Some(_) => Err(provenance_type_error(key, "an integer or null")),
    }
}

fn provenance_string_array(map: &Map<String, Value>, key: &str) -> Result<Vec<String>, ApiError> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| match item {
                Value::String(value) => Ok(value.clone()),
                _ => Err(provenance_type_error(key, "a list of strings")),
            })
            .collect(),
        Some(_) => Err(provenance_type_error(key, "a list of strings")),
    }
}

fn provenance_number_array(map: &Map<String, Value>, key: &str) -> Result<Vec<i64>, ApiError> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| match item {
                Value::Number(value) => value
                    .as_i64()
                    .ok_or_else(|| provenance_type_error(key, "a list of integers")),
                _ => Err(provenance_type_error(key, "a list of integers")),
            })
            .collect(),
        Some(_) => Err(provenance_type_error(key, "a list of integers")),
    }
}

/// Validate one provenance object and project it into the typed shape.
pub(super) fn parse_provenance(value: &Value) -> Result<TypedProvenance, ApiError> {
    let Some(map) = value.as_object() else {
        return Err(unprocessable("provenance_json must be an object"));
    };
    let mut typed = TypedProvenance {
        present_keys: map.keys().cloned().collect(),
        ..TypedProvenance::default()
    };
    typed.present_keys.sort();
    for (key, item) in map {
        if !PROVENANCE_KEYS.contains(&key.as_str()) {
            return Err(unprocessable(format!(
                "unsupported provenance field: provenance_json.{key}"
            )));
        }
        if item.is_null() {
            typed.null_keys.push(key.clone());
        }
    }
    typed.null_keys.sort();

    typed.classification = optional_provenance_text(map, "classification")?;
    if let Some(classification) = typed.classification.as_deref() {
        if !matches!(classification, "public" | "internal") {
            return Err(unprocessable(
                "provenance_json.classification must be \"public\" or \"internal\"",
            ));
        }
    }
    typed.classification_reason = optional_provenance_text(map, "classification_reason")?;
    typed.reason = optional_provenance_text(map, "reason")?;
    typed.reader_reachable = optional_provenance_bool(map, "reader_reachable")?;
    typed.reader_reachable_path = optional_provenance_text(map, "reader_reachable_path")?;
    typed.user_visible_evidence = optional_provenance_text(map, "user_visible_evidence")?;
    typed.readers_benefit = optional_provenance_text(map, "readers_benefit")?;
    typed.source = optional_provenance_text(map, "source")?;
    typed.source_path = optional_provenance_text(map, "source_path")?;
    typed.source_date = match map.get("source_date") {
        None | Some(Value::Null) => None,
        Some(Value::String(raw)) => {
            let parsed = chrono::NaiveDate::parse_from_str(raw, "%Y-%m-%d")
                .map_err(|_| provenance_type_error("source_date", "a YYYY-MM-DD date or null"))?;
            if parsed.format("%Y-%m-%d").to_string() != *raw {
                return Err(provenance_type_error(
                    "source_date",
                    "a canonical YYYY-MM-DD date or null",
                ));
            }
            Some(raw.clone())
        }
        Some(_) => {
            return Err(provenance_type_error(
                "source_date",
                "a YYYY-MM-DD date or null",
            ))
        }
    };
    typed.source_checksum = optional_provenance_text(map, "source_checksum")?;
    typed.source_order = optional_provenance_integer(map, "source_order")?;
    typed.importer_version = optional_provenance_text(map, "importer_version")?;
    typed.raw_source = optional_provenance_text(map, "raw_source")?;
    typed.provenance_source_pr_number = optional_provenance_integer(map, "source_pr_number")?;
    typed.provenance_source_merge_sha = optional_provenance_text(map, "source_merge_sha")?;
    typed.linked_issue = optional_provenance_integer(map, "linked_issue")?;
    typed.inspected_issue_numbers = provenance_number_array(map, "inspected_issue_numbers")?;
    typed.scope_fences = provenance_string_array(map, "scope_fences")?;
    typed.contradicting_evidence = provenance_string_array(map, "contradicting_evidence")?;
    typed.linked_issues = provenance_number_array(map, "linked_issues")?;
    typed.closes = provenance_number_array(map, "closes")?;
    typed.changed_files = provenance_string_array(map, "changed_files")?;
    typed.internal_engineering_terms = provenance_string_array(map, "internal_engineering_terms")?;
    Ok(typed)
}

async fn insert_positional_integers<C: GenericClient>(
    client: &C,
    table: &str,
    column: &str,
    release_id: i32,
    values: &[i64],
) -> Result<(), ApiError> {
    if values.is_empty() {
        return Ok(());
    }
    let sql = format!(
        "INSERT INTO {table} (release_id, position, {column}) \
         SELECT $1, (ordinality - 1)::integer, value \
         FROM unnest($2::bigint[]) WITH ORDINALITY AS item(value, ordinality)"
    );
    client
        .execute(&sql, &[&release_id, &values])
        .await
        .map_err(db::query_error)?;
    Ok(())
}

async fn insert_positional_text<C: GenericClient>(
    client: &C,
    table: &str,
    column: &str,
    release_id: i32,
    values: &[String],
) -> Result<(), ApiError> {
    if values.is_empty() {
        return Ok(());
    }
    let sql = format!(
        "INSERT INTO {table} (release_id, position, {column}) \
         SELECT $1, (ordinality - 1)::integer, value \
         FROM unnest($2::text[]) WITH ORDINALITY AS item(value, ordinality)"
    );
    client
        .execute(&sql, &[&release_id, &values])
        .await
        .map_err(db::query_error)?;
    Ok(())
}

/// Dual-write the typed provenance shape. The legacy JSON column is written
/// by the caller in the same transaction; the drop issue removes this copy
/// only after every reader is cut over.
pub(super) async fn write_typed_provenance<C: GenericClient>(
    client: &C,
    release_id: i32,
    provenance: &TypedProvenance,
) -> Result<(), ApiError> {
    client
        .execute(
            "DELETE FROM release_provenance WHERE release_id = $1",
            &[&release_id],
        )
        .await
        .map_err(db::query_error)?;
    client
        .execute(
            "INSERT INTO release_provenance (\
                 release_id, classification, classification_reason, reason, \
                 reader_reachable, reader_reachable_path, user_visible_evidence, \
                 readers_benefit, source, source_path, source_date, source_checksum, \
                 source_order, importer_version, raw_source, \
                 provenance_source_pr_number, provenance_source_merge_sha, \
                 linked_issue, present_keys, null_keys\
             ) VALUES (\
                 $1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11::text::date,$12,$13,$14,$15,$16,$17,$18,$19,$20\
             )",
            &[
                &release_id,
                &provenance.classification,
                &provenance.classification_reason,
                &provenance.reason,
                &provenance.reader_reachable,
                &provenance.reader_reachable_path,
                &provenance.user_visible_evidence,
                &provenance.readers_benefit,
                &provenance.source,
                &provenance.source_path,
                &provenance.source_date,
                &provenance.source_checksum,
                &provenance.source_order,
                &provenance.importer_version,
                &provenance.raw_source,
                &provenance.provenance_source_pr_number,
                &provenance.provenance_source_merge_sha,
                &provenance.linked_issue,
                &provenance.present_keys,
                &provenance.null_keys,
            ],
        )
        .await
        .map_err(db::query_error)?;

    insert_positional_integers(
        client,
        "release_inspected_issue_numbers",
        "issue_number",
        release_id,
        &provenance.inspected_issue_numbers,
    )
    .await?;
    insert_positional_text(
        client,
        "release_scope_fences",
        "fence",
        release_id,
        &provenance.scope_fences,
    )
    .await?;
    insert_positional_text(
        client,
        "release_contradicting_evidence",
        "evidence",
        release_id,
        &provenance.contradicting_evidence,
    )
    .await?;
    insert_positional_text(
        client,
        "release_changed_files",
        "path",
        release_id,
        &provenance.changed_files,
    )
    .await?;
    insert_positional_text(
        client,
        "release_internal_terms",
        "term",
        release_id,
        &provenance.internal_engineering_terms,
    )
    .await?;
    if !provenance.linked_issues.is_empty() || !provenance.closes.is_empty() {
        client
            .execute(
                "INSERT INTO release_linked_issues (\
                     release_id, relation, position, github_issue_number\
                 ) \
                 SELECT $1::integer, 'linked', (ordinality - 1)::integer, value \
                 FROM unnest($2::bigint[]) WITH ORDINALITY AS item(value, ordinality) \
                 UNION ALL \
                 SELECT $1::integer, 'closes', (ordinality - 1)::integer, value \
                 FROM unnest($3::bigint[]) WITH ORDINALITY AS item(value, ordinality)",
                &[&release_id, &provenance.linked_issues, &provenance.closes],
            )
            .await
            .map_err(db::query_error)?;
    }
    Ok(())
}

fn provenance_text(row: &Row, column: &str) -> Value {
    match row.get::<_, Option<String>>(column) {
        Some(value) => Value::String(value),
        None => Value::Null,
    }
}

fn provenance_bool(row: &Row, column: &str) -> Value {
    match row.get::<_, Option<bool>>(column) {
        Some(value) => Value::Bool(value),
        None => Value::Null,
    }
}

fn provenance_integer(row: &Row, column: &str) -> Value {
    match row.get::<_, Option<i64>>(column) {
        Some(value) => json!(value),
        None => Value::Null,
    }
}

fn provenance_date(row: &Row, column: &str) -> Value {
    match row.get::<_, Option<chrono::NaiveDate>>(column) {
        Some(value) => Value::String(value.format("%Y-%m-%d").to_string()),
        None => Value::Null,
    }
}

pub(super) fn provenance_from_row(row: &Row) -> Value {
    let present_keys: Vec<String> = row.get("provenance_present_keys");
    let null_keys: Vec<String> = row.get("provenance_null_keys");
    let mut map = Map::new();
    for key in present_keys {
        if null_keys.contains(&key) {
            map.insert(key, Value::Null);
            continue;
        }
        let value = match key.as_str() {
            "classification" => provenance_text(row, "provenance_classification"),
            "classification_reason" => provenance_text(row, "provenance_classification_reason"),
            "reason" => provenance_text(row, "provenance_reason"),
            "reader_reachable" => provenance_bool(row, "provenance_reader_reachable"),
            "reader_reachable_path" => provenance_text(row, "provenance_reader_reachable_path"),
            "user_visible_evidence" => provenance_text(row, "provenance_user_visible_evidence"),
            "readers_benefit" => provenance_text(row, "provenance_readers_benefit"),
            "source" => provenance_text(row, "provenance_source"),
            "source_path" => provenance_text(row, "provenance_source_path"),
            "source_date" => provenance_date(row, "provenance_source_date"),
            "source_checksum" => provenance_text(row, "provenance_source_checksum"),
            "source_order" => provenance_integer(row, "provenance_source_order"),
            "importer_version" => provenance_text(row, "provenance_importer_version"),
            "raw_source" => provenance_text(row, "provenance_raw_source"),
            "source_pr_number" => provenance_integer(row, "provenance_source_pr_number"),
            "source_merge_sha" => provenance_text(row, "provenance_source_merge_sha"),
            "linked_issue" => provenance_integer(row, "provenance_linked_issue"),
            "inspected_issue_numbers" => {
                json!(row.get::<_, Vec<i64>>("provenance_inspected_issue_numbers"))
            }
            "scope_fences" => json!(row.get::<_, Vec<String>>("provenance_scope_fences")),
            "contradicting_evidence" => {
                json!(row.get::<_, Vec<String>>("provenance_contradicting_evidence"))
            }
            "linked_issues" => json!(row.get::<_, Vec<i64>>("provenance_linked_issues")),
            "closes" => json!(row.get::<_, Vec<i64>>("provenance_closes")),
            "changed_files" => json!(row.get::<_, Vec<String>>("provenance_changed_files")),
            "internal_engineering_terms" => {
                json!(row.get::<_, Vec<String>>("provenance_internal_engineering_terms"))
            }
            _ => continue,
        };
        map.insert(key, value);
    }
    Value::Object(map)
}
