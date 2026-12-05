#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_ids_follow_integer_path_semantics() {
        assert_eq!(parse_int_text("12"), Some(12));
        assert_eq!(parse_int_text("-3"), Some(-3));
        assert_eq!(parse_int_text("+4"), Some(4));
        assert_eq!(parse_int_text("1.5"), None);
        assert_eq!(parse_int_text("abc"), None);
        assert_eq!(parse_int_text(""), None);
        assert_eq!(parse_int_text("99999999999999999999"), None);
    }

    #[test]
    fn batch_body_validation_and_deduplication() {
        assert_eq!(
            parse_batch_thread_ids(br#"{"thread_ids":[3,1,3,2,"1"]}"#).unwrap(),
            vec![3, 1, 2]
        );
        for bad in [
            &br#"{"thread_ids":[]}"#[..],
            br#"{}"#,
            br#"{"thread_ids":"1"}"#,
            br#"{"thread_ids":[null]}"#,
            br#"{"thread_ids":["x"]}"#,
            b"not json",
        ] {
            assert!(parse_batch_thread_ids(bad).is_err());
        }
        let too_many = format!(
            "{{\"thread_ids\":[{}]}}",
            (1..=501)
                .map(|n| n.to_string())
                .collect::<Vec<_>>()
                .join(",")
        );
        assert!(parse_batch_thread_ids(too_many.as_bytes()).is_err());
    }

    #[test]
    fn ordered_batch_response_keeps_request_order() {
        let explanation = |blocked| BlockingExplanation {
            is_blocked: blocked,
            blocking_reasons: vec![],
            blocking_dependencies: vec![],
        };
        let response = BatchBlockingExplanationResponse {
            threads: OrderedExplanations(vec![(10, explanation(false)), (2, explanation(true))]),
        };
        let text = serde_json::to_string(&response).unwrap();
        assert!(text.find("\"10\"").unwrap() < text.find("\"2\"").unwrap());
    }

    #[test]
    fn interleaved_series_are_not_circular_but_backward_chain_is() {
        // issue: (id, thread, position, status)
        let issues = vec![
            (1, 100, 1, "unread".to_string()),
            (2, 100, 2, "unread".to_string()),
            (3, 200, 1, "unread".to_string()),
        ];
        // A#1 -> B#1 -> A#2: interleaved, acyclic with series order.
        let (edges, _) = reading_order_edges(&[(1, 3), (3, 2)], &issues);
        assert!(cyclic_components(&edges).is_empty());
        // A#2 -> B#1 -> A#1: backward chain closes a loop with A#1 -> A#2.
        let (edges, _) = reading_order_edges(&[(2, 3), (3, 1)], &issues);
        let components = cyclic_components(&edges);
        assert_eq!(components.len(), 1);
        assert_eq!(components[0], BTreeSet::from([1, 2, 3]));
    }

    #[test]
    fn read_issues_do_not_participate_in_cycles() {
        let issues = vec![
            (1, 100, 1, "read".to_string()),
            (2, 100, 2, "unread".to_string()),
            (3, 200, 1, "unread".to_string()),
        ];
        let (edges, _) = reading_order_edges(&[(2, 3), (3, 1)], &issues);
        assert!(cyclic_components(&edges).is_empty());
    }

    #[test]
    fn contract_documents_every_operation_and_stays_current() {
        let document = serde_json::to_value(thread_ordering_openapi()).unwrap();
        for path in [
            "/api/v1/threads/{thread_id}:getBlockingInfo",
            "/api/v1/threads:getBlockingInfo",
            "/api/v1/threads/{thread_id}/connected",
            "/api/v1/threads/{thread_id}/dependency-order-check",
            "/api/v1/threads/{thread_id}/issues:validateOrder",
            "/api/v1/threads/{thread_id}/reading-orders",
            "/api/v2/threads/{thread_id}/eligibility",
            "/api/v2/threads:explainEligibility",
        ] {
            assert!(document["paths"].get(path).is_some(), "{path}");
        }
        let expected = include_str!("../../contracts/thread-ordering-v1.openapi.json");
        let generated = thread_ordering_openapi().to_pretty_json().unwrap();
        assert_eq!(expected.trim_end(), generated.trim_end());
    }
}
