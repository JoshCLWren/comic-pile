//! Odd fixture shapes and refusal paths for the #7646 normalization: non-string
//! factors, effort values outside the CHECK sets, nullable effort fields, and
//! integer numeric JSON literals.

use super::*;

#[tokio::test]
async fn non_string_factor_element_aborts_the_migration() {
    assert_malformed_raises(
        "non-string factor",
        r#"[{"candidate_id": 764601, "weight": 1.0, "factors": [42],
             "effort_minutes": null, "effort_band": "unknown",
             "effort_source": "unknown", "effort_confidence": 0.0,
             "effort_sample_count": 0}]"#,
        "recommendation_candidates normalization refused: 1 factors elements are not strings; nothing was copied",
    )
    .await;
}

#[tokio::test]
async fn effort_band_or_source_outside_check_sets_aborts_the_migration() {
    assert_malformed_raises(
        "bad effort band and source",
        r#"[{"candidate_id": 764601, "weight": 1.0, "factors": [],
             "effort_minutes": 12.5, "effort_band": "extreme",
             "effort_source": "unknown", "effort_confidence": 0.5,
             "effort_sample_count": 1},
            {"candidate_id": 764602, "weight": 2.0, "factors": [],
             "effort_minutes": null, "effort_band": "light",
             "effort_source": "vibes", "effort_confidence": 0.25,
             "effort_sample_count": 3}]"#,
        "recommendation_candidates normalization refused: 2 candidate_factors elements hold an effort band/source outside the documented CHECK sets; nothing was copied",
    )
    .await;
}

/// Every optional effort column can be SQL NULL while the JSON keys are present
/// with the JSON value null, and Postgres numeric JSON literals may be integers
/// where the target column is double precision. The copied rows must keep those
/// values and still reproduce the JSON exactly.
#[tokio::test]
async fn null_effort_fields_and_integer_numeric_literals_round_trip() {
    let migrations = real_migrations();
    let version = target_version(&migrations);
    let prior = refinery_migrations(&migrations, version - 1);
    let normalized = refinery_migrations(&migrations, version);

    let db = Scratch::create().await;
    let mut client = db.client().await;
    run_migrations(&mut client, &prior).await;
    client.batch_execute("RESET ALL").await.unwrap();
    client
        .batch_execute(
            r#"
            INSERT INTO public.users (id, username)
            VALUES (764800, 'odd-owner');
            INSERT INTO public.threads
              (id, user_id, title, format, issues_remaining, queue_position, status)
            VALUES
              (764801, 764800, 'Odd A', 'Comic', 1, 1, 'active'),
              (764802, 764800, 'Odd B', 'Comic', 1, 2, 'active');
            INSERT INTO public.events (id, type, "timestamp", user_id)
            VALUES (764810, 'roll', NOW(), 764800);
            INSERT INTO public.recommendation_contexts
              (id, event_id, created_at, intent, intent_source, candidate_factors)
            VALUES
              (764820, 764810, NOW(), 'balanced', 'default',
               '[{"candidate_id": 764801, "weight": 3, "factors": [],
                  "effort_minutes": null, "effort_band": null,
                  "effort_source": null, "effort_confidence": null,
                  "effort_sample_count": null},
                 {"candidate_id": 764802, "weight": 1, "factors": ["reason"],
                  "effort_minutes": 0, "effort_band": "deep",
                  "effort_source": "observed_issue", "effort_confidence": 1,
                  "effort_sample_count": 0}]'::json);
            "#,
        )
        .await
        .unwrap();
    run_migrations(&mut client, &normalized).await;

    let candidates: Vec<String> = client
        .query(
            "SELECT format('%s|%s|%s|%s|%s|%s|%s|%s|%s',
                          context_id, position, candidate_id, weight,
                          coalesce(effort_minutes::text, 'NULL'),
                          coalesce(effort_band, 'NULL'),
                          coalesce(effort_source, 'NULL'),
                          coalesce(effort_confidence::text, 'NULL'),
                          coalesce(effort_sample_count::text, 'NULL'))
             FROM public.recommendation_candidates
             ORDER BY context_id, position",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(
        candidates,
        vec![
            "764820|0|764801|3|NULL|NULL|NULL|NULL|NULL",
            "764820|1|764802|1|0|deep|observed_issue|1|0",
        ]
    );

    let mismatches: i64 = client
        .query_one(
            r#"
            WITH rebuilt AS (
                SELECT rc.id AS context_id,
                       (
                           SELECT jsonb_agg(candidate.element ORDER BY candidate.position)
                           FROM (
                               SELECT c.position,
                                      jsonb_build_object(
                                          'candidate_id', c.candidate_id,
                                          'weight', c.weight,
                                          'factors', coalesce(
                                              (SELECT jsonb_agg(f.factor ORDER BY f.factor_position)
                                               FROM public.recommendation_candidate_factors AS f
                                               WHERE f.context_id = c.context_id
                                                 AND f.position = c.position),
                                              '[]'::jsonb),
                                          'effort_minutes', c.effort_minutes,
                                          'effort_band', c.effort_band,
                                          'effort_source', c.effort_source,
                                          'effort_confidence', c.effort_confidence,
                                          'effort_sample_count', c.effort_sample_count
                                      ) AS element
                               FROM public.recommendation_candidates AS c
                               WHERE c.context_id = rc.id
                           ) AS candidate
                       ) AS payload
                FROM public.recommendation_contexts AS rc
            )
            SELECT count(*)
            FROM rebuilt AS r
            JOIN public.recommendation_contexts AS rc ON rc.id = r.context_id
            WHERE coalesce(r.payload, '[]'::jsonb)
                  IS DISTINCT FROM coalesce(
                      nullif(rc.candidate_factors::jsonb, 'null'::jsonb), '[]'::jsonb)
            "#,
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(mismatches, 0, "typed rows must reproduce the JSON exactly");

    drop(client);
    db.drop_database().await;
}
