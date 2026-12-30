//! Shared normalization for punctuation-insensitive search matching.
//!
//! Search matching ignores case, spacing and punctuation on both sides: a
//! query and a title are normalized with the same rule, and the ordinary
//! substring match then runs on the normalized values. The literal ILIKE
//! metacharacters `%`, `_` and `\` survive normalization so a query that
//! contains them still matches them literally; the search paths escape the
//! query before the database sees it.

/// Characters the search normalization keeps: ASCII alphanumerics plus the
/// literal ILIKE metacharacters `%`, `_` and `\`.
pub fn is_search_kept(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || matches!(ch, '%' | '_' | '\\')
}

/// Normalize a search query or a title: case-fold, then drop every character
/// that is not kept, so hyphens, spaces and other punctuation are ignored.
pub fn normalize_search_text(value: &str) -> String {
    value.to_lowercase().chars().filter(|c| is_search_kept(*c)).collect()
}

/// SQL literal for the character class that drops every character the
/// normalization does not keep.
const DROP_NON_KEPT: &str = r"'[^[:alnum:]%_\\]'";

/// SQL expression that normalizes `expr` the same way as
/// [`normalize_search_text`].
pub fn normalize_sql_expr(expr: &str) -> String {
    format!("regexp_replace(lower({expr}), {DROP_NON_KEPT}, '', 'g')")
}

/// SQL fragment: a non-empty normalized search is a substring of the
/// normalized column value.
pub fn normalized_title_match(search_param: &str, column: &str) -> String {
    let norm_search = normalize_sql_expr(search_param);
    let norm_column = normalize_sql_expr(column);
    format!("({norm_search} <> '' AND position({norm_search} IN {norm_column}) > 0)")
}

/// SQL fragment replacing a title search predicate, for example
/// `AND ($4 = '' OR t.title ILIKE '%' || $4 || '%')`.
pub fn title_search_predicate(search_param: &str, column: &str) -> String {
    format!(
        "AND ({search_param} = '' OR {})",
        normalized_title_match(search_param, column)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalization_ignores_case_spacing_and_punctuation() {
        assert_eq!(normalize_search_text("Star-Lord"), "starlord");
        assert_eq!(normalize_search_text("star lord"), "starlord");
        assert_eq!(normalize_search_text("STAR_LORD"), "star_lord");
        assert_eq!(normalize_search_text("a%b_c\\d"), "a%b_c\\d");
        assert_eq!(normalize_search_text("!!!"), "");
    }

    #[test]
    fn normalize_sql_expr_keeps_the_literal_metacharacters() {
        let expr = normalize_sql_expr("$4");
        assert!(
            expr.contains("regexp_replace(lower($4)"),
            "unexpected expression: {expr}"
        );
        assert!(
            expr.contains(r"'[^[:alnum:]%_\\]'"),
            "unexpected drop class: {expr}"
        );
    }

    #[test]
    fn title_search_predicate_normalizes_the_query_and_the_title() {
        let predicate = title_search_predicate("$4", "t.title");
        assert!(predicate.contains("$4 = ''"), "gate missing: {predicate}");
        assert!(
            predicate.contains("regexp_replace(lower($4)"),
            "query must be normalized: {predicate}"
        );
        assert!(
            predicate.contains("regexp_replace(lower(t.title)"),
            "title must be normalized: {predicate}"
        );
        assert!(predicate.contains("position("), "substring test missing: {predicate}");
        assert!(
            predicate.contains("<> ''"),
            "an empty normalized query must match nothing: {predicate}"
        );
    }
}
