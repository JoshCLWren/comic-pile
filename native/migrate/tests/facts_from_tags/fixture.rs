#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Local disposable Postgres fixture for the #8271 tag-fact review test.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static NEXT_DB_SEQUENCE: AtomicU64 = AtomicU64::new(0);

use comicpile_migrate::{connect, run};
use tokio_postgres::Client;

pub struct Fixture {
    pub client: Client,
    admin_url: String,
    temp_url: String,
    temp_db: String,
    pub admin_user: i32,
    pub reader_user: i32,
    pub catalog_issue_a: i64,
    pub catalog_series: i64,
    pub ben: i64,
    pub defenders: i64,
    pub big_arc: i64,
    pub ace_one: i64,
    pub ace_two: i64,
    pub entities_before: i64,
}

impl Fixture {
    pub async fn new() -> Self {
        let admin_url = std::env::var("RUST_ROLL_TEST_DATABASE_URL")
            .or_else(|_| std::env::var("MIGRATE_DATABASE_URL"))
            .or_else(|_| std::env::var("DATABASE_URL"))
            .expect(
                "RUST_ROLL_TEST_DATABASE_URL, MIGRATE_DATABASE_URL, or DATABASE_URL is required",
            );
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let sequence = NEXT_DB_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let temp_db = format!(
            "comicpile_facts_from_tags_{}_{}_{}",
            std::process::id(),
            nanos,
            sequence
        );
        let admin_client = connect(&admin_url).await.expect("connect admin db");
        admin_client
            .batch_execute(&format!("CREATE DATABASE \"{temp_db}\""))
            .await
            .expect("create temp db");
        let (base, query) = match admin_url.split_once('?') {
            Some((base, query)) => (base, Some(query)),
            None => (admin_url.as_str(), None),
        };
        let prefix = base.rsplit_once('/').map(|(p, _)| p).expect("url path");
        let temp_url = match query {
            Some(query) => format!("{prefix}/{temp_db}?{query}"),
            None => format!("{prefix}/{temp_db}"),
        };
        let mut client = connect(&temp_url).await.expect("connect temp db");
        run(&mut client).await.expect("run migrations");

        // Applying the migration must not have populated the review report.
        assert_eq!(
            count(
                &client,
                "SELECT COUNT(*) FROM public.fact_tag_copy_reviews",
                &[]
            )
            .await,
            0,
            "migration applies no automatic data copy"
        );

        let admin_user: i32 = client
            .query_one(
                "INSERT INTO public.users (username, is_admin) \
                 VALUES ('facts-admin', true) RETURNING id",
                &[],
            )
            .await
            .expect("admin user")
            .get(0);
        let reader_user: i32 = client
            .query_one(
                "INSERT INTO public.users (username, is_admin) \
                 VALUES ('facts-reader', false) RETURNING id",
                &[],
            )
            .await
            .expect("reader user")
            .get(0);

        let series_identity: i32 = client
            .query_one(
                "INSERT INTO public.external_identities \
                    (provider, entity_type, external_id, metadata_json, created_at, updated_at) \
                 VALUES ('comicvine', 'series', '4050-700', '{}'::json, now(), now()) \
                 RETURNING id",
                &[],
            )
            .await
            .expect("series identity")
            .get(0);
        let catalog_series: i64 = client
            .query_one(
                "INSERT INTO public.catalog_series \
                    (canonical_external_identity_id, created_at, updated_at) \
                 VALUES ($1, now(), now()) RETURNING id",
                &[&series_identity],
            )
            .await
            .expect("catalog series")
            .get(0);

        let mut issue_identities = Vec::new();
        for external in ["4000-701", "4000-702", "4000-703"] {
            let identity: i32 = client
                .query_one(
                    "INSERT INTO public.external_identities \
                        (provider, entity_type, external_id, metadata_json, created_at, updated_at) \
                     VALUES ('comicvine', 'issue', $1, '{}'::json, now(), now()) \
                     RETURNING id",
                    &[&external],
                )
                .await
                .expect("issue identity")
                .get(0);
            issue_identities.push(identity);
        }
        let mut catalog_issues = Vec::new();
        for identity in &issue_identities {
            let id: i64 = client
                .query_one(
                    "INSERT INTO public.catalog_issues \
                        (canonical_external_identity_id, catalog_series_id, created_at, updated_at) \
                     VALUES ($1, $2, now(), now()) RETURNING id",
                    &[identity, &catalog_series],
                )
                .await
                .expect("catalog issue")
                .get(0);
            catalog_issues.push(id);
        }
        let catalog_issue_a = catalog_issues[0];

        let thread_a: i32 = client
            .query_one(
                "INSERT INTO public.threads \
                    (title, format, issues_remaining, queue_position, status, user_id, catalog_series_id) \
                 VALUES ('Thread A', 'single', 1, 1, 'active', $1, $2) RETURNING id",
                &[&reader_user, &catalog_series],
            )
            .await
            .expect("thread A")
            .get(0);
        let thread_b: i32 = client
            .query_one(
                "INSERT INTO public.threads \
                    (title, format, issues_remaining, queue_position, status, user_id, catalog_series_id) \
                 VALUES ('Thread B', 'single', 1, 1, 'active', $1, $2) RETURNING id",
                &[&reader_user, &catalog_series],
            )
            .await
            .expect("thread B")
            .get(0);

        let issue_a: i32 = client
            .query_one(
                "INSERT INTO public.issues \
                    (thread_id, issue_number, status, created_at, \"position\", catalog_issue_id) \
                 VALUES ($1, '1', 'unread', now(), 1, $2) RETURNING id",
                &[&thread_a, &catalog_issue_a],
            )
            .await
            .expect("issue A")
            .get(0);
        let issue_unmapped: i32 = client
            .query_one(
                "INSERT INTO public.issues \
                    (thread_id, issue_number, status, created_at, \"position\", catalog_issue_id) \
                 VALUES ($1, '2', 'unread', now(), 2, NULL) RETURNING id",
                &[&thread_a],
            )
            .await
            .expect("unmapped issue")
            .get(0);

        let ben = insert_entity(&client, "character", "Ben Urich").await;
        let defenders = insert_entity(&client, "team", "Defenders").await;
        let big_arc = insert_entity(&client, "story_arc", "Big Arc").await;
        let ace_one = insert_entity(&client, "character", "Ace").await;
        let ace_two = insert_entity(&client, "character", "Ace").await;
        assert_ne!(
            ace_one, ace_two,
            "same-name characters are distinct entities"
        );
        let existing_hero = insert_entity(&client, "character", "Existing Hero").await;
        insert_entity(&client, "character", "Private Hero").await;
        insert_entity(&client, "character", "No Provenance").await;
        insert_entity(&client, "character", "Unmapped Hero").await;
        let entities_before = count(&client, "SELECT COUNT(*) FROM public.entities", &[]).await;

        // A fact that already exists from another source is not tag-only.
        client
            .execute(
                "INSERT INTO public.facts \
                    (subject_catalog_issue_id, entity_id, fact_kind) \
                 VALUES ($1, $2, 'character')",
                &[&catalog_issue_a, &existing_hero],
            )
            .await
            .expect("pre-existing fact");

        let t_ben = insert_tag(&client, "character:Ben Urich", "global", None).await;
        assign_tag(&client, t_ben, Some(issue_a), None).await;
        let t_defenders = insert_tag(&client, "team:Defenders", "global", None).await;
        assign_tag(&client, t_defenders, Some(issue_a), None).await;
        let t_arc = insert_tag(&client, "arc:Big Arc", "global", None).await;
        assign_tag(&client, t_arc, None, Some(thread_b)).await;
        let t_ace = insert_tag(&client, "character:Ace", "global", None).await;
        assign_tag(&client, t_ace, Some(issue_a), None).await;
        let t_private = insert_tag(
            &client,
            "character:Private Hero",
            "private",
            Some(admin_user),
        )
        .await;
        assign_tag(&client, t_private, Some(issue_a), None).await;
        let t_unknown = insert_tag(&client, "character:Unknown Person", "global", None).await;
        assign_tag(&client, t_unknown, Some(issue_a), None).await;
        let t_no_provenance = insert_tag(&client, "character:No Provenance", "global", None).await;
        assign_tag(&client, t_no_provenance, Some(issue_a), None).await;
        let t_unmapped = insert_tag(&client, "character:Unmapped Hero", "global", None).await;
        assign_tag(&client, t_unmapped, Some(issue_unmapped), None).await;
        let t_existing = insert_tag(&client, "character:Existing Hero", "global", None).await;
        assign_tag(&client, t_existing, Some(issue_a), None).await;
        let t_empty = insert_tag(&client, "character:", "global", None).await;
        assign_tag(&client, t_empty, Some(issue_a), None).await;
        let t_wrong_kind = insert_tag(&client, "character:Defenders", "global", None).await;
        assign_tag(&client, t_wrong_kind, Some(issue_a), None).await;
        let t_other = insert_tag(&client, "favorite", "global", None).await;
        assign_tag(&client, t_other, Some(issue_a), None).await;

        Self {
            client,
            admin_url,
            temp_url,
            temp_db,
            admin_user,
            reader_user,
            catalog_issue_a,
            catalog_series,
            ben,
            defenders,
            big_arc,
            ace_one,
            ace_two,
            entities_before,
        }
    }

    /// A second independent connection to the same disposable database, for
    /// concurrent sibling-writer tests.
    pub async fn connect_another(&self) -> Client {
        connect(&self.temp_url)
            .await
            .expect("connect second client to temp db")
    }

    pub async fn cleanup(self) {
        drop(self.client);
        let admin_client = connect(&self.admin_url)
            .await
            .expect("connect admin db for cleanup");
        admin_client
            .batch_execute(&format!("DROP DATABASE \"{}\" WITH (FORCE)", self.temp_db))
            .await
            .expect("drop temp db");
    }
}

pub async fn count(
    client: &Client,
    sql: &str,
    params: &[&(dyn tokio_postgres::types::ToSql + Sync)],
) -> i64 {
    client.query_one(sql, params).await.expect("count").get(0)
}

pub async fn scalar_i64(
    client: &Client,
    sql: &str,
    params: &[&(dyn tokio_postgres::types::ToSql + Sync)],
) -> i64 {
    client.query_one(sql, params).await.expect("scalar").get(0)
}

pub async fn exec(
    client: &Client,
    sql: &str,
    params: &[&(dyn tokio_postgres::types::ToSql + Sync)],
) {
    client.execute(sql, params).await.expect("execute");
}

/// Exact, ordered content of both tag tables (tag rows and assignments).
pub async fn tag_snapshot(client: &Client) -> (Vec<String>, Vec<String>) {
    let tags = client
        .query("SELECT t::text FROM public.tags t ORDER BY t.id", &[])
        .await
        .expect("tag rows")
        .into_iter()
        .map(|row| row.get::<_, String>(0))
        .collect();
    let assignments = client
        .query(
            "SELECT a::text FROM public.tag_assignments_arc a ORDER BY a.id",
            &[],
        )
        .await
        .expect("assignment rows")
        .into_iter()
        .map(|row| row.get::<_, String>(0))
        .collect();
    (tags, assignments)
}

pub async fn reason_count(client: &Client, reason: &str) -> i64 {
    count(
        client,
        "SELECT COUNT(*) FROM public.fact_tag_copy_reviews WHERE reason = $1",
        &[&reason],
    )
    .await
}

pub async fn review_id(client: &Client, tag_name: &str) -> i64 {
    scalar_i64(
        client,
        "SELECT r.id FROM public.fact_tag_copy_reviews r \
         JOIN public.tags t ON t.id = r.tag_id \
         WHERE t.name = $1",
        &[&tag_name],
    )
    .await
}

pub fn sqlstate_of(error: &tokio_postgres::Error) -> String {
    error
        .as_db_error()
        .map(|err| err.code().code().to_owned())
        .unwrap_or_default()
}

pub async fn insert_entity(client: &Client, kind: &str, name: &str) -> i64 {
    client
        .query_one(
            "INSERT INTO public.entities (kind, display_name, normalized_name) \
             VALUES ($1::text::public.entity_kind, $2, $3) RETURNING id",
            &[&kind, &name, &name.to_ascii_lowercase()],
        )
        .await
        .expect("entity")
        .get(0)
}

pub async fn insert_tag(
    client: &Client,
    name: &str,
    scope: &str,
    owner_user_id: Option<i32>,
) -> i32 {
    client
        .query_one(
            "INSERT INTO public.tags \
                (name, normalized_name, scope, owner_user_id, color, created_at, updated_at) \
             VALUES ($1::varchar, lower($1::varchar), $2, $3, '#DC2626', now(), now()) \
             RETURNING id",
            &[&name, &scope, &owner_user_id],
        )
        .await
        .expect("tag")
        .get(0)
}

pub async fn assign_tag(
    client: &Client,
    tag_id: i32,
    issue_id: Option<i32>,
    thread_id: Option<i32>,
) {
    client
        .execute(
            "INSERT INTO public.tag_assignments_arc \
                (tag_id, created_at, issue_id, thread_id) \
             VALUES ($1, now(), $2, $3)",
            &[&tag_id, &issue_id, &thread_id],
        )
        .await
        .expect("tag assignment");
}
