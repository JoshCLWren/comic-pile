use super::*;
use super::filter::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_parses_folder_search_and_bare_terms() {
        assert_eq!(
            parse_source_filter(None).expect("default filter"),
            SourceFilter::Folder(String::new())
        );
        assert_eq!(
            parse_source_filter(Some("all")).expect("whole catalog"),
            SourceFilter::All
        );
        assert_eq!(
            parse_source_filter(Some("*")).expect("whole catalog alias"),
            SourceFilter::All
        );
        assert_eq!(
            parse_source_filter(Some("folder:DC/Mister Miracle")).expect("folder"),
            SourceFilter::Folder("DC/Mister Miracle".to_string())
        );
        assert_eq!(
            parse_source_filter(Some("q:JLI")).expect("search"),
            SourceFilter::Search("JLI".to_string())
        );
        assert_eq!(
            parse_source_filter(Some("  Secret Wars  ")).expect("bare term"),
            SourceFilter::Search("Secret Wars".to_string())
        );
    }

    #[test]
    fn filter_rejects_traversal_and_control_characters() {
        for raw in [
            "folder:..",
            "folder:a/../b",
            "folder:a\\b",
            "folder:a\u{0001}b",
            "q:",
        ] {
            assert!(parse_source_filter(Some(raw)).is_err(), "accepted {raw:?}");
        }
        let too_long = format!("q:{}", "x".repeat(MAX_SEARCH_LENGTH + 1));
        assert!(parse_source_filter(Some(&too_long)).is_err());
    }

    #[test]
    fn order_by_is_allowlisted_and_canonicalized() {
        assert_eq!(parse_order_by(None).expect("default"), "name");
        assert_eq!(parse_order_by(Some("source_path")).expect("alias"), "path");
        assert_eq!(parse_order_by(Some("path")).expect("path"), "path");
        assert!(parse_order_by(Some("id; DROP TABLE users")).is_err());
    }

    #[test]
    fn page_size_is_bounded_before_any_allocation() {
        assert_eq!(
            parse_bounded_int("page_size", None, DEFAULT_PAGE_SIZE, MAX_PAGE_SIZE)
                .expect("default"),
            DEFAULT_PAGE_SIZE
        );
        assert!(parse_bounded_int("page_size", Some("0"), 50, 100).is_err());
        assert!(parse_bounded_int("page_size", Some("101"), 50, 100).is_err());
        assert!(parse_bounded_int("page_size", Some("abc"), 50, 100).is_err());
    }

    #[test]
    fn source_token_round_trips_and_rejects_mismatched_queries() {
        let filter = SourceFilter::Folder("DC".to_string());
        let token = encode_cursor(&SourcePageCursor {
            p: 2,
            f: filter.canonical(),
            o: "name".to_string(),
            s: 50,
        });
        let decoded = source_cursor(Some(&token), &filter, "name", 50).expect("valid token");
        assert_eq!(
            decoded,
            Some(SourcePageCursor {
                p: 2,
                f: "folder:DC".to_string(),
                o: "name".to_string(),
                s: 50,
            })
        );
        assert!(source_cursor(Some(&token), &filter, "path", 50).is_err());
        assert!(source_cursor(Some(&token), &filter, "name", 25).is_err());
        assert!(source_cursor(Some("not-a-token"), &filter, "name", 50).is_err());
    }

    #[test]
    fn source_token_decodes_utf8_filter_from_the_browser_cursor() {
        // Emitted by encodeSourcePageToken in frontend/src/services/api-cbl-sources.ts
        // with a non-ASCII search filter; the payload must be decoded as UTF-8 JSON.
        let token = "eyJwIjoyLCJmIjoicTpDYWbDqSIsIm8iOiJuYW1lIiwicyI6MjV9";
        let filter = SourceFilter::Search("Café".to_string());
        let decoded = source_cursor(Some(token), &filter, "name", 25).expect("valid cursor");
        assert_eq!(
            decoded,
            Some(SourcePageCursor {
                p: 2,
                f: "q:Café".to_string(),
                o: "name".to_string(),
                s: 25,
            })
        );
    }

    #[test]
    fn source_token_accepts_the_canonical_root_browser_cursor() {
        // Emitted by encodeSourcePageToken in frontend/src/services/api-cbl-sources.ts
        // for `browse({ page: 2, pageSize: 25 })` at the root folder. The browser
        // must spell the empty folder as `folder:` to match Folder("").canonical().
        let token = "eyJwIjoyLCJmIjoiZm9sZGVyOiIsIm8iOiJuYW1lIiwicyI6MjV9";
        let filter = parse_source_filter(Some("folder:")).expect("root filter");
        assert_eq!(filter, SourceFilter::Folder(String::new()));
        let decoded = source_cursor(Some(token), &filter, "name", 25).expect("valid cursor");
        assert_eq!(
            decoded,
            Some(SourcePageCursor {
                p: 2,
                f: "folder:".to_string(),
                o: "name".to_string(),
                s: 25,
            })
        );
        // The pre-fix browser token used an empty `f`, which must stay invalid.
        let legacy = encode_cursor(&SourcePageCursor {
            p: 2,
            f: String::new(),
            o: "name".to_string(),
            s: 25,
        });
        assert!(source_cursor(Some(&legacy), &filter, "name", 25).is_err());
    }

    #[test]
    fn occurrence_filter_requires_an_exact_issue_id() {
        assert_eq!(
            parse_occurrence_filter(Some("4000-123")).expect("bare id"),
            "4000-123"
        );
        assert_eq!(
            parse_occurrence_filter(Some(" comicvine_issue_id:4000-123 ")).expect("prefixed id"),
            "4000-123"
        );
        assert!(parse_occurrence_filter(None).is_err());
        assert!(parse_occurrence_filter(Some("  ")).is_err());
    }

    #[test]
    fn occurrence_token_round_trips_and_rejects_mismatched_ids_and_limits() {
        let token = encode_cursor(&OccurrencePageCursor {
            o: 50,
            s: 50,
            l: 50,
            f: "4000-123".to_string(),
        });
        assert_eq!(
            occurrence_cursor(Some(&token), "4000-123", 50, 50).expect("valid token"),
            Some(OccurrencePageCursor {
                o: 50,
                s: 50,
                l: 50,
                f: "4000-123".to_string(),
            })
        );
        assert!(occurrence_cursor(Some(&token), "4000-999", 50, 50).is_err());
        assert!(occurrence_cursor(Some(&token), "4000-123", 50, 25).is_err());
    }

    #[test]
    fn page_offset_uses_checked_arithmetic() {
        assert_eq!(page_offset(1, 50).expect("first page"), 0);
        assert_eq!(page_offset(3, 50).expect("third page"), 100);
        assert!(page_offset(i64::MAX, 100).is_err());
    }
}
