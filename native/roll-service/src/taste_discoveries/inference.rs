//! Set-based port of the baseline-relative inference from #1745.
//! The discovery transaction owns refresh and prompt cooldown; only inferred
//! metrics are changed, never explicit verdict or suppression columns.

pub(super) const REFRESH_SQL: &str = include_str!("inference.sql");

#[cfg(test)]
mod tests {
    use super::super::*;
    use crate::test_support;

    #[tokio::test]
    async fn fresh_discovery_infers_owned_distinct_ratings_and_preserves_verdicts() {
        let state = test_support::test_state(4)
            .await
            .expect("disposable taste database");
        let _guard = test_support::reset_for_test(&state).await;
        let connection = db::checkout(&state).await.expect("fixture connection");
        connection
            .batch_execute(
                r#"INSERT INTO users (id, username) VALUES
                    (7301, 'taste-inference-owner'), (7302, 'taste-inference-other');
                INSERT INTO threads (id, user_id, title, status, issues_remaining, queue_position, created_at)
                    VALUES (7311, 7301, 'A', 'active', 0, 1, now()),
                           (7312, 7301, 'B', 'active', 0, 2, now()),
                           (7313, 7302, 'Foreign', 'active', 0, 1, now());
                INSERT INTO issues (id, thread_id, issue_number, status, position, created_at)
                    SELECT 7400+n, CASE WHEN n=3 THEN 7312 ELSE 7311 END,
                           n::text, 'read', n, now() FROM generate_series(1,9) AS n;
                INSERT INTO issues (id, thread_id, issue_number, status, position, created_at)
                    VALUES (7410, 7313, '1', 'read', 1, now());
                INSERT INTO events (type, timestamp, user_id, thread_id, issue_id, rating)
                    SELECT 'rate', now(), 7301, thread_id, id,
                           CASE WHEN id<=7403 THEN 5 ELSE 1 END
                    FROM issues WHERE id BETWEEN 7401 AND 7409;
                INSERT INTO events (type, timestamp, user_id, thread_id, issue_id, rating, context)
                    VALUES ('rate', now()+interval '1 second', 7301, 7311, 7401, 1,
                            '{"undone_by_snapshot_id":1}'),
                           ('rate', now()+interval '1 second', 7302, 7313, 7410, 5, NULL);
                INSERT INTO external_identities
                    (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
                    SELECT 7500+n, 'comicvine', 'issue', '4000-'||n,
                           '{"creator_credits":[{"id":77,"name":"Example Writer","role":"writer"},{"id":77,"name":"Example Writer","role":"writer"}]}'::json,
                           now(), now() FROM generate_series(1,4) AS n;
                INSERT INTO issue_external_identity_mappings
                    (issue_id, external_identity_id, status, created_at, updated_at, evidence_json)
                    VALUES (7401,7501,'confirmed',now(),now(),'{}'),
                           (7402,7502,'confirmed',now(),now(),'{}'),
                           (7403,7503,'confirmed',now(),now(),'{}'),
                           (7410,7504,'confirmed',now(),now(),'{}');"#,
            )
            .await
            .expect("seed rated issues, not taste signals");
        drop(connection);

        let (first, second) = tokio::join!(
            v2::list_taste_discoveries_v2(
                State(state.clone()),
                RawQuery(None),
                VerifiedAccessClaims::for_test("taste-inference-owner", "taste-first", 0),
            ),
            v2::list_taste_discoveries_v2(
                State(state.clone()),
                RawQuery(None),
                VerifiedAccessClaims::for_test("taste-inference-owner", "taste-second", 0),
            )
        );
        let mut discoveries = first.expect("first request").0.discoveries;
        discoveries.extend(second.expect("concurrent request").0.discoveries);
        assert_eq!(discoveries.len(), 1, "one prompt across concurrent requests");
        let discovery = &discoveries[0];
        assert_eq!(discovery.external_key, "creator:writer:77");
        assert_eq!(discovery.evidence_count, 3);
        assert_eq!(discovery.distinct_thread_count, 2);

        let connection = db::checkout(&state).await.expect("inspect inference");
        connection
            .execute(
                "UPDATE taste_signals SET user_verdict = 'confirmed', verdict_at = now() WHERE id = $1",
                &[&discovery.id],
            )
            .await
            .expect("record verdict");
        connection
            .execute(
                "UPDATE issues SET status = 'unread' WHERE id BETWEEN 7401 AND 7403",
                &[],
            )
            .await
            .expect("remove effective evidence");
        drop(connection);

        let Json(after) = v2::list_taste_discoveries_v2(
            State(state.clone()),
            RawQuery(None),
            VerifiedAccessClaims::for_test("taste-inference-owner", "taste-third", 0),
        )
        .await
        .expect("refresh after evidence removal");
        assert!(after.discoveries.is_empty());
        let connection = db::checkout(&state)
            .await
            .expect("inspect refreshed signal");
        let row = connection
            .query_one(
                "SELECT evidence_count, user_verdict, last_prompted_at IS NOT NULL FROM taste_signals WHERE id = $1",
                &[&discovery.id],
            )
            .await
            .expect("same durable signal");
        assert_eq!(row.get::<_, i32>(0), 0);
        assert_eq!(
            row.get::<_, Option<String>>(1).as_deref(),
            Some("confirmed")
        );
        assert!(row.get::<_, bool>(2));
        let foreign_count: i64 = connection
            .query_one(
                "SELECT count(*) FROM taste_signals WHERE user_id = 7302",
                &[],
            )
            .await
            .expect("foreign account untouched")
            .get(0);
        assert_eq!(foreign_count, 0);
    }
}
