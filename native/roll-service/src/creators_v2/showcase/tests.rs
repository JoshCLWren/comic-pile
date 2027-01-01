//! SQL parity regressions for the set-based showcase (#8355).
//!
//! The eligibility, ordering, cover selection and paging of
//! `GET /api/v2/creators/showcase` run in SQL now, so the SQL helpers must
//! agree byte-for-byte with the Rust implementations they replaced. Every
//! assertion here pins one of the session-local helper functions against its
//! Rust counterpart:
//!
//! - `showcase_sha256` against `sha2::Sha256` (the seed traversal order and
//!   the seeded tie-break of equal-rated issues),
//! - `showcase_manual_creator_id` against `manual_creator_id` (the manual
//!   creator key space),
//! - `showcase_display_cover_url` against `covers::display_cover_url` (the
//!   provider size-alias rule),
//! - `showcase_norm_role` against `normalize_manual_role` (the credit role
//!   contract).
//!
//! Requires `RUST_ROLL_TEST_DATABASE_URL`; hard-fails without it.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::covers::display_cover_url;
use super::order::shuffle_key;
use crate::creators_v2::{manual_creator_id, normalize_manual_role};
use crate::test_support;
use sha2::{Digest, Sha256};

async fn temp_functions() -> (std::sync::Arc<crate::AppState>, crate::db::checkout::Object) {
    let state = test_support::test_state(1)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let connection = crate::db::checkout(&state).await.expect("parity connection");
    connection
        .batch_execute(super::super::showcase_functions::TEMP_FUNCTIONS_SQL)
        .await
        .expect("register temp showcase functions");
    (state, connection)
}

#[tokio::test]
async fn sql_sha256_matches_rust_for_seed_keys_and_issue_ties() {
    let (_state, connection) = temp_functions().await;
    for input in [
        "0:creator:1".to_string(),
        "5:creator:200".to_string(),
        "4294967295:creator:9223372036854775807".to_string(),
        "7:issue:1".to_string(),
        "4242:issue:9223372036854775807".to_string(),
        "".to_string(),
        "a".repeat(55),
        "a".repeat(56),
        "a".repeat(200),
        "The quick brown fox jumps over the lazy dog".to_string(),
    ] {
        let row = connection
            .query_one("SELECT encode(showcase_sha256($1), 'hex')", &[&input])
            .await
            .unwrap();
        let expected = format!("{:x}", Sha256::digest(input.as_bytes()));
        assert_eq!(row.get::<_, String>(0), expected, "sha256({input})");
    }
}

#[tokio::test]
async fn sql_shuffle_prefix_matches_the_rust_creator_order() {
    // The traversal keys the SQL order by the first eight digest bytes.
    let (_state, connection) = temp_functions().await;
    for (seed, key) in [
        (0u32, "creator:1"),
        (5, "creator:100"),
        (5, "creator:200"),
        (5, "creator:9223372036854775807"),
        (4294967295, "creator:3"),
    ] {
        let row = connection
            .query_one(
                "SELECT substring(showcase_sha256($1 || ':creator:' || $2::text) from 1 for 8)",
                &[&seed.to_string(), &key.trim_start_matches("creator:")],
            )
            .await
            .unwrap();
        let digest = Sha256::digest(format!("{seed}:{key}").as_bytes());
        assert_eq!(
            row.get::<_, Vec<u8>>(0).as_slice(),
            &digest[..8],
            "shuffle prefix seed={seed} key={key}"
        );
        // The full u64 the Rust side sorts by, big-endian.
        let mut bytes = [0u8; 8];
        bytes.copy_from_slice(&digest[..8]);
        assert_eq!(shuffle_key(seed, key), u64::from_be_bytes(bytes));
    }
}

#[tokio::test]
async fn sql_manual_creator_id_matches_rust() {
    let (_state, connection) = temp_functions().await;
    for name in [
        "A",
        "Alan Moore",
        "  Spaced   Out  ",
        "Émile Zola",
        &"long name ".repeat(40),
        "x",
    ] {
        let row = connection
            .query_one("SELECT showcase_manual_creator_id($1)", &[&name])
            .await
            .unwrap();
        let normalized: String = name.split_whitespace().collect::<Vec<_>>().join(" ");
        assert_eq!(
            row.get::<_, i64>(0),
            manual_creator_id(&normalized),
            "manual creator id for {name:?}"
        );
    }
}

#[tokio::test]
async fn sql_display_cover_url_matches_rust() {
    let (_state, connection) = temp_functions().await;
    for url in [
        "https://comicvine.gamespot.com/a/uploads/original/1/x.jpg",
        "https://comicvine.gamespot.com/a/uploads/scale_large/1/x.jpg",
        "https://comicvine.gamespot.com/a/uploads/scale_medium/1/2/3/cover.jpg",
        "https://comicvine.gamespot.com/a/uploads/scale_small/1/x.jpg",
        "https://comicvine.gamespot.com/a/uploads/extra/original/1/x.jpg?width=200",
        "HTTPS://COMICVINE.GAMESPOT.COM/a/uploads/original/1/x.jpg",
        "https://comicvine.gamespot.com:8443/a/uploads/original/1/x.jpg",
        "https://comicvine.gamespot.com/a/uploads/square_avatar/1/x.jpg",
        "https://img.example.test/covers/a.jpg",
        "data:image/svg+xml;utf8,<svg/>",
        "https://comicvine.gamespot.com/original/1/x.jpg",
        "https://comicvine.gamespot.com/uploads/x.jpg",
        "",
        "   ",
    ] {
        let row = connection
            .query_one("SELECT showcase_display_cover_url($1)", &[&url])
            .await
            .unwrap();
        assert_eq!(
            row.get::<_, Option<String>>(0).as_deref(),
            Some(display_cover_url(url).as_str()),
            "display cover url for {url:?}"
        );
    }
}

#[tokio::test]
async fn sql_norm_role_matches_rust() {
    let (_state, connection) = temp_functions().await;
    for role in [
        Some("Writer"),
        Some("  HEAD   WRITER "),
        Some("cover artist"),
        Some("Penciller"),
        Some("inker"),
        Some(""),
        Some("   "),
        Some("colorist"),
        Some("Letterer"),
        None,
    ] {
        let row = connection
            .query_one("SELECT showcase_norm_role($1)", &[&role])
            .await
            .unwrap();
        assert_eq!(
            row.get::<_, Option<String>>(0),
            role.and_then(normalize_manual_role),
            "normalized role for {role:?}"
        );
    }
}

mod fallback;
