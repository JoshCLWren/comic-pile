//! Catalog checks for the database-defaults schema guard (#7592).
//!
//! The guard enforces three rules from `docs/DATABASE_DEFAULTS_ADR.md`:
//! R1 no `json`/`jsonb` data columns, R2 every `*_id`/`*_ids` column is a real
//! FK, and R3 every FK has an index whose leading columns match. Exemptions
//! live in the schema as column comments: `external-id` for provider ids,
//! `retired-id` for a local id whose target table was removed, and
//! `legacy: #<issue>` for debt owned by an open issue.
//!
//! Test scaffolding only: unwraps may panic loudly in tests, never in handlers.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone)]
pub struct Column {
    pub table: String,
    pub name: String,
    pub type_name: String,
    pub is_array: bool,
    pub comment: String,
}

#[derive(Debug, Clone)]
pub struct ForeignKey {
    pub table: String,
    pub name: String,
    pub columns: Vec<String>,
    pub indexed: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Catalog {
    pub columns: Vec<Column>,
    pub foreign_keys: Vec<ForeignKey>,
    /// `(table, column)` pairs that participate in at least one FK constraint.
    pub fk_columns: BTreeSet<(String, String)>,
}

/// Read the public base tables, columns, comments, and FK constraints.
pub async fn load_catalog(
    client: &tokio_postgres::Client,
) -> Result<Catalog, tokio_postgres::Error> {
    let column_rows = client
        .query(
            "SELECT c.relname, a.attname, t.typname, t.typcategory = 'A', \
                    COALESCE(col_description(c.oid, a.attnum), '') \
             FROM pg_class c \
             JOIN pg_namespace n ON n.oid = c.relnamespace \
             JOIN pg_attribute a ON a.attrelid = c.oid \
             JOIN pg_type t ON t.oid = a.atttypid \
             WHERE n.nspname = 'public' \
               AND c.relkind IN ('r', 'p') \
               AND a.attnum > 0 \
               AND NOT a.attisdropped \
             ORDER BY c.relname, a.attname",
            &[],
        )
        .await?;
    let columns = column_rows
        .iter()
        .map(|row| Column {
            table: row.get(0),
            name: row.get(1),
            type_name: row.get(2),
            is_array: row.get(3),
            comment: row.get(4),
        })
        .collect::<Vec<_>>();

    let fk_rows = client
        .query(
            "SELECT c.relname, k.conname, \
                    ARRAY( \
                        SELECT a.attname \
                        FROM unnest(k.conkey) WITH ORDINALITY AS u(attnum, ord) \
                        JOIN pg_attribute a \
                          ON a.attrelid = k.conrelid AND a.attnum = u.attnum \
                        ORDER BY u.ord \
                    ), \
                    EXISTS ( \
                        SELECT 1 FROM pg_index i \
                        WHERE i.indrelid = k.conrelid \
                          AND i.indisvalid \
                          AND i.indisready \
                          AND i.indnkeyatts >= array_length(k.conkey, 1) \
                          AND (i.indkey::int2[])[0:array_length(k.conkey, 1) - 1] = k.conkey \
                    ) \
             FROM pg_constraint k \
             JOIN pg_class c ON c.oid = k.conrelid \
             JOIN pg_namespace n ON n.oid = c.relnamespace \
             WHERE k.contype = 'f' AND n.nspname = 'public' \
             ORDER BY c.relname, k.conname",
            &[],
        )
        .await?;
    let foreign_keys = fk_rows
        .iter()
        .map(|row| ForeignKey {
            table: row.get(0),
            name: row.get(1),
            columns: row.get(2),
            indexed: row.get(3),
        })
        .collect::<Vec<_>>();

    let mut fk_columns = BTreeSet::new();
    for fk in &foreign_keys {
        for column in &fk.columns {
            fk_columns.insert((fk.table.clone(), column.clone()));
        }
    }
    Ok(Catalog {
        columns,
        foreign_keys,
        fk_columns,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Marker {
    None,
    ExternalId,
    RetiredId,
    Legacy(i64),
    InvalidLegacy,
}

fn marker(comment: &str) -> Marker {
    let trimmed = comment.trim();
    if trimmed.starts_with("external-id") {
        return Marker::ExternalId;
    }
    if trimmed.starts_with("retired-id") {
        return Marker::RetiredId;
    }
    if let Some(rest) = trimmed.strip_prefix("legacy:") {
        if let Some(digits) = rest.trim_start().strip_prefix('#') {
            let number: String = digits.chars().take_while(char::is_ascii_digit).collect();
            if let Ok(issue) = number.parse::<i64>() {
                return Marker::Legacy(issue);
            }
        }
        return Marker::InvalidLegacy;
    }
    Marker::None
}

/// Every issue number named by a `legacy:` column comment.
pub fn legacy_issues(catalog: &Catalog) -> BTreeSet<i64> {
    catalog
        .columns
        .iter()
        .filter_map(|column| match marker(&column.comment) {
            Marker::Legacy(issue) => Some(issue),
            _ => None,
        })
        .collect()
}

fn is_json(column: &Column) -> bool {
    matches!(column.type_name.as_str(), "json" | "jsonb")
}

fn is_id_column(column: &Column) -> bool {
    let named = column.name.ends_with("_id") || column.name.ends_with("_ids");
    let typed = column.is_array
        || matches!(
            column.type_name.as_str(),
            "int2" | "int4" | "int8" | "json" | "jsonb"
        );
    named && typed
}

/// Return every guard violation. `issue_open` maps each issue named by a
/// `legacy:` comment to its state: `Some(true)` open, `Some(false)` closed.
/// A missing or `None` entry is unresolved and fails closed, so an exemption
/// cannot land before its owning issue is recorded. See `LEGACY_ISSUE_STATES`
/// in `tests/schema_defaults_guard.rs` for the recorded state.
pub fn evaluate(catalog: &Catalog, issue_open: &BTreeMap<i64, Option<bool>>) -> Vec<String> {
    let mut violations = Vec::new();
    let markers: BTreeMap<(&str, &str), Marker> = catalog
        .columns
        .iter()
        .map(|column| {
            (
                (column.table.as_str(), column.name.as_str()),
                marker(&column.comment),
            )
        })
        .collect();

    for column in &catalog.columns {
        let name = format!("public.{}.{}", column.table, column.name);
        let column_marker = marker(&column.comment);
        match &column_marker {
            Marker::InvalidLegacy => violations.push(format!(
                "{name}: malformed legacy comment {:?}; use 'legacy: #<issue>'",
                column.comment
            )),
            Marker::Legacy(issue) => match issue_open.get(issue).copied().flatten() {
                Some(true) => {}
                Some(false) => violations.push(format!(
                    "{name}: legacy: #{issue} points at a closed issue; remove the exemption"
                )),
                // An exemption nobody resolved is unverified debt, not an exemption.
                None => violations.push(format!(
                    "{name}: legacy: #{issue} has no recorded open/closed state; record it \
                     before relying on the exemption"
                )),
            },
            Marker::None | Marker::ExternalId | Marker::RetiredId => {}
        }

        if is_json(column) && !matches!(column_marker, Marker::Legacy(_)) {
            violations.push(format!(
                "{name} ({}): json data column needs 'legacy: #<open issue>' until removed (R1)",
                column.type_name
            ));
        }

        if is_id_column(column)
            && !catalog
                .fk_columns
                .contains(&(column.table.clone(), column.name.clone()))
            && !matches!(
                column_marker,
                Marker::Legacy(_) | Marker::ExternalId | Marker::RetiredId
            )
        {
            violations.push(format!(
                "{name} ({}): id column has no FK, no 'external-id', 'retired-id', or \
                 'legacy: #<open issue>' comment (R2)",
                column.type_name
            ));
        }
    }

    for fk in &catalog.foreign_keys {
        if fk.indexed {
            continue;
        }
        let exempt = fk.columns.iter().any(|column| {
            matches!(
                markers.get(&(fk.table.as_str(), column.as_str())),
                Some(Marker::Legacy(_))
            )
        });
        if !exempt {
            violations.push(format!(
                "public.{}({}): foreign key {} has no index with these leading columns (R3)",
                fk.table,
                fk.columns.join(", "),
                fk.name
            ));
        }
    }

    violations
}
